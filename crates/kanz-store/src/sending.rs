//! The budget file as another machine of the owner gets it: whole, at one version, and with nothing of
//! this machine in it (R3 in `docs/architecture/sync.md`).

use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::log::read_version;
use crate::machine::{beside, forget_connections, remove_whole};
use crate::room::has_room;
use crate::schema::{copy_unsaved, open_reader};
use crate::{Result, StoreError};

/// A copy of the budget to send. It has no name any more, so the disk has its room again when this is
/// dropped, and after a crash.
#[derive(Debug)]
pub struct ToSend {
    pub file: File,
    /// The version of the budget in it.
    pub version: u64,
}

/// Where the copy lies while it is made: `kanz.db.sending`. The next one, or whoever opens the budget
/// next, removes one that is left of a crash.
pub fn sending_file(path: &Path) -> PathBuf {
    beside(path, ".sending")
}

/// What has to be free beside the copy, so that the changes made meanwhile have room.
const SPARE: u64 = 16 << 20;

/// Copies the budget at `path` for another machine, while it is in use. No write waits for it. Make
/// one at a time.
pub fn to_send(path: &Path) -> Result<ToSend> {
    let to = sending_file(path);
    remove_whole(&to)?;
    let size = |path: &Path| fs::metadata(path).map_or(0, |file| file.len());
    let bytes = size(path) + size(&beside(path, "-wal"));
    let folder = path.parent().unwrap_or(Path::new("."));
    if !has_room(folder, bytes + SPARE)? {
        return Err(StoreError::Io(ErrorKind::StorageFull.into()));
    }
    let made = make(path, &to);
    // Its name goes at once, whether it is whole or not.
    remove_whole(&to)?;
    made
}

fn make(path: &Path, to: &Path) -> Result<ToSend> {
    // What was deleted is in no page of it.
    copy_unsaved(&open_reader(path)?, to)?;
    let sql = Connection::open(to)?;
    sql.pragma_update_and_check(None, "journal_mode", "off", |_| Ok(()))?;
    sql.pragma_update(None, "synchronous", "off")?;
    // The numbers it loses leave no trace either.
    sql.pragma_update(None, "secure_delete", true)?;
    forget_connections(&sql)?;
    let version = sql.query_row(
        "SELECT coalesce(max(version), 0) FROM applications",
        [],
        |row| read_version(row, 0),
    )?;
    sql.close().map_err(|(_, error)| error)?;
    let file = File::open(to)?;
    Ok(ToSend { file, version })
}
