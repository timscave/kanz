//! Opening the file and bringing it to the version this program knows.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::{Result, StoreError};

/// Each brings the file from the version before it. One that was released is never edited.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_budget.sql"),
    include_str!("../migrations/0002_no_cleared.sql"),
    include_str!("../migrations/0003_one_title.sql"),
];

/// The version of the file this program writes.
pub const FILE_VERSION: usize = MIGRATIONS.len();

/// The connection that writes. Creates the file when there is none.
pub fn open_writer(path: &Path) -> Result<Connection> {
    open_with(path, MIGRATIONS)
}

/// A connection that only reads.
pub fn open_reader(path: &Path) -> Result<Connection> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    tune(&connection)?;
    Ok(connection)
}

fn tune(connection: &Connection) -> Result<()> {
    connection.set_prepared_statement_cache_capacity(128);
    connection.pragma_update(None, "busy_timeout", 5000)?;
    connection.pragma_update(None, "cache_size", -16_000)?;
    connection.pragma_update(None, "mmap_size", 268_435_456)?;
    connection.pragma_update(None, "temp_store", "memory")?;
    Ok(())
}

fn open_with(path: &Path, migrations: &[&str]) -> Result<Connection> {
    let mut connection = Connection::open(path)?;
    tune(&connection)?;
    // A commit is safe from a crash of the program at once, and from a power cut once SQLite has
    // moved the log into the file. That is what lets a write answer in milliseconds.
    connection.pragma_update(None, "journal_mode", "wal")?;
    connection.pragma_update(None, "synchronous", "normal")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    migrate(&mut connection, path, migrations)?;
    Ok(connection)
}

pub fn file_version(connection: &Connection) -> Result<usize> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    usize::try_from(version).map_err(|_| StoreError::Unreadable(format!("version {version}")))
}

/// Where the copy made before a migration is kept, beside the file.
pub fn copy_before_migration(path: &Path, version: usize) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".version-{version}"));
    path.with_file_name(name)
}

fn migrate(connection: &mut Connection, path: &Path, migrations: &[&str]) -> Result<()> {
    let from = file_version(connection)?;
    if from > migrations.len() {
        return Err(StoreError::Newer {
            file: from,
            known: migrations.len(),
        });
    }
    if from == migrations.len() {
        return Ok(());
    }
    if from > 0 {
        let copy = copy_before_migration(path, from);
        if copy.exists() {
            std::fs::remove_file(&copy)?;
        }
        connection.execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;
    }
    let transaction = connection.transaction()?;
    for migration in &migrations[from..] {
        transaction.execute_batch(migration)?;
    }
    transaction.pragma_update(
        None,
        "user_version",
        i64::try_from(migrations.len()).unwrap_or(i64::MAX),
    )?;
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "CREATE TABLE one (id INTEGER PRIMARY KEY, name TEXT) STRICT;";
    const SECOND: &str = "ALTER TABLE one ADD COLUMN note TEXT NOT NULL DEFAULT 'none';";

    #[test]
    fn a_file_of_an_earlier_version_is_copied_and_brought_up() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("budget.db");
        let first = open_with(&path, &[FIRST]).unwrap();
        first
            .execute("INSERT INTO one (name) VALUES ('kept')", [])
            .unwrap();
        drop(first);

        let second = open_with(&path, &[FIRST, SECOND]).unwrap();
        assert_eq!(file_version(&second).unwrap(), 2);
        let row: (String, String) = second
            .query_row("SELECT name, note FROM one", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(row, ("kept".into(), "none".into()));

        let copy = Connection::open(copy_before_migration(&path, 1)).unwrap();
        assert_eq!(file_version(&copy).unwrap(), 1);
    }

    #[test]
    fn a_migration_that_fails_leaves_the_file_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("budget.db");
        drop(open_with(&path, &[FIRST]).unwrap());
        assert!(open_with(&path, &[FIRST, SECOND, "not sql"]).is_err());
        assert_eq!(
            file_version(&open_with(&path, &[FIRST]).unwrap()).unwrap(),
            1
        );
    }

    #[test]
    fn a_file_of_a_later_version_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("budget.db");
        drop(open_with(&path, &[FIRST, SECOND]).unwrap());
        let refused = open_with(&path, &[FIRST]).unwrap_err();
        assert!(matches!(refused, StoreError::Newer { file: 2, known: 1 }));
    }
}
