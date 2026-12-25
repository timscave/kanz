use std::fmt;

use kanz_core::{Broken, Id};

use crate::ChangeHead;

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
    /// The change does not fit the budget.
    Broken(Broken),
    /// Something the write touches changed since the version it was based on.
    Stale(Vec<ChangeHead>),
    /// Later changes depend on the one to undo.
    Depends(Vec<ChangeHead>),
    /// Changes made or undone since stand in the way of an undo or a redo, newest first.
    InTheWay(Vec<ChangeHead>),
    /// A balancing change cannot take back what this one did.
    NoBalance,
    /// More changes would go with it than were asked for.
    TooMany,
    UnknownChange(Id),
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
            Self::Broken(broken) => write!(f, "the change does not fit the budget: {broken}"),
            Self::Stale(_) => write!(f, "it changed in the meantime"),
            Self::Depends(_) => write!(f, "later changes depend on it"),
            Self::InTheWay(_) => write!(f, "changes made since are in the way"),
            Self::NoBalance => write!(f, "a balancing change cannot take it back"),
            Self::TooMany => write!(f, "too many changes would go with it"),
            Self::UnknownChange(id) => write!(f, "there is no change {id}"),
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

    /// Whether a file cannot be read for what is in it, and will not be readable later either. A disk
    /// that is full or a file that is not allowed is another thing.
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
                        | Sqlite::CannotOpen
                        | Sqlite::PermissionDenied
                        | Sqlite::ReadOnly
                        | Sqlite::OperationInterrupted
                )
            ),
            Self::Unreadable(_) | Self::Newer { .. } | Self::Broken(_) => true,
            _ => false,
        }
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
