//! Whether a budget file can still be read while it is served.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::{Result, StoreError, open_reader, twice};

/// When a file was last written, and what it was like then. SQLite writes `kanz.db` only now and then,
/// since every commit goes to `kanz.db-wal` first. So another one of these is seldom by its own doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    at: (i64, i64),
    length: u64,
    file: (u64, u64),
}

/// Nothing when there is no such file. The file is not opened: closing it would end the locks that
/// SQLite has on it in this program.
pub fn written(path: &Path) -> Result<Option<Written>> {
    match fs::metadata(path) {
        Ok(found) => Ok(Some(Written {
            at: (found.mtime(), found.mtime_nsec()),
            length: found.len(),
            file: (found.dev(), found.ino()),
        })),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Reads every page of a file, with what its log has. False for one that is damaged. Others may read and
/// write it meanwhile, and what they still remember of it says nothing here.
pub fn can_be_read(path: &Path) -> Result<bool> {
    let read = || -> Result<()> {
        let sql = open_reader(path)?;
        let says: String = sql.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        match &*says {
            "ok" => Ok(()),
            _ => Err(StoreError::Unreadable(says)),
        }
    };
    match twice(read) {
        Ok(()) => Ok(true),
        Err(error) if error.is_damage() => Ok(false),
        Err(error) => Err(error),
    }
}
