//! Somebody else puts something in the place of a budget that is open here (R4 in
//! `docs/architecture/sync.md`).

use std::array;
use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use kanz_core::{Change, Group};
use kanz_store::{Act, Area, Entry, Found, How, Store, StoreError, open_reader, whole_after};
use rusqlite::Connection;
use rusqlite::config::DbConfig;
use tempfile::TempDir;

struct Open {
    store: Store,
    folder: TempDir,
}

fn add(store: &mut Store) -> Result<u64, StoreError> {
    let entry = Entry {
        operation: "test".into(),
        area: Area::Budget,
        did: "Added a group".into(),
        reason: None,
        automatic: false,
        door: "app".into(),
    };
    let id = store.next_id();
    let group = Group {
        id,
        name: format!("Group {id}"),
        colour: "#0C787C".into(),
        position: id,
        hidden: false,
    };
    let done = store.commit(&entry, &Act::default(), vec![Change::new(group)], None);
    done.map(|applied| applied.version)
}

impl Open {
    /// With three changes, and a file beside it that has the first of them.
    fn new() -> Self {
        Self::with(|_| ())
    }

    /// The same, where `kanz.db` is a symbolic link to a file in another folder.
    fn through_a_link() -> Self {
        Self::with(|folder| {
            fs::create_dir(folder.join("real")).unwrap();
            Store::open(&folder.join("real/budget.db"))
                .and_then(Store::close)
                .unwrap();
            symlink("../real/budget.db", folder.join("data/kanz.db")).unwrap();
        })
    }

    fn with(before: impl FnOnce(&Path)) -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("data")).unwrap();
        before(folder.path());
        let mut store = Store::open(&folder.path().join("data/kanz.db")).unwrap();
        add(&mut store).unwrap();
        kanz_store::copy_file(store.path(), &folder.path().join("other.db")).unwrap();
        add(&mut store).unwrap();
        add(&mut store).unwrap();
        assert_eq!(store.place().look(), Found::AsLeft);
        Self { store, folder }
    }

    fn path(&self) -> PathBuf {
        self.store.path().to_owned()
    }

    fn other(&self) -> PathBuf {
        self.folder.path().join("other.db")
    }

    fn in_backups(&self) -> Vec<PathBuf> {
        in_backups(self.store.path())
    }
}

fn in_backups(path: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(path.with_file_name("backups"));
    let mut all: Vec<_> = (all.into_iter().flatten())
        .map(|one| one.unwrap().path())
        .collect();
    all.sort();
    all
}

/// A change that takes so many pages in the log. The writes of the store are small.
fn fill(store: &Store, pages: usize) -> Result<(), StoreError> {
    let length = pages * 4096;
    let sql = format!(
        "CREATE TABLE IF NOT EXISTS pages (id INTEGER PRIMARY KEY, bytes BLOB);
         REPLACE INTO pages VALUES (1, randomblob({length}));"
    );
    Ok(store.connection().execute_batch(&sql)?)
}

/// Somebody who reads, until it is dropped.
fn reads(path: &Path) -> Connection {
    let reader = open_reader(path).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let one = "SELECT replaced FROM budget";
    reader.query_row(one, [], |_| Ok(())).unwrap();
    reader
}

fn version(path: &Path) -> u64 {
    let own = tempfile::tempdir().unwrap();
    let own = own.path().join("own.db");
    fs::copy(path, &own).unwrap();
    let store = Store::open(&own).unwrap();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    store.budget().version
}

fn moved(open: &Open) {
    fs::rename(open.other(), open.path()).unwrap();
}

fn copied(open: &Open) {
    fs::copy(open.other(), open.path()).unwrap();
}

fn removed(open: &Open) {
    fs::remove_file(open.path()).unwrap();
}

type Put = fn(&Open);
const WAYS: [(Put, Found); 3] = [
    (moved, Found::Another),
    (copied, Found::Written),
    (removed, Found::Gone),
];

type Write = fn(&mut Store) -> Result<(), StoreError>;
const WRITES: [Write; 5] = [
    |store| add(store).map(drop),
    |store| store.attempt(true, add)?.map(drop),
    |store| store.set_replaced(3),
    |store| store.undo(2, How::Alone, &Act::default()).map(drop),
    |store| {
        // From the log of another machine, which has one more.
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("main.db");
        kanz_store::copy_file(store.path(), &path)?;
        let mut main = Store::open(&path)?;
        let before = main.budget().version;
        add(&mut main)?;
        let log = whole_after(&open_reader(&path)?, before)?;
        store.accept(&log[0]).map(drop)
    },
];

/// Has each of them fail in the middle.
const FAILS: &str = "
    CREATE TEMP TRIGGER no_row BEFORE INSERT ON main.application_rows
        BEGIN SELECT RAISE(ABORT, 'it fails here'); END;
    CREATE TEMP TRIGGER no_count BEFORE UPDATE OF replaced ON main.budget
        WHEN new.replaced = 3 BEGIN SELECT RAISE(ABORT, 'it fails here'); END;";

/// Once a write is over, whoever writes to the file is somebody else.
#[test]
fn what_is_written_after_a_write_is_noticed() {
    for (at, write) in WRITES.into_iter().enumerate() {
        let mut open = Open::new();
        write(&mut open.store).unwrap();
        assert_eq!(open.store.place().look(), Found::AsLeft, "{at}");
        copied(&open);
        assert_eq!(open.store.place().look(), Found::Written, "{at}");
    }
}

/// Also when it failed.
#[test]
fn what_is_written_after_a_write_that_failed_is_noticed() {
    for (at, write) in WRITES.into_iter().enumerate() {
        let mut open = Open::new();
        open.store.connection().execute_batch(FAILS).unwrap();
        // That was no write of the store.
        open.store.set_replaced(2).unwrap();

        let failed = write(&mut open.store).unwrap_err().to_string();
        assert!(failed.contains("it fails here"), "{at}: {failed}");
        assert_eq!(open.store.place().look(), Found::AsLeft, "{at}");
        copied(&open);
        assert_eq!(open.store.place().look(), Found::Written, "{at}");
        assert!(write(&mut open.store).is_err());
        let (path, there) = (open.path(), fs::read(open.path()).unwrap());
        let Open { store, folder } = open;
        store.close().unwrap();
        assert!(fs::read(&path).unwrap() == there, "{at}");
        assert_eq!(Store::open(&path).unwrap().budget().version, 1, "{at}");
        drop(folder);
    }
}

/// SQLite writes to its log before the commit, when a change does not fit in its memory. The log is no
/// less its own for that.
#[test]
fn the_log_goes_too_when_a_large_change_was_refused() {
    // After a `cp` SQLite finds pages that do not fit together, and gets no further.
    let ways = WAYS
        .into_iter()
        .filter(|(_, found)| *found != Found::Written);
    for (put, found) in ways {
        let mut open = Open::new();
        let little_memory = "PRAGMA cache_size = 1; PRAGMA cache_spill = 1";
        open.store
            .connection()
            .execute_batch(little_memory)
            .unwrap();
        put(&open);
        let (path, there) = (open.path(), fs::read(open.path()).ok());
        let log = path.with_file_name("kanz.db-wal");
        let before = fs::metadata(&log).unwrap().len();
        let large = open.store.attempt(true, |store| fill(store, 250));
        assert!(large.is_err());
        assert!(fs::metadata(&log).unwrap().len() > before, "{found:?}");
        let Open { store, folder } = open;
        drop(store);
        assert!(!log.exists(), "{found:?}");
        assert!(fs::read(&path).ok() == there, "{found:?}");
        drop(folder);
    }
}

/// SQLite follows the link once, as it opens the file, and has its log there. What somebody does to the
/// link afterwards leaves the file where it is, whole, and the log is still a part of it.
#[test]
fn a_file_behind_a_link_is_known_by_what_the_link_leads_to() {
    let real = |open: &Open| open.folder.path().join("real/budget.db");
    type Does<'a> = &'a dyn Fn(&Open);
    let ways: [(&str, Does, Found, bool); 6] = [
        ("copied onto it", &copied, Found::Written, false),
        (
            "moved to where it leads",
            &|open| fs::rename(open.other(), real(open)).unwrap(),
            Found::Another,
            false,
        ),
        (
            "removed where it leads",
            &|open| fs::remove_file(real(open)).unwrap(),
            Found::Gone,
            false,
        ),
        ("moved onto it", &moved, Found::Another, true),
        (
            "led elsewhere",
            &|open| {
                fs::remove_file(open.path()).unwrap();
                symlink("../other.db", open.path()).unwrap();
            },
            Found::Another,
            true,
        ),
        ("removed", &removed, Found::Gone, true),
    ];
    let ends: [fn(Store); 2] = [drop, |store| store.close().unwrap()];
    for (what, put, found, is_whole) in ways {
        for end in ends {
            let mut open = Open::through_a_link();
            let (path, real) = (open.path(), real(&open));
            assert!(real.with_file_name("budget.db-wal").exists());
            // While somebody reads, SQLite cannot put what came since into the file.
            let reader = is_whole.then(|| reads(&path));
            add(&mut open.store).unwrap();
            put(&open);
            assert_eq!(open.store.place().look(), found, "{what}");
            let there = fs::read(&path).ok();
            let Open { store, folder } = open;
            end(store);
            drop(reader);

            assert!(fs::read(&path).ok() == there, "{what}");
            let kept = in_backups(&path);
            assert_eq!(kept.len(), 1, "{what}: {kept:?}");
            if found == Found::Written {
                assert!(kept[0].to_str().unwrap().ends_with(".db-wal"), "{kept:?}");
            } else {
                assert_eq!(version(&kept[0]), 4, "{what}");
            }
            if is_whole {
                assert_eq!(Store::open(&real).unwrap().budget().version, 4, "{what}");
            } else {
                let log = real.with_file_name("budget.db-wal");
                assert!(!log.exists(), "{what}");
            }
            if there.is_some() {
                assert_eq!(Store::open(&path).unwrap().budget().version, 1, "{what}");
            }
            drop(folder);
        }
    }
}

/// Many writes in one are one commit for SQLite, which is the outer one. A part of it may fail and be
/// left out.
#[test]
fn what_is_written_after_many_writes_in_one_is_noticed() {
    let many = |store: &mut Store| {
        for _ in 0..3 {
            add(store)?;
            // It is not next, and the one after it is.
            assert!(store.undo(99, How::Alone, &Act::default()).is_err());
            let none = store.attempt(false, add)?;
            assert!(none.is_ok());
        }
        Ok::<_, StoreError>(())
    };
    for keep in [true, false] {
        let mut open = Open::new();
        open.store.attempt(keep, many).unwrap().unwrap();
        let version = if keep { 6 } else { 3 };
        assert_eq!(open.store.budget().version, version);
        assert_eq!(open.store.place().look(), Found::AsLeft);
        copied(&open);
        assert_eq!(open.store.place().look(), Found::Written);
        assert!(open.store.attempt(keep, many).is_err() || !keep);
        let (path, there) = (open.path(), fs::read(open.path()).unwrap());
        let Open { store, folder } = open;
        drop(store);
        assert!(fs::read(&path).unwrap() == there, "{keep}");
        drop(folder);
    }
}

/// Nobody looked since. The commit itself finds out, whichever it is.
#[test]
fn nothing_is_committed_into_a_file_that_somebody_put_there() {
    for (put, found) in WAYS {
        for (at, write) in WRITES.into_iter().enumerate() {
            let mut open = Open::new();
            put(&open);
            let there = fs::read(open.path()).ok();
            for _ in 0..2 {
                assert!(write(&mut open.store).is_err(), "{found:?}, {at}");
            }
            assert_eq!(open.store.budget().version, 3);
            assert_eq!(open.store.place().look(), found);
            assert_eq!(fs::read(open.path()).ok(), there, "{found:?}, {at}");
        }
    }
}

/// The way back from a trial, and from a write that failed, writes nothing. If it stays open, SQLite
/// takes the next write for a part of it, which is then in no file and no log.
#[test]
fn nothing_is_said_to_be_saved_after_a_way_back() {
    for (put, found) in WAYS {
        for (at, write) in WRITES.into_iter().enumerate() {
            for is_trial in [true, false] {
                let mut open = Open::new();
                let before = open.store.budget();
                let fail = |open: &Open, fails: bool| {
                    let triggers = DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER;
                    let sql = open.store.connection();
                    sql.set_db_config(triggers, fails).unwrap();
                };
                open.store.connection().execute_batch(FAILS).unwrap();
                fail(&open, !is_trial);
                put(&open);
                if is_trial {
                    let _ = open.store.attempt(false, write);
                } else {
                    assert!(write(&mut open.store).is_err());
                    fail(&open, false);
                }
                let sql = open.store.connection();
                assert!(sql.is_autocommit(), "{found:?}, {at}, {is_trial}");
                assert!(write(&mut open.store).is_err(), "{found:?}, {at}");
                assert_eq!(open.store.budget(), before);
            }
        }
    }
}

/// However it ends, SQLite does not put its log into the file, and what was open is in `backups/`. A
/// write may have been refused before, which is how it is often found out.
#[test]
fn the_file_that_was_put_there_stays_as_it_is() {
    let ends: [fn(Store); 3] = [
        drop,
        |store| store.close().unwrap(),
        |mut store| {
            store.leave("today").unwrap();
            assert_eq!(store.place().look(), Found::AsLeft);
            drop(store);
        },
    ];
    let refused: [Option<Write>; 6] = array::from_fn(|at| at.checked_sub(1).map(|at| WRITES[at]));
    for (put, found) in WAYS {
        for (end, write) in ends
            .iter()
            .flat_map(|end| refused.map(|write| (end, write)))
        {
            let mut open = Open::new();
            put(&open);
            let (path, there) = (open.path(), fs::read(open.path()).ok());
            if let Some(write) = write {
                assert!(write(&mut open.store).is_err());
            }
            let Open { store, folder } = open;
            end(store);
            assert!(fs::read(&path).ok() == there, "{found:?}");
            for ending in ["kanz.db-wal", "kanz.db-shm"] {
                assert!(!path.with_file_name(ending).exists(), "{found:?}");
            }
            let kept = in_backups(&path);
            assert_eq!(kept.len(), 1, "{kept:?}");
            if found == Found::Written {
                assert!(kept[0].to_str().unwrap().ends_with(".db-wal"), "{kept:?}");
            } else {
                assert_eq!(version(&kept[0]), 3, "{found:?}");
            }
            drop(folder);
        }
    }
}

/// What Kanz writes there itself is no surprise: it puts the log into the file once that is long.
#[test]
fn a_file_that_only_this_program_writes_is_as_it_was_left() {
    let mut open = Open::new();
    let path = open.path();
    let (place, is_over) = (Arc::clone(open.store.place()), Arc::<AtomicBool>::default());
    // Somebody who reads looks while a write goes on.
    let looks = thread::spawn({
        let is_over = Arc::clone(&is_over);
        move || {
            while !is_over.load(Ordering::Relaxed) {
                assert_eq!(place.look(), Found::AsLeft);
            }
        }
    });
    let last_written = || fs::metadata(&path).unwrap().modified().unwrap();
    for _ in 0..12 {
        let before = last_written();
        add(&mut open.store).unwrap();
        assert_eq!(
            last_written(),
            before,
            "a commit alone does not write to it"
        );
        fill(&open.store, 1000).unwrap();
        assert_ne!(last_written(), before);
        assert_eq!(open.store.place().look(), Found::AsLeft);
    }
    is_over.store(true, Ordering::Relaxed);
    looks.join().unwrap();
    assert_eq!(open.store.leave("today").unwrap(), None);
    assert!(add(&mut open.store).is_ok(), "it goes on");
    assert_eq!(open.in_backups(), Vec::<PathBuf>::new());
}

/// While somebody reads for long, a part of the log has to stay. It is put into the file once they are
/// done, and SQLite then begins the log again from its start.
#[test]
fn the_log_does_not_grow_without_end() {
    let mut open = Open::new();
    let log = open.path().with_file_name("kanz.db-wal");
    let length = || fs::metadata(&log).unwrap().len();
    let write = |store: &mut Store| fill(store, 300).unwrap();
    for _ in 0..20 {
        write(&mut open.store);
    }
    // 1000 pages and what is written until it is noticed.
    let usual = length();
    assert!((4 << 20..8 << 20).contains(&usual), "{usual}");

    let reader = reads(&open.path());
    for _ in 0..20 {
        write(&mut open.store);
    }
    assert!(length() > usual * 3, "{}", length());
    drop(reader);
    write(&mut open.store);
    let grown = length();
    for _ in 0..20 {
        write(&mut open.store);
    }
    assert_eq!(length(), grown);
    assert_eq!(open.store.place().look(), Found::AsLeft);
    assert_eq!(open.store.leave("today").unwrap(), None);
}

/// Part of the budget may be in the log. Without it a file that somebody only touched would lose that.
#[test]
fn a_file_that_was_only_touched_keeps_its_log() {
    let open = Open::new();
    let path = open.path();
    let file = File::options().write(true).open(&path).unwrap();
    let later = SystemTime::now() + Duration::from_secs(5);
    file.set_modified(later).unwrap();
    drop(file);
    assert_eq!(open.store.place().look(), Found::Written);
    let Open { store, folder } = open;
    drop(store);
    assert!(path.with_file_name("kanz.db-wal").exists());
    assert_eq!(in_backups(&path), Vec::<PathBuf>::new());
    assert_eq!(Store::open(&path).unwrap().budget().version, 3);
    drop(folder);
}

/// The log beside the file is of somebody who has it open now.
#[test]
fn the_log_of_somebody_else_is_not_taken_away() {
    let open = Open::new();
    let path = open.path();
    for name in ["kanz.db", "kanz.db-wal", "kanz.db-shm"] {
        fs::remove_file(path.with_file_name(name)).unwrap();
    }
    fs::rename(open.other(), &path).unwrap();
    let mut other = Store::open(&path).unwrap();
    add(&mut other).unwrap();
    let Open { store, folder } = open;
    drop(store);
    assert!(path.with_file_name("kanz.db-wal").exists());
    assert_eq!(version(&in_backups(&path)[0]), 3);
    add(&mut other).unwrap();
    other.close().unwrap();
    assert_eq!(version(&path), 3);
    drop(folder);
}

/// A budget is brought with its log, as `cp` does it when both are there. The name of the log is then on
/// the same file as before, and what is in it is not.
#[test]
fn a_log_that_was_copied_over_its_own_is_not_taken_away() {
    let mut open = Open::new();
    let theirs = open.folder.path().join("theirs.db");
    let mut other = Store::open(&theirs).unwrap();
    for _ in 0..4 {
        add(&mut other).unwrap();
    }
    let log = open.path().with_file_name("kanz.db-wal");
    fs::copy(&theirs, open.other()).unwrap();
    fs::copy(theirs.with_file_name("theirs.db-wal"), &log).unwrap();
    moved(&open);
    let there = fs::read(&log).unwrap();
    assert!(add(&mut open.store).is_err());
    let path = open.path();
    let Open { store, folder } = open;
    drop(store);
    assert!(fs::read(&log).unwrap() == there);
    assert_eq!(Store::open(&path).unwrap().budget().version, 4);
    drop(folder);
}

/// It is asked again for as long as it is open.
#[test]
fn what_cannot_be_kept_stays_open() {
    let mut open = Open::new();
    let backups = open.path().with_file_name("backups");
    fs::write(&backups, "Something is in the way.").unwrap();
    moved(&open);
    assert!(open.store.leave("today").is_err());
    assert_eq!(open.store.place().look(), Found::Another);
    fs::remove_file(&backups).unwrap();
    let kept = open.store.leave("today").unwrap().unwrap();
    assert_eq!(version(&kept), 3);
    assert_eq!(open.in_backups(), [kept]);
}
