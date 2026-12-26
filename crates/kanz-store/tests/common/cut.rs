//! A file as a power cut leaves it in the middle of a write.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

/// What SQLite keeps of a file at `path` while it writes to it.
pub fn journal(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push("-journal");
    name.into()
}

/// Begins to delete what is in `table`, and writes a part of that to the file. What was there is in the
/// `-journal` until it ends.
pub fn write_a_part(path: &Path, table: &str) -> Connection {
    let sql = Connection::open(path).unwrap();
    sql.pragma_update_and_check(None, "journal_mode", "delete", |_| Ok(()))
        .unwrap();
    sql.pragma_update(None, "foreign_keys", false).unwrap();
    // So little room that it writes before the end.
    sql.pragma_update(None, "cache_size", 1).unwrap();
    sql.execute_batch(&format!("BEGIN; DELETE FROM {table};"))
        .unwrap();
    // SQLite writes the first byte once the rest is on the disk. Without it this is nothing.
    assert_ne!(std::fs::read(journal(path)).unwrap()[0], 0);
    sql
}

/// Leaves the file at `path` as a cut does then: half of it is gone, and it says so nowhere.
pub fn cut(path: &Path, table: &str) {
    let whole = std::fs::read(path).unwrap();
    let writes = write_a_part(path, table);
    let half = [path.to_owned(), journal(path)].map(|one| (std::fs::read(&one).unwrap(), one));
    writes.execute_batch("ROLLBACK").unwrap();
    drop(writes);
    assert_ne!(half[0].0, whole);
    for (content, one) in half {
        std::fs::write(one, content).unwrap();
    }
}
