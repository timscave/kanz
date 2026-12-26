//! Whether the file of a budget is still the one that was opened. While Kanz runs somebody can put
//! another one in its place, or write over it (R4 in `docs/architecture/sync.md`).

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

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

/// The name of a budget file, and what this program left there.
#[derive(Debug)]
pub struct Place {
    path: PathBuf,
    left: Mutex<Left>,
}

#[derive(Debug)]
struct Left {
    file: Option<Written>,
    log: Option<Written>,
    /// A commit goes on. SQLite may write the file then, which nobody can tell from what others do.
    is_writing: bool,
}

impl Place {
    /// Of a file that was opened just now.
    pub(crate) fn of(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            left: Mutex::new(Left {
                file: written(path).unwrap_or_default(),
                log: written(&beside(path, "-wal")).unwrap_or_default(),
                is_writing: false,
            }),
        }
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
                if left.is_writing || now == before {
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

    /// A commit is about to be written. False when it would go into a file that nobody finds again, or
    /// into one that is of somebody else.
    pub(crate) fn begins(&self) -> bool {
        let mut left = self.left();
        let is_ours = self.found(&left) == Found::AsLeft;
        left.is_writing |= is_ours;
        is_ours
    }

    /// The commit is over, and the file is what it is now.
    pub(crate) fn settles(&self) {
        let mut left = self.left();
        if !std::mem::take(&mut left.is_writing) || self.found(&left) == Found::Gone {
            return;
        }
        let Ok(Some(now)) = written(&self.path) else {
            return;
        };
        if left.file.is_some_and(|before| before.file == now.file) {
            left.file = Some(now);
            left.log = written(&beside(&self.path, "-wal")).unwrap_or_default();
        }
    }

    /// Whether the log beside the file is the one that this program wrote.
    fn has_its_log(&self) -> bool {
        let left = self.left().log;
        left.is_some() && written(&beside(&self.path, "-wal")).is_ok_and(|now| now == left)
    }

    /// Takes the log away from a file that it does not belong to. SQLite would put it in there. `to` is
    /// where it goes, when it is of any use to somebody.
    pub(crate) fn takes_the_log(&self, to: Option<&Path>) -> Result<()> {
        if !self.has_its_log() {
            return Ok(());
        }
        let log = beside(&self.path, "-wal");
        if to.is_none_or(|to| fs::rename(&log, to).is_err()) {
            remove(&log)?;
        }
        remove(&beside(&self.path, "-shm"))
    }
}
