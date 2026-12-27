//! Opening the two files and bringing each to the version this program knows.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use rusqlite::config::DbConfig;
use rusqlite::wal::CheckpointMode;
use rusqlite::{Connection, ErrorCode, OpenFlags, Row};

use crate::error::twice;
use crate::machine::{BUDGET_FILE, beside};
use crate::step::{step, step_in_the_commit};
use crate::{Result, StoreError, records};

/// Each brings the budget file from the version before it. One that was released is never edited.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_budget.sql"),
    include_str!("../migrations/0002_no_cleared.sql"),
    include_str!("../migrations/0003_one_title.sql"),
    include_str!("../migrations/0004_sync.sql"),
];

/// The same for `queue.db`.
const MACHINE_MIGRATIONS: &[&str] = &[
    include_str!("../migrations/queue/0001_machine.sql"),
    include_str!("../migrations/queue/0002_joined.sql"),
    include_str!("../migrations/queue/0003_queue.sql"),
    include_str!("../migrations/queue/0004_conflicts.sql"),
    include_str!("../migrations/queue/0005_set_aside_for_its_format.sql"),
    include_str!("../migrations/queue/0006_names.sql"),
    include_str!("../migrations/queue/0007_in_front.sql"),
];

/// The version of the file this program writes.
pub const FILE_VERSION: usize = MIGRATIONS.len();

/// The first version of the budget file that has an identity, and none of what belongs to a machine.
pub const WITH_IDENTITY: usize = 4;

/// How long another connection is waited for, in milliseconds.
const BUSY: i64 = 5000;

/// How a budget file is opened that may be of an earlier version.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Opening<'a> {
    /// Back it up beside itself before it is changed.
    pub(crate) back_up: bool,
    /// What a file gets as its identity that is older than identities. A random one without it.
    pub(crate) identity: Option<&'a str>,
}

/// The connection that writes. Creates the file when there is none. The caller says with
/// [`keep_the_log`] that the file is whole.
pub(crate) fn open_writer(path: &Path, opening: Opening<'_>) -> Result<Connection> {
    let mut connection = connect(path)?;
    let from = file_version(&connection)?;
    let old = (1..WITH_IDENTITY).contains(&from);
    if old {
        // The hashes of the tokens leave no trace in the pages they were in.
        connection.pragma_update(None, "secure_delete", true)?;
    }
    let back_up = |copy: &Path| if old { forget_apps(copy) } else { Ok(()) };
    let back_up = opening.back_up.then_some(back_up);
    migrate(&mut connection, path, MIGRATIONS, back_up, |sql| {
        if let Some(identity) = opening.identity.filter(|_| old) {
            sql.execute("UPDATE budget SET identity = ?1", [identity])?;
        }
        Ok(())
    })?;
    if old {
        connection.pragma_update(None, "secure_delete", false)?;
        step("the budget is migrated");
    }
    Ok(connection)
}

/// The connection to `queue.db`. Creates the file when there is none.
pub(crate) fn open_machine(path: &Path) -> Result<Connection> {
    let mut connection = connect(path)?;
    // It is not backed up. The copy would have the token of the main server (R3), and an app that was
    // revoked since would get in again with it. What waits in it is copied without them when it changes:
    // `Machine::bring_to`.
    let no_backup = None::<fn(&Path) -> Result<()>>;
    migrate(&mut connection, path, MACHINE_MIGRATIONS, no_backup, |_| {
        Ok(())
    })?;
    keep_the_log(&connection, false)?;
    Ok(connection)
}

/// A connection that only reads. What was cut in the middle is taken back first.
pub fn open_reader(path: &Path) -> Result<Connection> {
    take_back(path);
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    tune(&connection)?;
    Ok(connection)
}

/// The same for a file that has to stay as it is. Nothing is taken back, so it cannot be read after a cut.
/// Nor is it mapped: somebody may write to it, and to read what is not there any more ends the program.
pub(crate) fn open_to_compare(path: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)?;
    connection.pragma_update(None, "busy_timeout", BUSY)?;
    connection.pragma_update(None, "mmap_size", 0)?;
    Ok(connection)
}

/// A connection that reads the file alone, as if it had no `-wal`: `immutable` has SQLite leave that one be.
/// SQLite opens it, since a file that is opened beside it and closed ends the locks that it has on it.
pub(crate) fn open_alone(path: &Path) -> Result<Connection> {
    let mut name = b"file:".to_vec();
    for byte in path.as_os_str().as_bytes() {
        match byte {
            b'%' | b'?' | b'#' => name.extend(format!("%{byte:02X}").bytes()),
            _ => name.push(*byte),
        }
    }
    name.extend(b"?immutable=1");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_URI;
    let connection = Connection::open_with_flags(OsStr::from_bytes(&name), flags)?;
    connection.pragma_update(None, "mmap_size", 0)?;
    Ok(connection)
}

/// Whether Kanz can go on with a file that this program has open. It is written in a file whether it has a
/// `-wal`, and Kanz leaves each one with that. One that was never opened, such as a new backup, says that it has
/// none, and SQLite changes that only while nobody else has the file. With a commit in the log it is taken as it
/// is.
pub(crate) fn takes_a_log(path: &Path) -> Result<bool> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)?;
    keep_the_log(&connection, true)?;
    connection.pragma_update(None, "busy_timeout", 0)?;
    let mode = |row: &Row<'_>| row.get::<_, String>(0);
    match connection.pragma_update_and_check(None, "journal_mode", "wal", mode) {
        Err(error) if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => Ok(false),
        mode => Ok(mode? == "wal"),
    }
}

/// Whether a write to the file at `path` was cut, or goes on.
pub(crate) fn has_a_journal(path: &Path) -> bool {
    std::fs::metadata(beside(path, "-journal")).is_ok_and(|journal| journal.len() > 0)
}

/// Takes back a write that was cut in the middle of the file. The file is then half of one thing and half
/// of another, and what it was is in the `-journal` beside it. SQLite puts that back as soon as somebody
/// opens the file to write, and lets nobody read it before.
///
/// It leaves a write that goes on alone, since that one holds a lock. When it cannot be done, whoever
/// opens the file is told why.
pub(crate) fn take_back(path: &Path) {
    if !has_a_journal(path) {
        return;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let taken = || -> Result<i64> {
        let connection = Connection::open_with_flags(path, flags)?;
        connection.pragma_update(None, "busy_timeout", BUSY)?;
        // Opening alone does not look at the file.
        Ok(connection.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))?)
    };
    let _ = taken();
}

/// What is mapped is read twice as fast after a write, in the longest lists. It has one price: while somebody
/// copies another file over the budget it is short for a moment, and a read of what is not there then ends
/// the program. So a read looks at the file first: see [`crate::Place`].
fn tune(connection: &Connection) -> Result<()> {
    connection.set_prepared_statement_cache_capacity(128);
    connection.pragma_update(None, "busy_timeout", BUSY)?;
    connection.pragma_update(None, "cache_size", -16_000)?;
    connection.pragma_update(None, "mmap_size", 268_435_456)?;
    connection.pragma_update(None, "temp_store", "memory")?;
    Ok(())
}

pub(crate) fn connect(path: &Path) -> Result<Connection> {
    let mut connection = Connection::open(path)?;
    // A file that turns out to be damaged keeps its `-wal`, which may be all that is good of it.
    keep_the_log(&connection, true)?;
    tune(&connection)?;
    // It is written in the file itself that it has a `-wal` from now on.
    let is_the_budget = path.file_name().is_some_and(|name| name == BUDGET_FILE);
    step_in_the_commit(
        &mut connection,
        is_the_budget.then_some("in the middle of opening the budget"),
    )?;
    connection.pragma_update(None, "journal_mode", "wal")?;
    step_in_the_commit(&mut connection, None)?;
    // A commit is on the disk before it is answered (R8): another machine may have it a moment
    // later.
    connection.pragma_update(None, "synchronous", "full")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    Ok(connection)
}

/// The connection to a file that nobody needs after a crash. It never waits for the disk, and puts nothing
/// in order when it is closed.
pub(crate) fn open_unsaved(path: &Path) -> Result<Connection> {
    let connection = Connection::open(path)?;
    keep_the_log(&connection, true)?;
    tune(&connection)?;
    // First, or the change to the `-wal` is waited for.
    connection.pragma_update(None, "synchronous", "off")?;
    connection.pragma_update(None, "journal_mode", "wal")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    Ok(connection)
}

/// Moves the `-wal` into the file and empties it, when there is something in it. What a migration took
/// out of the file is still in its pages until then. A reader keeps it from that, and is waited for
/// half a second only: closing the file does it too, or else the next start.
pub(crate) fn empty_the_log(connection: &Connection, path: &Path) -> Result<()> {
    if !std::fs::metadata(beside(path, "-wal")).is_ok_and(|log| log.len() > 0) {
        return Ok(());
    }
    move_the_log(connection)
}

/// The same, whatever is at the path of the file by now.
pub(crate) fn move_the_log(connection: &Connection) -> Result<()> {
    connection.pragma_update(None, "busy_timeout", 500)?;
    // Nothing is lost when it fails: every commit is in the log.
    let _ = connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    connection.pragma_update(None, "busy_timeout", BUSY)?;
    Ok(())
}

/// Puts as much of the `-wal` into the file as can be without waiting for anybody. Whether that is all of it.
pub(crate) fn put_the_log_in(connection: &Connection) -> Result<bool> {
    let (pages, put_in) = connection.wal_checkpoint_v2(None::<&str>, CheckpointMode::PASSIVE)?;
    Ok(pages == put_in)
}

/// Whether a file could be opened as a budget and brought to this version. It changes nothing.
pub(crate) fn would_open(path: &Path) -> Result<bool> {
    let tried = || -> Result<()> {
        let mut connection = connect(path)?;
        let from = file_version(&connection)?;
        let all = connection.transaction()?;
        for migration in MIGRATIONS.get(from..).unwrap_or_default() {
            all.execute_batch(migration)?;
        }
        records::load(&all)?;
        Ok(all.rollback()?)
    };
    match twice(tried) {
        Ok(()) => Ok(true),
        Err(error) if error.is_damage() => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether the `-wal` stays when the file is closed. SQLite puts it in the file and removes it
/// otherwise.
pub(crate) fn keep_the_log(connection: &Connection, keep: bool) -> Result<()> {
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, keep)?;
    Ok(())
}

pub fn file_version(connection: &Connection) -> Result<usize> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    usize::try_from(version).map_err(|_| StoreError::Unreadable(format!("version {version}")))
}

/// Where the backup made before a migration is kept, beside the file.
pub fn copy_before_migration(path: &Path, version: usize) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".version-{version}"));
    path.with_file_name(name)
}

/// How the name goes on of a copy that is made before what waits is brought to another data format.
pub(crate) const OF_A_FORMAT: &str = ".format-";

/// Where the first copy with this format is kept: `queue.db.format-1`. The next one is
/// `queue.db.format-1-2`.
pub fn copy_before_format(path: &Path, format: i64) -> PathBuf {
    beside(path, &format!("{OF_A_FORMAT}{format}"))
}

/// Writes a file whole and consistent to another one, for its owner alone: SQLite gives it the mode
/// of any new file. It is on the disk when this returns.
pub(crate) fn copy_whole(connection: &Connection, to: &Path) -> Result<()> {
    let copied = vacuum_into(connection, to).and_then(|()| on_the_disk(to));
    if copied.is_err() {
        let _ = std::fs::remove_file(to);
    }
    copied
}

/// The same for a copy that nobody needs after a crash. It does not wait for the disk, which has the
/// writes of the budget to do. The connection is for this alone.
pub(crate) fn copy_unsaved(connection: &Connection, to: &Path) -> Result<()> {
    connection.pragma_update(None, "synchronous", "off")?;
    vacuum_into(connection, to)
}

fn vacuum_into(connection: &Connection, to: &Path) -> Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)?;
    connection.execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
    Ok(())
}

/// Puts the log of a file that nobody has open into it, and waits until all of it is on the disk. When it cannot
/// be done, as on a full disk, the file and its log are what they were.
pub(crate) fn in_one_file(path: &Path) -> Result<()> {
    let connection = Connection::open(path)?;
    connection.pragma_update(None, "synchronous", "full")?;
    let mode = connection.pragma_update_and_check(None, "journal_mode", "delete", |row| {
        row.get::<_, String>(0)
    })?;
    connection.close().map_err(|(_, error)| error)?;
    if mode != "delete" {
        return Err(std::io::Error::other("another program has the file open").into());
    }
    on_the_disk(path)
}

/// Waits until a file is on the disk, and its name in its folder.
pub(crate) fn on_the_disk(path: &Path) -> Result<()> {
    File::open(path)?.sync_all()?;
    if let Some(folder) = path.parent() {
        File::open(folder)?.sync_all()?;
    }
    Ok(())
}

/// Takes what belongs to a machine out of a budget file of 0.2.0 or before, which stays one of that
/// version.
fn forget_apps(copy: &Path) -> Result<()> {
    let connection = Connection::open(copy)?;
    connection.pragma_update(None, "secure_delete", true)?;
    connection.execute_batch("BEGIN; DELETE FROM connections; DELETE FROM admin_log; COMMIT")?;
    drop(connection);
    on_the_disk(copy)
}

fn migrate(
    connection: &mut Connection,
    path: &Path,
    migrations: &[&str],
    back_up: Option<impl FnOnce(&Path) -> Result<()>>,
    finish: impl FnOnce(&Connection) -> Result<()>,
) -> Result<()> {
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
    if let Some(back_up) = back_up.filter(|_| from > 0) {
        let copy = copy_before_migration(path, from);
        if copy.exists() {
            std::fs::remove_file(&copy)?;
        }
        copy_whole(connection, &copy)?;
        back_up(&copy)?;
        step("the file is backed up");
    }
    let transaction = connection.transaction()?;
    for migration in &migrations[from..] {
        transaction.execute_batch(migration)?;
    }
    finish(&transaction)?;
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
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const FIRST: &str = "CREATE TABLE one (id INTEGER PRIMARY KEY, name TEXT) STRICT;";
    const SECOND: &str = "ALTER TABLE one ADD COLUMN note TEXT NOT NULL DEFAULT 'none';";

    fn open_with(path: &Path, migrations: &[&str]) -> Result<Connection> {
        let mut connection = connect(path)?;
        let as_it_is = Some(|_: &Path| Ok(()));
        migrate(&mut connection, path, migrations, as_it_is, |_| Ok(()))?;
        Ok(connection)
    }

    #[test]
    fn a_file_is_read_alone_without_its_log() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("100%20 of it? #1");
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("budget.db");
        assert!(open_alone(&path).is_err());

        let open = open_with(&path, &[FIRST]).unwrap();
        let add = || open.execute("INSERT INTO one (name) VALUES ('more')", []);
        let alone = || -> i64 {
            let alone = open_alone(&path).unwrap();
            (alone.query_row("SELECT count(*) FROM one", [], |row| row.get(0))).unwrap()
        };
        add().unwrap();
        assert!(put_the_log_in(&open).unwrap());
        assert_eq!(alone(), 1);
        add().unwrap();
        let of = |path: &Path| std::fs::read(path).unwrap();
        let log = beside(&path, "-wal");
        let (file, there) = (of(&path), of(&log));
        assert_eq!(alone(), 1);
        assert!(of(&path) == file && of(&log) == there);

        // Somebody reads what was there before the next one, and that much has to stay in the log.
        let reads = open_reader(&path).unwrap();
        reads
            .execute_batch("BEGIN; SELECT count(*) FROM one")
            .unwrap();
        add().unwrap();
        assert!(!put_the_log_in(&open).unwrap());
        reads.execute_batch("COMMIT").unwrap();
        assert!(put_the_log_in(&open).unwrap());
        assert_eq!(alone(), 3);
    }

    #[test]
    fn a_file_of_an_earlier_version_is_backed_up_and_brought_up() {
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

        // `VACUUM INTO` alone would leave it readable for everyone.
        let copy = copy_before_migration(&path, 1);
        let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let copy = Connection::open(copy).unwrap();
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

    /// R8.
    #[test]
    fn a_commit_is_on_the_disk_before_it_is_answered() {
        let folder = tempfile::tempdir().unwrap();
        let budget = open_writer(&folder.path().join("kanz.db"), Opening::default()).unwrap();
        let machine = open_machine(&folder.path().join("queue.db")).unwrap();
        for file in [budget, machine] {
            let read = |name| -> String {
                file.pragma_query_value(None, name, |row| {
                    row.get_ref(0).map(|value| match value {
                        rusqlite::types::ValueRef::Integer(number) => number.to_string(),
                        other => other.as_str().unwrap().to_owned(),
                    })
                })
                .unwrap()
            };
            assert_eq!(
                (read("synchronous"), read("journal_mode")),
                ("2".into(), "wal".into())
            );
        }
    }
}
