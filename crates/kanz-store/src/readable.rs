//! Whether a budget file can still be read while it is served.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rusqlite::Connection;

use crate::log::Words;
use crate::records::{self, TRANSACTION, read_transactions};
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

/// Reads every page of a file, with what its log has, and then all that a start reads. False for one that is
/// damaged. Others may read and write it meanwhile, and what they still remember of it says nothing here.
///
/// SQLite finds nothing wrong with a page where one letter went bad, and Kanz cannot start with it.
/// **This is the one answer to whether a budget is lost:** a start, a file that takes the place of another, and
/// whoever finds something wrong while Kanz runs all go by it. The file has the format of this version of Kanz.
pub fn can_be_read(path: &Path) -> Result<bool> {
    is_read(path, reads_all_of_a_start)
}

/// The same for the pages alone. It is for a file that would be removed otherwise: one of an earlier version of
/// Kanz has another format, and one with a bad letter still has all the rest.
pub(crate) fn has_whole_pages(path: &Path) -> Result<bool> {
    is_read(path, |_| Ok(()))
}

fn is_read(path: &Path, more: fn(&Connection) -> Result<()>) -> Result<bool> {
    let read = || -> Result<()> {
        let sql = open_reader(path)?;
        let says: String = sql.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        match &*says {
            "ok" => more(&sql),
            _ => Err(StoreError::Unreadable(says)),
        }
    };
    match twice(read) {
        Ok(()) => Ok(true),
        Err(error) if error.is_damage() => Ok(false),
        Err(error) => Err(error),
    }
}

/// What [`crate::Store`] and the commands have in memory: the budget, every transaction and the words of
/// History. All of it is of one moment, since a change may come in between.
fn reads_all_of_a_start(sql: &Connection) -> Result<()> {
    let one_moment = sql.unchecked_transaction()?;
    one_moment.query_row("SELECT identity, replaced FROM budget", [], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    records::load(&one_moment)?;
    let all = format!("SELECT {TRANSACTION} FROM transactions t");
    read_transactions(&one_moment, &all, [])?;
    Words::load(&one_moment)?;
    Ok(())
}
