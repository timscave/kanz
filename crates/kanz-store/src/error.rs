use std::fmt;
use std::path::PathBuf;

use kanz_core::{Broken, Id};

use crate::ChangeHead;

/// What needs a balancing transaction that is gone.
#[derive(Debug)]
pub enum NeededBy {
    Undo,
    /// The undo of this later change, which has to go with the one that was named.
    UndoOfLater(Box<ChangeHead>),
    Redo,
    /// The redo of a change that has a balancing change of its own. It would take that one out, and could not be
    /// undone again.
    RedoOfBalanced,
}

/// Why the store did not do it. Nothing was written.
#[derive(Debug)]
pub enum StoreError {
    Sql(rusqlite::Error),
    Io(std::io::Error),
    /// A record in the file cannot be read as what it should be.
    Unreadable(String),
    /// The file was written by a later version of Kanz.
    Newer {
        file: usize,
        known: usize,
    },
    /// What went wrong was in `queue.db`, the file of this machine, and not in the budget.
    OfMachine(Box<StoreError>),
    /// The budget can be read, and what the same file has of the connected apps cannot. They would
    /// be lost if anything went on.
    AppsUnread,
    /// Another file is to take the place of the budget. That is decided, and did not get to its end.
    /// Whoever opens the budget next finishes it.
    Decided(Box<StoreError>),
    /// A budget whose file has lost its name could not be kept whole, for this reason. Its log is here, so
    /// that it gets into no other file.
    NotKept(Box<StoreError>, PathBuf),
    /// Another file came to the place of the budget while that was about to be replaced. What only this machine
    /// had is not in it.
    NotTheSame,
    /// The log of a main server cannot be read, so nobody can say what only that one has. It is not replaced.
    HistoryUnread(Box<StoreError>),
    /// The change does not fit the budget.
    Broken(Broken),
    /// Something the write touches changed since the version it was based on.
    Stale(Vec<ChangeHead>),
    /// Later changes depend on the one to undo.
    Depends(Vec<ChangeHead>),
    /// Changes made or undone since stand in the way of an undo or a redo, newest first.
    InTheWay {
        since: Vec<ChangeHead>,
        /// The first of them is applied now, and was undone with a balancing change before. So it takes one again
        /// to be as it was.
        was_balanced: bool,
    },
    /// An undo or a redo needs a transaction of a balancing change that was taken out again. Nothing brings it
    /// back.
    LostBalance {
        /// The change that the balancing change took the money back of.
        of: Box<ChangeHead>,
        /// What needs the transaction.
        needed_by: NeededBy,
    },
    /// A balancing change cannot take back what this one did.
    NoBalance,
    /// More changes would go with it than were asked for.
    TooMany,
    UnknownChange(Id),
    /// An application of another machine does not follow the last one here.
    NotNext {
        after: u64,
        came: u64,
    },
    /// It came from a main server that this machine does not follow any more, or for a join before the
    /// last one.
    NotFollowed,
    AlreadyUndone(Box<ChangeHead>),
    NotUndone(Box<ChangeHead>),
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sql(error) => write!(f, "the budget file: {error}"),
            Self::Io(error) => write!(f, "the budget file: {error}"),
            Self::Unreadable(what) => write!(f, "the budget file holds {what}"),
            Self::Newer { file, known } => write!(
                f,
                "the budget file has version {file}, and this Kanz knows up to {known}: use a later one"
            ),
            Self::OfMachine(error) => match &**error {
                Self::Sql(error) => write!(f, "queue.db: {error}"),
                Self::Io(error) => write!(f, "queue.db: {error}"),
                Self::Newer { file, known } => write!(
                    f,
                    "queue.db has version {file}, and this Kanz knows up to {known}: use a later one"
                ),
                other => write!(f, "queue.db: {other}"),
            },
            Self::AppsUnread => write!(f, "the connected apps in the budget file cannot be read"),
            Self::Decided(error) => {
                write!(
                    f,
                    "another file has still to take the place of the budget: {error}"
                )
            }
            Self::NotKept(error, log) => write!(
                f,
                "{error}. Its log is kept in {}, and may have changes that are in no other file",
                log.display()
            ),
            Self::NotTheSame => write!(f, "another file came to the place of the budget"),
            Self::HistoryUnread(error) => write!(f, "the History here cannot be read: {error}"),
            Self::Broken(broken) => write!(f, "the change does not fit the budget: {broken}"),
            Self::Stale(_) => write!(f, "it changed in the meantime"),
            Self::Depends(_) => write!(f, "later changes depend on it"),
            Self::InTheWay { .. } => write!(f, "changes made since are in the way"),
            Self::LostBalance { .. } => write!(f, "the balancing change that it needs is gone"),
            Self::NoBalance => write!(f, "a balancing change cannot take it back"),
            Self::TooMany => write!(f, "too many changes would go with it"),
            Self::UnknownChange(id) => write!(f, "there is no change {id}"),
            Self::NotNext { after, came } => {
                write!(f, "version {came} came after version {after}")
            }
            Self::NotFollowed => {
                write!(f, "this machine does not follow that main server any more")
            }
            Self::AlreadyUndone(_) => write!(f, "it is undone already"),
            Self::NotUndone(_) => write!(f, "it is not undone"),
        }
    }
}

impl std::error::Error for StoreError {}

impl StoreError {
    pub(crate) fn of_machine(self) -> Self {
        Self::OfMachine(Box::new(self))
    }

    /// Whether there was no room on the disk for it.
    pub fn is_full(&self) -> bool {
        match self {
            Self::Sql(error) => error.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull),
            Self::Io(error) => matches!(
                error.kind(),
                std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
            ),
            Self::OfMachine(error) | Self::NotKept(error, _) => error.is_full(),
            _ => false,
        }
    }

    /// Whether a file cannot be read for what is in it, and will not be readable later either. A disk
    /// that is full or a file that is not allowed is another thing, and so is a read that failed: it
    /// says nothing of what is in the file, and the next one may do.
    pub fn is_damage(&self) -> bool {
        use rusqlite::ErrorCode as Sqlite;
        match self {
            Self::Sql(error) => !matches!(
                error.sqlite_error_code(),
                Some(
                    Sqlite::DatabaseBusy
                        | Sqlite::DatabaseLocked
                        | Sqlite::OutOfMemory
                        | Sqlite::DiskFull
                        | Sqlite::SystemIoFailure
                        | Sqlite::CannotOpen
                        | Sqlite::FileLockingProtocolFailed
                        | Sqlite::PermissionDenied
                        | Sqlite::ReadOnly
                        | Sqlite::OperationInterrupted
                )
            ),
            Self::Unreadable(_) | Self::Newer { .. } | Self::Broken(_) => true,
            _ => false,
        }
    }

    /// Whether SQLite can make nothing of the file. No change that is written to it leads there.
    pub fn is_corrupt(&self) -> bool {
        use rusqlite::ErrorCode as Sqlite;
        matches!(self, Self::Sql(error) if matches!(
            error.sqlite_error_code(),
            Some(Sqlite::DatabaseCorrupt | Sqlite::NotADatabase)
        ))
    }
}

/// Looks a second time before a file is taken for damaged. SQLite can say "malformed" of a read that
/// failed once.
pub fn twice<T>(look: impl Fn() -> Result<T>) -> Result<T> {
    match look() {
        Err(error) if error.is_damage() => look(),
        first => first,
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Unreadable(error.to_string())
    }
}

impl From<Broken> for StoreError {
    fn from(broken: Broken) -> Self {
        Self::Broken(broken)
    }
}
