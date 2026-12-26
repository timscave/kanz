//! Somebody else puts something in the place of a budget that is open here (R4 in
//! `docs/architecture/sync.md`).

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use kanz_core::{Change, Group};
use kanz_store::{Act, Area, Entry, Found, How, Store, StoreError, open_reader, whole_after};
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
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("data")).unwrap();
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

/// SQLite may write the file in a commit. Once that is over, whoever writes there is somebody else.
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

/// However it ends, SQLite does not put its log into the file, and what was open is in `backups/`.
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
    for (put, found) in WAYS {
        for (at, end) in ends.into_iter().enumerate() {
            let open = Open::new();
            put(&open);
            let (path, there) = (open.path(), fs::read(open.path()).ok());
            let Open { store, folder } = open;
            end(store);
            assert_eq!(fs::read(&path).ok(), there, "{found:?}, {at}");
            for ending in ["kanz.db-wal", "kanz.db-shm"] {
                assert!(!path.with_file_name(ending).exists(), "{found:?}, {at}");
            }
            let kept = in_backups(&path);
            assert_eq!(kept.len(), 1, "{kept:?}");
            if found == Found::Written {
                assert!(kept[0].to_str().unwrap().ends_with(".db-wal"), "{kept:?}");
            } else {
                assert_eq!(version(&kept[0]), 3, "{found:?}, {at}");
            }
            drop(folder);
        }
    }
}

/// What Kanz writes there itself is no surprise: SQLite moves its log into the file now and then.
#[test]
fn a_file_that_only_this_program_writes_is_as_it_was_left() {
    let mut open = Open::new();
    let every_time = "PRAGMA wal_autocheckpoint = 1";
    (open.store.connection())
        .query_row(every_time, [], |_| Ok(()))
        .unwrap();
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
    let mut written = 0;
    for _ in 0..40 {
        let before = fs::metadata(open.path()).unwrap().modified().unwrap();
        add(&mut open.store).unwrap();
        assert_eq!(open.store.place().look(), Found::AsLeft);
        written += u32::from(before != fs::metadata(open.path()).unwrap().modified().unwrap());
    }
    is_over.store(true, Ordering::Relaxed);
    looks.join().unwrap();
    assert!(written > 20, "{written}");
    assert_eq!(open.store.leave("today").unwrap(), None);
    assert!(add(&mut open.store).is_ok(), "it goes on");
    assert_eq!(open.in_backups(), Vec::<PathBuf>::new());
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
