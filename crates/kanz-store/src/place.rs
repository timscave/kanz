//! Whether the file of a budget is still the one that was opened. While Kanz runs somebody can put
//! another one in its place, or write over it (R4 in `docs/architecture/sync.md`).

use std::ffi::c_int;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rusqlite::Connection;
use rusqlite::hooks::Wal;

use crate::Result;
use crate::machine::{beside, remove};

/// Which file is at a path, when it was last written, and how long it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Written {
    file: (u64, u64),
    at: (i64, i64),
    length: u64,
}

/// Nothing when there is no such file. The file is not opened: closing it would end the locks that
/// SQLite has on it in this program.
fn written(path: &Path) -> Result<Option<Written>> {
    match fs::metadata(path) {
        Ok(found) => Ok(Some(Written {
            file: (found.dev(), found.ino()),
            at: (found.mtime(), found.mtime_nsec()),
            length: found.len(),
        })),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// What became of the file of a budget that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// It is as this program left it.
    AsLeft,
    /// It was removed, or has another name now.
    Gone,
    /// Another file has its name.
    Another,
    /// It is the same file, and something else than this program wrote to it.
    Written,
}

/// How many pages the log has before it is put into the file, as SQLite has it.
const LONG: c_int = 1000;

/// What tells one log from another: two numbers that SQLite draws each time it begins one. It has no
/// locks on the log itself, so the log may be opened here.
type Salt = [u8; 8];

fn salt(log: &Path) -> Option<Salt> {
    let mut head = [0; 24];
    File::open(log).ok()?.read_exact(&mut head).ok()?;
    head[16..].try_into().ok()
}

/// The name of a budget file, and what this program left there.
///
/// **While it is open, one thing alone writes to the file**: the log is put into it here, once it is
/// long. A commit is written to the log. So the file is as it was left at any other moment, also in the
/// middle of a commit, or somebody else wrote to it.
#[derive(Debug)]
pub struct Place {
    path: PathBuf,
    /// The same without a symbolic link in it, as it was when the file was opened. SQLite keeps its log
    /// beside this one, wherever a link leads by now.
    real: PathBuf,
    left: Mutex<Left>,
}

#[derive(Debug)]
struct Left {
    file: Option<Written>,
    log: Option<Written>,
    salt: Option<Salt>,
    /// The log is being put into the file. What somebody else writes there meanwhile cannot be told from
    /// that.
    is_put_in: bool,
}

impl Place {
    /// Of a file that was opened just now.
    pub(crate) fn of(path: &Path) -> Self {
        let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        let log = beside(&real, "-wal");
        Self {
            path: path.to_owned(),
            left: Mutex::new(Left {
                file: written(path).unwrap_or_default(),
                log: written(&log).unwrap_or_default(),
                salt: salt(&log),
                is_put_in: false,
            }),
            real,
        }
    }

    /// Has the connection that writes tell what it does, whoever writes with it.
    pub(crate) fn watches(self: &Arc<Self>, connection: &mut Connection) -> Result<()> {
        let [before, after] = [(); 2].map(|()| Arc::clone(self));
        // The last moment before a commit is written. It would go beside a file that nobody finds again,
        // or beside one that is of somebody else.
        connection.commit_hook(Some(move || {
            let is_refused = before.look() != Found::AsLeft;
            if is_refused {
                // SQLite writes to the log earlier when a change does not fit in its memory.
                before.has_written(false);
            }
            is_refused
        }))?;
        // It is in the log. This takes the place of what SQLite does here by itself: it puts a long log
        // into the file, and does not look which file that is.
        connection.wal_hook(Some(move |log: &mut Wal, pages| {
            after.has_written(true);
            if pages >= LONG {
                // While somebody reads, a part of it stays. The next commit tries again.
                let _ = after.puts_in(|| log.checkpoint());
            }
            Ok(())
        }))?;
        Ok(())
    }

    /// For a connection that is about to be closed. That writes to the file too.
    pub(crate) fn watches_no_more(connection: &mut Connection) -> Result<()> {
        connection.commit_hook(None::<fn() -> bool>)?;
        connection.wal_hook(None::<fn(&mut Wal, c_int) -> rusqlite::Result<()>>)?;
        Ok(())
    }

    fn left(&self) -> MutexGuard<'_, Left> {
        self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn found(&self, left: &Left) -> Found {
        match (written(&self.path), left.file) {
            // The disk does not answer. That says nothing of the file.
            (Err(_), _) | (Ok(None), None) => Found::AsLeft,
            (Ok(None), Some(_)) => Found::Gone,
            (Ok(Some(now)), Some(before)) if now.file == before.file => {
                if left.is_put_in || now == before {
                    Found::AsLeft
                } else {
                    Found::Written
                }
            }
            (Ok(Some(_)), _) => Found::Another,
        }
    }

    /// Looks at the file, which takes about a microsecond. Nobody has to wait for a write.
    pub fn look(&self) -> Found {
        self.found(&self.left())
    }

    /// Puts the log into the file, unless that is not as it was left. This is all that writes to it.
    pub(crate) fn puts_in<T>(&self, put: impl FnOnce() -> T) -> Option<T> {
        {
            let mut left = self.left();
            if self.found(&left) != Found::AsLeft {
                return None;
            }
            left.is_put_in = true;
        }
        let done = put();
        let mut left = self.left();
        left.is_put_in = false;
        if let Ok(Some(now)) = written(&self.path)
            && left.file.is_some_and(|before| before.file == now.file)
        {
            left.file = Some(now);
        }
        Some(done)
    }

    /// Something was written to the log, whatever became of the file meanwhile. Without a commit it is
    /// only known to be this log when it is still the one that was begun here.
    pub(crate) fn has_written(&self, is_committed: bool) {
        let log = self.log();
        let salt = salt(&log);
        let mut left = self.left();
        if (is_committed || salt == left.salt)
            && let Ok(Some(now)) = written(&log)
            && left.log.is_none_or(|before| before.file == now.file)
        {
            left.log = Some(now);
            left.salt = salt;
        }
    }

    /// Where SQLite keeps the log.
    pub(crate) fn log(&self) -> PathBuf {
        beside(&self.real, "-wal")
    }

    /// Whether the log is the one that this program wrote.
    fn has_its_log(&self) -> bool {
        let left = self.left().log;
        left.is_some() && written(&self.log()).is_ok_and(|now| now == left)
    }

    /// Whether somebody wrote over the log, such as with the one of the file that was put there. What is
    /// in it is theirs then, and SQLite still has it open.
    pub(crate) fn has_a_log_of_others(&self) -> bool {
        let left = self.left().log;
        written(&self.log()).is_ok_and(|now| {
            now != left && now.map(|now| now.file) == left.map(|before| before.file)
        })
    }

    /// Whether the file is still where it was, and only a symbolic link does not lead there any more. Its
    /// log is a part of it then.
    pub(crate) fn is_where_it_was(&self) -> bool {
        let before = self.left().file.map(|before| before.file);
        before.is_some() && written(&self.real).is_ok_and(|now| now.map(|now| now.file) == before)
    }

    /// Takes the log away from a file that it does not belong to. SQLite would put it in there. `to` is
    /// where it goes, when it is of any use to somebody.
    pub(crate) fn takes_the_log(&self, to: Option<&Path>) -> Result<()> {
        if !self.has_its_log() {
            return Ok(());
        }
        let log = self.log();
        if let Some(to) = to
            && fs::rename(&log, to).is_err()
        {
            // A symbolic link may have led to another disk.
            let _ = fs::copy(&log, to);
        }
        remove(&log)?;
        remove(&beside(&self.real, "-shm"))
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::{Store, copy_file, open_reader};

    fn reads(path: &Path) -> Connection {
        let reader = open_reader(path).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let one = "SELECT replaced FROM budget";
        reader.query_row(one, [], |_| Ok(())).unwrap();
        reader
    }

    /// Has something happen in the next commit after it was let through, and before SQLite writes it.
    fn within_the_commit(store: &mut Store, mut happens: impl FnMut() + Send + 'static) {
        let place = Arc::clone(store.place());
        let hook = move || {
            let is_refused = place.look() != Found::AsLeft;
            if !is_refused {
                happens();
            }
            is_refused
        };
        store.connection.commit_hook(Some(hook)).unwrap();
    }

    /// A commit takes as long as the disk does, and is in the log alone. So whoever writes to the file
    /// then is somebody else. A long log is not put into the file after that.
    #[test]
    fn a_file_that_is_copied_there_within_a_commit_is_noticed() {
        for pages in [1, LONG] {
            let folder = tempfile::tempdir().unwrap();
            let [path, other] = ["kanz.db", "other.db"].map(|name| folder.path().join(name));
            let mut store = Store::open(&path).unwrap();
            copy_file(&path, &other).unwrap();
            store.set_replaced(1).unwrap();
            let there = fs::read(&other).unwrap();
            let to = path.clone();
            within_the_commit(&mut store, move || {
                fs::copy(&other, &to).unwrap();
            });
            let length = pages * 4096;
            let writes = format!("CREATE TABLE more AS SELECT randomblob({length})");
            store.connection.execute_batch(&writes).unwrap();
            assert_eq!(store.place().look(), Found::Written, "{pages}");
            assert!(fs::read(&path).unwrap() == there, "{pages}");
            assert!(store.set_replaced(3).is_err());
            drop(store);
            assert!(fs::read(&path).unwrap() == there, "{pages}");
            assert_eq!(Store::open(&path).unwrap().replaced(), 0);
        }
    }

    /// The commit was let through, and is in the log when the file goes. Somebody reads for longer than
    /// the log is waited for, so it can't be emptied either.
    #[test]
    fn the_log_goes_too_when_the_file_goes_within_a_commit() {
        for is_moved in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let [path, other] = ["kanz.db", "other.db"].map(|name| folder.path().join(name));
            let mut store = Store::open(&path).unwrap();
            copy_file(&path, &other).unwrap();
            store.set_replaced(1).unwrap();
            let reader = reads(&path);
            let there = is_moved.then(|| fs::read(&other).unwrap());
            let (from, to) = (other, path.clone());
            within_the_commit(&mut store, move || match is_moved {
                true => fs::rename(&from, &to).unwrap(),
                false => fs::remove_file(&to).unwrap(),
            });
            store.set_replaced(2).unwrap();
            let found = match is_moved {
                true => Found::Another,
                false => Found::Gone,
            };
            assert_eq!(store.place().look(), found);
            drop(store);
            assert!(!beside(&path, "-wal").exists(), "{found:?}");
            assert!(fs::read(&path).ok() == there, "{found:?}");
            drop(reader);
        }
    }

    /// Another file came with its log within a commit. That one is a part of it.
    #[test]
    fn a_log_that_came_within_a_commit_is_left() {
        let folder = tempfile::tempdir().unwrap();
        let [path, theirs] = ["kanz.db", "theirs.db"].map(|name| folder.path().join(name));
        let mut store = Store::open(&path).unwrap();
        let mut other = Store::open(&theirs).unwrap();
        other.set_replaced(7).unwrap();
        let both = ["", "-wal"].map(|end| (beside(&theirs, end), beside(&path, end)));
        within_the_commit(&mut store, move || {
            for (from, to) in &both {
                fs::rename(from, to).unwrap();
            }
        });
        store.set_replaced(1).unwrap();
        assert_eq!(store.place().look(), Found::Another);
        drop(store);
        assert!(beside(&path, "-wal").exists());
        drop(other);
        assert_eq!(Store::open(&path).unwrap().replaced(), 7);
    }
}
