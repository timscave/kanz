//! Whether a budget file can still be read while it is served.

use std::path::Path;

use crate::{Result, StoreError, open_reader, twice};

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
