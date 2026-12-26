//! Writes that go together: all of them, or none.

use std::ops::Deref;

use rusqlite::Connection;

use crate::Result;

/// Whether the one that begins here is the outermost. One in the middle of another is a part of it.
pub(crate) fn begin(sql: &Connection) -> Result<bool> {
    let is_outermost = sql.is_autocommit();
    sql.execute_batch("SAVEPOINT together")?;
    Ok(is_outermost)
}

/// Only the outermost is a commit for SQLite. It is refused when the file is not as it was left (see
/// [`crate::Place`]).
pub(crate) fn keep(sql: &Connection) -> Result<()> {
    Ok(sql.execute_batch("RELEASE together")?)
}

/// `RELEASE` would be a commit here too, of nothing. When that is refused SQLite stays in the middle of
/// it, and takes what is written next for a part of it, which then gets into no file.
pub(crate) fn go_back(sql: &Connection, is_outermost: bool) {
    let back = if is_outermost {
        "ROLLBACK"
    } else {
        "ROLLBACK TO together; RELEASE together"
    };
    // It fails when SQLite went back by itself, as on a full disk, and nothing is left to do.
    let _ = sql.execute_batch(back);
}

/// Goes back when it is dropped before it is kept.
pub(crate) struct Together<'a> {
    sql: &'a Connection,
    is_outermost: bool,
    is_kept: bool,
}

impl<'a> Together<'a> {
    pub(crate) fn begin(sql: &'a Connection) -> Result<Self> {
        Ok(Self {
            sql,
            is_outermost: begin(sql)?,
            is_kept: false,
        })
    }

    pub(crate) fn keep(mut self) -> Result<()> {
        keep(self.sql)?;
        self.is_kept = true;
        Ok(())
    }
}

impl Deref for Together<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.sql
    }
}

impl Drop for Together<'_> {
    fn drop(&mut self) {
        if !self.is_kept {
            go_back(self.sql, self.is_outermost);
        }
    }
}
