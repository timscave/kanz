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

/// Where the file to send lies while it is made: `kanz.db.sending`. The next one, or whoever opens the
/// budget next, removes one that is left of a crash.
pub fn sending_file(path: &Path) -> PathBuf {
    beside(path, ".sending")
}

/// A first copy, which still has what belongs to this machine.
fn first_copy(path: &Path) -> PathBuf {
    beside(path, ".sending-first")
}

/// Removes what a crash left of a file to send.
pub(crate) fn remove_sending(path: &Path) -> Result<()> {
    remove_whole(&first_copy(path))?;
    remove_whole(&sending_file(path))
}

/// What has to be free beside a copy of the budget, so that the changes made meanwhile have room.
pub(crate) const SPARE: u64 = 16 << 20;

/// Copies the budget at `path` for another machine, while it is in use. No write waits for it. Make
/// one at a time.
pub fn to_send(path: &Path) -> Result<ToSend> {
    remove_sending(path)?;
    let size = |path: &Path| fs::metadata(path).map_or(0, |file| file.len());
    let bytes = size(path) + size(&beside(path, "-wal"));
    let folder = path.parent().unwrap_or(Path::new("."));
    if !has_room(folder, bytes * 2 + SPARE)? {
        return Err(StoreError::Io(ErrorKind::StorageFull.into()));
    }
    let made = make(path);
    // The names go at once, whether it is whole or not.
    remove_sending(path)?;
    made
}

/// Copies it twice. The numbers of the apps are taken out of the first copy, and SQLite leaves parts
/// of what it deletes in its pages, also with `secure_delete`. The second one is written anew from what
/// the first one says, so it has none of that.
fn make(path: &Path) -> Result<ToSend> {
    let (first, to) = (first_copy(path), sending_file(path));
    copy_unsaved(&open_reader(path)?, &first)?;
    let sql = Connection::open(&first)?;
    sql.pragma_update_and_check(None, "journal_mode", "off", |_| Ok(()))?;
    sql.pragma_update(None, "synchronous", "off")?;
    forget_connections(&sql)?;
    let version = sql.query_row(
        "SELECT coalesce(max(version), 0) FROM applications",
        [],
        |row| read_version(row, 0),
    )?;
    copy_unsaved(&sql, &to)?;
    let file = File::open(to)?;
    Ok(ToSend { file, version })
}
