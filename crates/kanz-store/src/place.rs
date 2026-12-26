//! Whether the file of a budget is still the one that was opened. While Kanz runs somebody can put
//! another one in its place, or write over it (R4 in `docs/architecture/sync.md`).

use std::ffi::c_int;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use rusqlite::hooks::Wal;
use rusqlite::wal::CheckpointMode;

use crate::machine::{beside, free_for_a_log, remove};
use crate::schema::{on_the_disk, open_alone, open_to_compare, put_the_log_in};
use crate::{Last, Result, StoreError, log, step};

/// Which file is at a path, when it was last written, and how long it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Written {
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

/// When anything was last done to the file, with that. `cp -p` and `touch -d` give a file the time they
/// want for the last write, and nobody can do so with this one.
fn noted(path: &Path) -> Result<(Written, (i64, i64))> {
    let found = fs::metadata(path)?;
    let written = written(path)?.ok_or(std::io::Error::from(ErrorKind::NotFound))?;
    Ok((written, (found.ctime(), found.ctime_nsec())))
}

/// For how long nobody may do anything to a file before what is in it says anything. `cp` makes it empty
/// first, and then writes it piece by piece.
const AT_REST: Duration = Duration::from_millis(300);
/// How long that is waited for. Whoever looks next waits again.
const PATIENCE: Duration = Duration::from_secs(2);

pub(crate) fn still_in_use() -> StoreError {
    let why = "something still uses it";
    std::io::Error::new(ErrorKind::ResourceBusy, why).into()
}

/// Which budget is in a file, and how far it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Says {
    pub(crate) identity: String,
    pub(crate) replaced: i64,
    /// SQLite counts here how often the tables were changed. A backup of Kanz has another number.
    pub(crate) schema: i64,
    /// Nothing for a budget that was not started.
    pub(crate) last: Option<Last>,
}

impl Says {
    /// Read alone, without the log beside it.
    pub(crate) fn alone(path: &Path) -> Result<Self> {
        Self::of(&open_alone(path)?)
    }

    /// Together with the log, as SQLite reads it.
    fn with_the_log(path: &Path) -> Result<Self> {
        Self::of(&open_to_compare(path)?)
    }

    fn of(file: &Connection) -> Result<Self> {
        let (identity, replaced) =
            file.query_row("SELECT identity, replaced FROM budget", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        Ok(Self {
            identity,
            replaced,
            schema: file.pragma_query_value(None, "schema_version", |row| row.get(0))?,
            last: log::last(file)?,
        })
    }

    pub(crate) fn version(&self) -> u64 {
        self.last.as_ref().map_or(0, |last| last.version)
    }

    /// Whether it can be what another one becomes, with more of the log in it.
    fn goes_on_from(&self, other: &Self) -> bool {
        let is_the_same = |one: &Self| (one.identity.clone(), one.replaced, one.schema);
        is_the_same(self) == is_the_same(other)
            && (self.version() > other.version() || self.last == other.last)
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

/// The first bytes of a log, as <https://sqlite.org/fileformat2.html#walformat> has them. SQLite has no
/// locks on the log itself, so it may be opened here.
struct Head {
    /// Two numbers that SQLite draws for each log. The first goes up by one when the log is begun again.
    salt: [u8; 8],
    page: u64,
}

/// What is written before each page of a log.
struct Page {
    ends_a_commit: bool,
    salt: [u8; 8],
    /// Over the whole log up to here.
    sum: [u8; 8],
}

fn some<const N: usize>(all: &[u8], from: usize) -> [u8; N] {
    std::array::from_fn(|at| all[from + at])
}

impl Head {
    fn of(log: &File) -> std::io::Result<Self> {
        let mut head = [0; 32];
        log.read_exact_at(&mut head, 0)?;
        if head[..3] != [0x37, 0x7f, 0x06] {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(Self {
            salt: some(&head, 16),
            page: u32::from_be_bytes(some(&head, 8)).into(),
        })
    }

    /// The first has the number 1.
    fn page(&self, log: &File, number: u32) -> std::io::Result<Page> {
        let mut head = [0; 24];
        let from = 32 + u64::from(number.saturating_sub(1)) * (24 + self.page);
        log.read_exact_at(&mut head, from)?;
        Ok(Page {
            ends_a_commit: head[4..8] != [0; 4],
            salt: some(&head, 8),
            sum: some(&head, 16),
        })
    }
}

/// Whether a log was begun by going on after the one with the other salt. Nobody has a copy of a later one
/// than this program does.
fn is_after(salt: [u8; 8], other: [u8; 8]) -> bool {
    let [salt, other] = [salt, other].map(|salt| u32::from_be_bytes(some(&salt, 0)));
    (1..100).contains(&salt.wrapping_sub(other))
}

/// The last commit in a log, by which the log is known again. Its time and its length say less: a commit
/// that failed half way changes them, and `cp` of an earlier copy may not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mark {
    salt: [u8; 8],
    pages: u32,
    sum: [u8; 8],
}

impl Mark {
    /// Of the last of so many pages, when this is the file that it was.
    fn of(log: &Path, pages: u32, was: Option<(u64, u64)>) -> std::io::Result<Self> {
        let log = File::open(log)?;
        let now = log.metadata()?;
        if was != Some((now.dev(), now.ino())) {
            return Err(ErrorKind::NotFound.into());
        }
        let head = Head::of(&log)?;
        let sum = head.page(&log, pages)?.sum;
        Ok(Self {
            salt: head.salt,
            pages,
            sum,
        })
    }

    /// Looks for it from the start of the log. Nothing when no commit is in it.
    fn last(log: &File) -> std::io::Result<Option<Self>> {
        let head = Head::of(log)?;
        let mut last = None;
        for pages in 1.. {
            match head.page(log, pages) {
                Ok(page) if page.salt != head.salt => break,
                Ok(page) if page.ends_a_commit => {
                    let (salt, sum) = (page.salt, page.sum);
                    last = Some(Self { salt, pages, sum });
                }
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error),
            }
        }
        Ok(last)
    }
}

/// Whose log is beside the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Log {
    /// There is none, or no commit is in it. SQLite does nothing with that.
    Empty,
    /// Everything that was saved here last is in it. A commit that failed may have left more behind it.
    Ours,
    /// Somebody put it there, or has the file open now. The last commit of this program is not in it.
    Others,
    /// It can be read, and is no log. SQLite would write over it.
    Broken,
    /// It cannot be read now.
    Unknown,
}

/// What is known of a budget file that is not as it was left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// It has the budget that was open, together with the log.
    Same,
    /// Its name is gone or on another file, and all of the budget that was open is in `backups/`.
    OtherAndKept,
    /// The budget that was open is not in it, and nowhere else but in its log.
    Other,
    /// It could not be read.
    Unknown,
}

/// The name of a budget file, and what this program left there.
///
/// **While it is open, one thing alone writes to the file**: the log is put into it here, once it is
/// long or has waited for a moment. A commit is written to the log. So the file is as it was left at any other moment, also in the
/// middle of a commit, or somebody else wrote to it.
#[derive(Debug)]
pub struct Place {
    path: PathBuf,
    /// The same without a symbolic link in it, as it was when the file was opened. SQLite keeps its log
    /// beside this one, wherever a link leads by now.
    real: PathBuf,
    left: Mutex<Left>,
    touches: AtomicU64,
}

#[derive(Debug)]
struct Left {
    file: Option<Written>,
    /// Which budget is in the file since the log was put into it last. Nothing when that cannot be told.
    alone: Option<Says>,
    /// The log has a commit that is not in the file.
    is_ahead: bool,
    /// Which file the log is. SQLite goes on with that one, whatever has its name by now.
    log: Option<(u64, u64)>,
    /// Of the log. Nothing while no commit is in it.
    mark: Option<Mark>,
    /// A commit is in it that could not be noted, since the log could not be read just then.
    lacks_its_mark: bool,
    /// The log is being put into the file. What somebody else writes there meanwhile cannot be told from
    /// that.
    is_put_in: bool,
}

impl Place {
    /// Of a file that was opened just now.
    pub(crate) fn of(path: &Path) -> Self {
        let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        Self {
            path: path.to_owned(),
            real,
            left: Mutex::new(Left {
                file: written(path).unwrap_or_default(),
                alone: None,
                is_ahead: false,
                log: None,
                mark: None,
                lacks_its_mark: false,
                is_put_in: false,
            }),
            touches: AtomicU64::new(0),
        }
    }

    /// Notes the log that a budget is opened with. Mostly it is empty by then. After a crash it has changes
    /// that were saved before, and somebody who reads can keep it from being emptied. So those are its own
    /// too.
    pub(crate) fn has_its_log(&self) {
        let log = self.log();
        let mut left = self.left();
        left.log = written(&log).ok().flatten().map(|log| log.file);
        let last = File::open(&log).and_then(|log| Mark::last(&log));
        left.mark = last.unwrap_or_default();
        left.lacks_its_mark = false;
    }

    /// Has the connection that writes tell what it does, whoever writes with it.
    pub(crate) fn watches(self: &Arc<Self>, connection: &mut Connection) -> Result<()> {
        let [before, after] = [(); 2].map(|()| Arc::clone(self));
        // The last moment before a commit is written. It would go beside a file that nobody finds again,
        // or beside one that is of somebody else.
        connection.commit_hook(Some(move || before.look() != Found::AsLeft))?;
        // It is in the log. This takes the place of what SQLite does here by itself: it puts a long log
        // into the file, and does not look which file that is.
        connection.wal_hook(Some(move |log: &mut Wal, pages| {
            after.has_written(pages);
            if pages >= LONG {
                // While somebody reads, a part of it stays. The next commit tries again.
                let is_all = |put: &rusqlite::Result<bool>| matches!(put, Ok(true));
                let put = || {
                    let (pages, put_in) = log.checkpoint_v2(CheckpointMode::PASSIVE)?;
                    Ok(pages == put_in)
                };
                let put_in = after.puts_in(put, is_all);
                after.left().is_ahead = !put_in.as_ref().is_some_and(is_all);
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

    /// Puts the log into the file, unless that is not as it was left. This is all that writes to it. `is_all`
    /// says whether nothing of the log is left to put in after that.
    ///
    /// **How the file is then is noted only when it has what was put in.** Somebody may write over it before it
    /// is looked at. Taken for the own work, that file would lose what was saved: SQLite begins the log again
    /// after that. With the note from before, the next look finds that it was written, and it is compared.
    pub(crate) fn puts_in<T>(
        &self,
        put: impl FnOnce() -> T,
        is_all: impl FnOnce(&T) -> bool,
    ) -> Option<T> {
        // What it has to have. Read first, and looked at once more right before anything is written.
        let whole = Says::with_the_log(&self.path);
        let alone_before = Says::alone(&self.path).ok();
        let before = {
            let mut left = self.left();
            if self.found(&left) != Found::AsLeft {
                return None;
            }
            left.is_put_in = true;
            left.alone.clone()
        }
        .or(alone_before);
        let done = put();
        let is_all = is_all(&done);
        let now = written(&self.path);
        let alone = Says::alone(&self.path);
        let is_steady = matches!((&now, written(&self.path)), (Ok(now), Ok(then)) if *now == then);
        let is_own = match (&whole, &alone) {
            (Ok(whole), Ok(alone)) if is_all => alone == whole,
            // Somebody reads, and a part of the log stays. Each page is as it was or a later one.
            (Ok(whole), Ok(alone)) => {
                whole.goes_on_from(alone)
                    && before
                        .as_ref()
                        .is_some_and(|before| alone.goes_on_from(before))
            }
            // With only some of the pages in it, it may add up to nothing by itself.
            (Ok(_), Err(error)) => error.is_damage() && !is_all,
            (Err(_), _) => false,
        };
        let mut left = self.left();
        left.is_put_in = false;
        if let (Ok(Some(now)), true) = (now, is_steady && is_own)
            && left.file.is_some_and(|before| before.file == now.file)
        {
            left.file = Some(now);
            left.alone = alone.ok().or(before);
        }
        Some(done)
    }

    /// Puts the last changes into the file when some are only in the log, and waits for nobody. A copy of the
    /// file from before is known by what it does not have, and one that is made from now on has them.
    pub(crate) fn puts_in_what_waits(&self, connection: &Connection) -> bool {
        let is_ahead = self.left().is_ahead;
        if is_ahead {
            // What stays in the log is put in later. Nothing is lost when the disk is full.
            let is_all = |put_in: &Result<bool>| matches!(put_in, Ok(true));
            let put_in = self.puts_in(|| put_the_log_in(connection), is_all);
            self.left().is_ahead = !put_in.as_ref().is_some_and(is_all);
        }
        is_ahead && self.is_all_in_the_file()
    }

    pub(crate) fn is_all_in_the_file(&self) -> bool {
        !self.left().is_ahead
    }

    /// What was written since changed nothing.
    pub(crate) fn has_nothing_to_put_in(&self) {
        self.left().is_ahead = false;
    }

    /// Whether this lacks something that was put into the file here before, or is of another budget. The number of
    /// the schema says nothing about that: another program changes it with `VACUUM`.
    pub(crate) fn is_before_what_was_left(&self, alone: &Says) -> bool {
        let left = self.left();
        (left.alone.as_ref()).is_some_and(|left| {
            let schema = left.schema;
            !Says {
                schema,
                ..alone.clone()
            }
            .goes_on_from(left)
        })
    }

    /// Takes a file as it is that somebody else wrote and that has the same budget.
    pub(crate) fn takes(&self, now: Written) {
        self.left().file = Some(now);
    }

    /// How often the file was written by somebody else, had the same budget and was opened again. What is
    /// read while this changes may be of a file that was half there.
    pub fn touches(&self) -> u64 {
        self.touches.load(Ordering::Acquire)
    }

    /// Opens a file that has the budget that it had, and takes it as it is from here on. `now` is how it was
    /// when that was found out. When it cannot be opened, nothing is changed.
    pub(crate) fn opens_again<T>(
        &self,
        now: Written,
        open: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let before = self.left().file.replace(now);
        let opened = (self.puts_in(open, Result::is_ok)).unwrap_or_else(|| Err(still_in_use()));
        if opened.is_ok() {
            self.has_its_log();
            self.touches.fetch_add(1, Ordering::Release);
        } else {
            self.left().file = before;
        }
        opened
    }

    /// A commit is in the log, which has so many pages now.
    fn has_written(&self, pages: c_int) {
        let mut left = self.left();
        left.is_ahead = true;
        // Somebody may have put another log there since. Without a new mark it is still known by the commit
        // before.
        let Ok(pages) = u32::try_from(pages) else {
            return;
        };
        match Mark::of(&self.log(), pages, left.log) {
            Ok(mark)
                if left.mark.is_none_or(|last| {
                    last.salt == mark.salt || is_after(mark.salt, last.salt)
                }) =>
            {
                left.mark = Some(mark);
                left.lacks_its_mark = false;
            }
            Ok(_) => {}
            // It is another log by now, and nothing of this program is in that.
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => left.lacks_its_mark = left.mark.is_none(),
        }
    }

    /// Where SQLite keeps the log.
    pub(crate) fn log(&self) -> PathBuf {
        beside(&self.real, "-wal")
    }

    pub(crate) fn has_an_empty_log(&self) -> bool {
        written(&self.log()).is_ok_and(|log| log.is_none_or(|log| log.length == 0))
    }

    /// Whose log is beside the file now.
    pub(crate) fn whose_log(&self) -> Log {
        let (mark, lacks_its_mark) = {
            let left = self.left();
            (left.mark, left.lacks_its_mark)
        };
        let look = || {
            let log = File::open(self.log())?;
            if log.metadata()?.len() == 0 {
                return Ok(Log::Empty);
            }
            let Some(mark) = mark else {
                // Nothing was saved here since it was empty. A commit that is in it is of somebody else.
                let whose = match lacks_its_mark {
                    true => Log::Unknown,
                    false => Log::Others,
                };
                return Ok(Mark::last(&log)?.map_or(Log::Empty, |_| whose));
            };
            let head = Head::of(&log)?;
            // A change began it again and did not get to its end. What was saved before is in the file.
            if is_after(head.salt, mark.salt) {
                return Ok(Log::Ours);
            }
            match head.page(&log, mark.pages) {
                Ok(page) if (head.salt, page.sum) == (mark.salt, mark.sum) => Ok(Log::Ours),
                Ok(_) => Ok(Log::Others),
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(Log::Others),
                Err(error) => Err(error),
            }
        };
        look().unwrap_or_else(|error: std::io::Error| match error.kind() {
            ErrorKind::NotFound => Log::Empty,
            ErrorKind::InvalidData | ErrorKind::UnexpectedEof => Log::Broken,
            _ => Log::Unknown,
        })
    }

    /// Whether the log that has what was saved last is beside the file.
    pub fn has_what_was_saved(&self) -> bool {
        self.whose_log() == Log::Ours
    }

    /// Whether somebody removed the log that has what was saved here. SQLite still has it open.
    pub(crate) fn has_lost_its_log(&self) -> bool {
        self.left().mark.is_some() && written(&self.log()).is_ok_and(|log| log.is_none())
    }

    /// Whether the file is still where it was, and only a symbolic link does not lead there any more. Its
    /// log is a part of it then.
    pub(crate) fn is_where_it_was(&self) -> bool {
        let before = self.left().file.map(|before| before.file);
        before.is_some() && written(&self.real).is_ok_and(|now| now.map(|now| now.file) == before)
    }

    /// Asks something of what is in the file, once nobody writes to it or to the log any more, and says how
    /// the file was then. An error says nothing of what is in it: it could not be found out now, and may be
    /// later.
    pub(crate) fn at_rest<T>(&self, ask: impl Fn() -> Result<T>) -> Result<(T, Written)> {
        let began = Instant::now();
        let look = || Ok::<_, StoreError>((noted(&self.path)?, written(&self.log())?));
        loop {
            let before = look()?;
            step("the file was looked at");
            thread::sleep(AT_REST);
            if look()? == before {
                let answer = ask();
                if look()? == before {
                    let ((file, _), _) = before;
                    return Ok((answer?, file));
                }
            }
            if began.elapsed() > PATIENCE {
                return Err(still_in_use());
            }
        }
    }

    /// Finds a log that has only its second name from [`Self::holds_the_log`], since Kanz was ended in the middle
    /// of that. It may have changes that are nowhere else, so it goes to `backups/`. Whoever asks tells of it.
    pub fn keeps_a_log_from_before(&self, when: &str) -> Result<Option<PathBuf>> {
        let own = written(&self.log())?.map(|log| log.file);
        let mut kept = None;
        for second in second_names(&self.log()) {
            let Some(found) = written(&second)? else {
                break;
            };
            // It is the log that is there, or was, and all of it is in the file by now.
            if found.length == 0 || own == Some(found.file) {
                remove(&second)?;
            } else {
                let to = free_for_a_log(&self.path, when);
                moves(&second, &to)?;
                kept = Some(to);
            }
        }
        Ok(kept)
    }

    /// Runs something that opens the file, and the log is there afterwards whatever happens. SQLite removes
    /// the log beside an empty file as soon as somebody reads that, and `cp` makes a file empty first.
    pub(crate) fn holds_the_log<T>(&self, run: impl FnOnce() -> Result<T>) -> Result<T> {
        let log = self.log();
        // One that is there already is what a crash left in the middle of this.
        let mut free = second_names(&log).filter(|name| !name.exists());
        let second = free.next().unwrap_or_else(|| beside(&log, ".held"));
        let held = match fs::hard_link(&log, &second) {
            Err(error) if error.kind() == ErrorKind::NotFound => return run(),
            // Not every file system gives a file two names.
            Err(_) => fs::copy(&log, &second).map(drop),
            held => held,
        };
        let done = held.map_err(Into::into).and_then(|()| run());
        if log.try_exists()? {
            remove(&second)?;
        } else {
            fs::rename(&second, &log)?;
        }
        done
    }

    /// Says what becomes of the log beside a file that is not as it was left, and does it. **Nothing else
    /// takes a log away.** SQLite puts it into whatever file it is beside, and it may have changes that are
    /// nowhere else. `docs/architecture/store.md` has this as a table.
    ///
    /// `to` is where it goes, and the answer says whether it did. When it cannot be moved it stays, and this
    /// fails.
    pub(crate) fn settles_the_log(
        &self,
        what: What,
        log: Log,
        to: impl FnOnce() -> PathBuf,
    ) -> Result<Option<PathBuf>> {
        match (what, log) {
            // It is a part of the file, or came with it, or nobody knows yet.
            (What::Same | What::Unknown, _) | (_, Log::Empty | Log::Others) => Ok(None),
            (What::OtherAndKept, Log::Ours) => {
                self.removes(&self.log())?;
                Ok(None)
            }
            (What::Other, Log::Ours)
            | (What::OtherAndKept | What::Other, Log::Broken | Log::Unknown) => {
                let to = to();
                self.moves_the_log(&to)?;
                Ok(Some(to))
            }
        }
    }

    fn moves_the_log(&self, to: &Path) -> Result<()> {
        let log = self.log();
        moves(&log, to)?;
        self.removes(&log)
    }

    fn removes(&self, log: &Path) -> Result<()> {
        remove(log)?;
        remove(&beside(&self.real, "-shm"))
    }
}

fn second_names(log: &Path) -> impl Iterator<Item = PathBuf> {
    let log = log.to_owned();
    (1..).map(move |number| beside(&log, &format!(".held-{number}")))
}

/// Moves a file to a name that is free.
fn moves(from: &Path, to: &Path) -> Result<()> {
    if to.try_exists()? {
        return Err(std::io::Error::from(ErrorKind::AlreadyExists).into());
    }
    if fs::rename(from, to).is_err() {
        // A symbolic link may have led to another disk.
        let copied = fs::copy(from, to).map_err(Into::into);
        if let Err(error) = copied.and_then(|_| on_the_disk(to)) {
            let _ = remove(to);
            return Err(error);
        }
        remove(from)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use rusqlite::Connection;

    use super::*;
    use crate::{Act, Area, Entry, Store, copy_file, open_reader, schema};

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

    /// While the log is put into the file it is written, and still it is another one when it gets the name.
    #[test]
    fn a_file_that_comes_while_the_log_is_put_in_is_noticed() {
        let folder = tempfile::tempdir().unwrap();
        let [path, other] = ["kanz.db", "other.db"].map(|name| folder.path().join(name));
        let mut store = Store::open(&path).unwrap();
        copy_file(&path, &other).unwrap();
        store.set_replaced(1).unwrap();
        let put_in = store.place().puts_in(
            || {
                schema::move_the_log(&store.connection).unwrap();
                fs::rename(&other, &path).unwrap();
            },
            |()| true,
        );
        assert_eq!(put_in, Some(()));
        assert_eq!(store.place().look(), Found::Another);
        assert!(store.set_replaced(2).is_err());
    }

    /// Somebody copies an older file there once the log was put in, and before Kanz has noted how the file is. That
    /// one is not taken for the own work: what was saved would be gone.
    #[test]
    fn an_older_file_that_comes_right_after_the_log_is_not_noted_as_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kanz.db");
        let mut store = Store::open(&path).unwrap();
        let older = fs::read(&path).unwrap();
        let saves = |store: &mut Store| {
            let entry = Entry {
                operation: "test".into(),
                area: Area::Budget,
                did: "Nothing".into(),
                reason: None,
                automatic: false,
                door: "app".into(),
            };
            let saved = store.commit(&entry, &Act::default(), Vec::new(), None);
            saved.unwrap().version
        };
        let saved = saves(&mut store);
        let put_in = store.place().puts_in(
            || {
                assert!(put_the_log_in(&store.connection).unwrap());
                fs::write(&path, &older).unwrap();
            },
            |()| true,
        );
        assert_eq!(put_in, Some(()));
        assert_eq!(store.place().look(), Found::Written);
        // What is not there any more is told, and the log that has it is kept.
        let log = store.leave("today").unwrap().unwrap().log.unwrap();
        drop(store);
        assert!(fs::read(&path).unwrap() == older);
        let whole = folder.path().join("whole.db");
        fs::copy(&path, &whole).unwrap();
        fs::copy(log, beside(&whole, "-wal")).unwrap();
        assert_eq!(Store::open(&whole).unwrap().budget().version, saved);
    }

    /// The disk does not answer right after the log was put into the file, so nobody knows how the file was
    /// left. That is no other file: it has the budget, and is opened again.
    #[test]
    fn a_disk_that_does_not_answer_after_a_write_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kanz.db");
        let mut store = Store::open(&path).unwrap();
        store.set_replaced(1).unwrap();
        let answers = |mode| {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(folder.path(), mode).unwrap();
            written(&path).is_ok()
        };
        let answered = store.place().puts_in(
            || {
                schema::move_the_log(&store.connection).unwrap();
                answers(0)
            },
            |_| true,
        );
        assert!(answers(0o700));
        if answered == Some(true) {
            eprintln!("This user reads everything, so this cannot be tried here.");
            return;
        }
        assert_eq!(answered, Some(false));
        assert_eq!(store.place().look(), Found::Written);
        assert_eq!(store.leave("today").unwrap(), None);
        assert_eq!(store.place().look(), Found::AsLeft);
        store.set_replaced(2).unwrap();
        store.close().unwrap();
        assert!(!folder.path().join("backups").exists());
        assert_eq!(Store::open(&path).unwrap().replaced(), 2);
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
