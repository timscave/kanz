//! Somebody else puts something in the place of a budget that is open here (R4 in
//! `docs/architecture/sync.md`).

use std::array;
use std::fs::{self, File, Permissions};
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use kanz_core::{Change, Group};
use kanz_store::{
    Act, Area, Entry, Found, How, KeptBudget, Store, StoreError, open_reader, whole_after,
};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};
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

/// The file beside it is a copy of the budget as it is now.
fn packed(open: &Open) {
    fs::remove_file(open.other()).unwrap();
    kanz_store::copy_file(&open.path(), &open.other()).unwrap();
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
/// What was done before.
type Did = fn(&mut Open);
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

fn touched(path: &Path) {
    let file = File::options().write(true).open(path).unwrap();
    let later = SystemTime::now() + Duration::from_secs(5);
    file.set_modified(later).unwrap();
}

/// The log of the budget that was open, which nobody may lose.
fn is_a_log(path: &Path) -> bool {
    path.to_str().unwrap().ends_with(".db-wal") && fs::metadata(path).unwrap().len() > 0
}

/// Whether it is the same budget cannot be known while a part of it cannot be read. So nothing is given up,
/// however often somebody asks, and also when Kanz stops.
#[test]
fn what_cannot_be_read_is_not_given_up() {
    for stops in [true, false] {
        let mut open = Open::new();
        let (path, log) = (open.path(), open.path().with_file_name("kanz.db-wal"));
        touched(&path);
        let before = fs::read(&log).unwrap();
        // SQLite may still have the file itself open from before, and takes that.
        let may_be_read = |mode| fs::set_permissions(&log, Permissions::from_mode(mode)).unwrap();
        may_be_read(0);
        if File::open(&log).is_ok() {
            eprintln!("This user reads everything, so nothing can be tried here.");
            return;
        }
        for _ in 0..2 {
            let why = open.store.leave("today").unwrap_err();
            assert!(!why.is_damage(), "{why}");
            assert!(add(&mut open.store).is_err());
            assert_eq!(open.store.place().look(), Found::Written);
        }
        let Open { mut store, folder } = open;
        if stops {
            assert!(store.close().is_err());
            may_be_read(0o600);
        } else {
            may_be_read(0o600);
            assert_eq!(store.leave("today").unwrap(), None);
            add(&mut store).unwrap();
            drop(store);
        }
        assert_eq!(fs::read(&log).ok(), stops.then_some(before));
        assert_eq!(in_backups(&path), Vec::<PathBuf>::new());
        let saved = if stops { 3 } else { 4 };
        assert_eq!(Store::open(&path).unwrap().budget().version, saved);
        drop(folder);
    }
}

/// An older file is known without its log, so it makes no difference that nobody can read that.
#[test]
fn an_older_file_is_known_when_the_log_cannot_be_read() {
    let mut open = Open::new();
    let (path, log) = (open.path(), open.path().with_file_name("kanz.db-wal"));
    open.store.puts_the_log_in();
    copied(&open);
    fs::set_permissions(&log, Permissions::from_mode(0o000)).unwrap();
    let kept = open.store.leave("today").unwrap().unwrap();
    assert!(!log.exists());
    assert_eq!(kept.whole, None);
    let kept = kept.log.unwrap();
    fs::set_permissions(&kept, Permissions::from_mode(0o600)).unwrap();
    assert!(is_a_log(&kept));
    drop(open.store);
    assert_eq!(version(&path), 1);
}

/// `cp` makes the file empty and then writes it piece by piece. What is there meanwhile is no budget, and
/// the one that is there in the end may be the same as before.
#[test]
fn a_file_is_not_judged_while_somebody_writes_to_it() {
    let mut open = Open::new();
    let path = open.path();
    let there = fs::read(&path).unwrap();
    let (begins, has_begun) = std::sync::mpsc::channel();
    let copies = thread::spawn({
        let path = path.clone();
        move || {
            let mut file = File::create(&path).unwrap();
            begins.send(()).unwrap();
            for part in there.chunks(there.len().div_ceil(8)) {
                thread::sleep(Duration::from_millis(100));
                file.write_all(part).unwrap();
            }
        }
    });
    has_begun.recv().unwrap();
    assert_eq!(open.store.place().look(), Found::Written);
    assert_eq!(open.store.leave("today").unwrap(), None);
    copies.join().unwrap();
    assert_eq!(open.in_backups(), Vec::<PathBuf>::new());
    let Open { store, folder } = open;
    drop(store);
    assert_eq!(Store::open(&path).unwrap().budget().version, 3);
    drop(folder);
}

/// Somebody who never stops is not waited for.
#[test]
fn nothing_is_given_up_while_somebody_goes_on_writing() {
    let mut open = Open::new();
    let (path, is_over) = (open.path(), Arc::<AtomicBool>::default());
    let writes = thread::spawn({
        let (path, is_over) = (path.clone(), Arc::clone(&is_over));
        move || {
            while !is_over.load(Ordering::Relaxed) {
                touched(&path);
                thread::sleep(Duration::from_millis(20));
            }
        }
    });
    while open.store.place().look() == Found::AsLeft {
        thread::yield_now();
    }
    let why = open.store.leave("today").unwrap_err().to_string();
    assert!(why.contains("something still uses it"), "{why}");
    is_over.store(true, Ordering::Relaxed);
    writes.join().unwrap();
    assert_eq!(open.store.leave("today").unwrap(), None);
    drop(open.store);
    assert_eq!(Store::open(&path).unwrap().budget().version, 3);
}

/// SQLite removes the log beside an empty file as soon as somebody reads that.
#[test]
fn the_log_beside_an_empty_file_is_kept() {
    let mut open = Open::new();
    let log = fs::read(open.path().with_file_name("kanz.db-wal")).unwrap();
    File::create(open.path()).unwrap();
    let kept = open.store.leave("today").unwrap().unwrap();
    assert!(fs::read(kept.log.unwrap()).unwrap() == log);
    drop(open.store);
    assert_eq!(
        fs::metadata(open.folder.path().join("data/kanz.db"))
            .unwrap()
            .len(),
        0
    );
}

/// Kanz is killed while it compares the file. When SQLite had just removed the log beside an empty one, the
/// second name is all that is left of it, and somebody goes on putting another file there.
#[test]
fn a_log_that_has_only_its_second_name_is_kept_by_the_next_start() {
    for is_gone in [true, false] {
        let open = Open::new();
        let killed = open.folder.path().join("killed/kanz.db");
        fs::create_dir(killed.parent().unwrap()).unwrap();
        let [from, log] = [&open.path(), &killed].map(|path| path.with_file_name("kanz.db-wal"));
        let second = killed.with_file_name("kanz.db-wal.held-1");
        fs::copy(open.path(), &killed).unwrap();
        fs::copy(&from, &log).unwrap();
        fs::hard_link(&log, &second).unwrap();
        if is_gone {
            fs::remove_file(&log).unwrap();
            fs::copy(open.other(), &killed).unwrap();
        }
        let after = Store::open(&killed).unwrap();
        assert_eq!(after.budget().version, if is_gone { 1 } else { 3 });
        let kept = after.place().keeps_a_log_from_before("today").unwrap();
        assert!(!second.exists());
        assert_eq!(kept.is_some(), is_gone, "{kept:?}");
        if let Some(kept) = kept {
            assert_eq!(kept.parent(), Some(&*killed.with_file_name("backups")));
            assert!(fs::read(kept).unwrap() == fs::read(from).unwrap());
        }
        assert_eq!(
            after.place().keeps_a_log_from_before("today").unwrap(),
            None
        );
    }
}

/// Somebody touched the file, or wrote the same budget into it, which may have other pages. A start would
/// open just that, and so it is opened again. Part of the budget may be in the log.
#[test]
fn a_file_that_was_only_touched_is_opened_again() {
    type Does = fn(&Open);
    let same = |open: &Open| {
        fs::write(open.path(), fs::read(open.path()).unwrap()).unwrap();
    };
    let of_another_computer = |open: &Open| {
        packed(open);
        let other = Store::open(&open.other()).unwrap();
        copied(open);
        drop(other);
    };
    let does: [(&str, Does); 3] = [
        ("touched", |open| touched(&open.path())),
        ("the same", same),
        ("of another computer", of_another_computer),
    ];
    // In the log alone, in both, and in the file alone.
    let logs: [(&str, Did); 3] = [
        ("saved", |_| ()),
        ("long", |open| fill(&open.store, 1000).unwrap()),
        ("opened", opened_again),
    ];
    for (does, put) in does {
        for (log, before) in logs {
            let what = format!("{does}, {log}");
            if (does, log) == ("of another computer", "saved") {
                // A log fits no other pages than those that it was written for.
                continue;
            }
            let mut open = Open::new();
            before(&mut open);
            put(&open);
            assert_eq!(open.store.place().look(), Found::Written, "{what}");
            assert_eq!(open.store.leave("today").unwrap(), None, "{what}");
            assert_eq!(open.store.place().look(), Found::AsLeft, "{what}");

            // Killed at once, or after more was saved.
            for saved in [3, 4, 5] {
                let killed = open.folder.path().join("killed.db");
                for end in ["", "-wal"] {
                    let from = PathBuf::from(format!("{}{end}", open.path().display()));
                    let to = PathBuf::from(format!("{}{end}", killed.display()));
                    fs::copy(from, to).unwrap();
                }
                let after = Store::open(&killed).unwrap_or_else(|why| panic!("{what}: {why}"));
                assert_eq!(after.check().unwrap().problems, Vec::<String>::new());
                assert_eq!(after.budget().version, saved, "{what}");
                add(&mut open.store).unwrap();
            }
            assert_eq!(open.store.check().unwrap().problems, Vec::<String>::new());
            assert_eq!(open.in_backups(), Vec::<PathBuf>::new(), "{what}");
            let path = open.path();
            let Open { store, folder } = open;
            store.close().unwrap();
            assert_eq!(version(&path), 6, "{what}");
            drop(folder);
        }
    }
}

/// What was opened again after a touch is watched like before.
#[test]
fn a_file_that_was_opened_again_is_watched() {
    let mut open = Open::new();
    opened_again(&mut open);
    moved(&open);
    assert!(add(&mut open.store).is_err());
    let kept = open.store.leave("today").unwrap().unwrap();
    assert_eq!(version(&kept.whole.unwrap()), 3);
}

/// The first commit after that goes into an empty log, which cannot be read just when it is noted. It is still
/// Kanz's own.
#[test]
fn a_log_that_could_not_be_read_for_a_moment_is_its_own() {
    let mut open = Open::new();
    opened_again(&mut open);
    let (path, log) = (open.path(), open.path().with_file_name("kanz.db-wal"));
    let may_be_read = |mode| fs::set_permissions(&log, Permissions::from_mode(mode)).unwrap();
    may_be_read(0o000);
    if File::open(&log).is_ok() {
        eprintln!("This user reads everything, so nothing can be tried here.");
        return;
    }
    add(&mut open.store).unwrap();
    may_be_read(0o600);
    touched(&path);
    assert_eq!(open.store.leave("today").unwrap(), None);
    add(&mut open.store).unwrap();
    drop(open.store);
    assert_eq!(version(&path), 5);
}

/// All of it is in the file by then.
#[test]
fn a_log_that_is_removed_while_it_is_empty_takes_nothing_with_it() {
    let mut open = Open::new();
    opened_again(&mut open);
    let path = open.path();
    fs::remove_file(path.with_file_name("kanz.db-wal")).unwrap();
    touched(&path);
    assert_eq!(open.store.leave("today").unwrap(), None);
    add(&mut open.store).unwrap();
    assert_eq!(open.store.place().look(), Found::AsLeft);
    assert!(open.store.place().has_what_was_saved());
    drop(open.store);
    assert_eq!(version(&path), 4);
}

/// The log cannot be put into the file while somebody reads what was there before. Until then the file is not
/// as it was left, whoever asks, and nothing is given up.
#[test]
fn a_touch_while_somebody_reads_is_settled_after_that() {
    let mut open = Open::new();
    let reads = reads(&open.path());
    touched(&open.path());
    for _ in 0..2 {
        assert!(!open.store.leave("today").unwrap_err().is_damage());
        assert_eq!(open.store.place().look(), Found::Written);
        assert!(add(&mut open.store).is_err());
    }
    drop(reads);
    assert_eq!(open.store.leave("today").unwrap(), None);
    add(&mut open.store).unwrap();
    let path = open.path();
    drop(open.store);
    assert_eq!(version(&path), 4);
}

/// A stop and a start, with what somebody does to the two files in between.
fn starts_again(open: &mut Open, between: fn(&Path, &Path)) {
    let (path, other) = (open.path(), open.other());
    open.store = Store::nowhere().unwrap();
    between(&path, &other);
    open.store = Store::open(&path).unwrap();
}

fn copies(from: &Path, to: &Path) {
    fs::copy(from, to).unwrap();
}

/// Somebody wants the budget as it was then. The log here has what an older file lacks, so the two together
/// can be the very budget that is open. The older one is known all the same once the last changes were put
/// into the file, which happens every 2 seconds. Before that nothing can tell it from the file when it has
/// the very same bytes, or from one that another program put a part of the log into.
#[test]
fn an_older_file_is_another_one() {
    let older: [(&str, Did, bool); 6] = [
        (
            "a copy while Kanz was stopped",
            |open| starts_again(open, copies),
            true,
        ),
        (
            "a copy while Kanz runs",
            |open| {
                open.store.puts_the_log_in();
                copies(&open.path(), &open.other());
            },
            true,
        ),
        (
            "the backup that the budget was restored from",
            |open| {
                packed(open);
                starts_again(open, |path, other| copies(other, path));
            },
            true,
        ),
        // Each of these has changes that are in the log here.
        (
            "the file and its log, opened elsewhere",
            |open| {
                let log = |path: &Path| path.with_extension("db-wal");
                copies(&open.path(), &open.other());
                copies(&log(&open.path()), &log(&open.other()));
                let there = Connection::open(open.other()).unwrap();
                let count = "SELECT count(*) FROM applications";
                let count: i64 = there.query_row(count, [], |row| row.get(0)).unwrap();
                assert_eq!(count, 3);
            },
            true,
        ),
        ("a backup of Kanz", |open| packed(open), false),
        (
            "a backup of Kanz that was opened",
            |open| {
                packed(open);
                drop(Store::open(&open.other()).unwrap());
            },
            false,
        ),
    ];
    for (what, makes, is_known_later) in older {
        for is_put_in in [true, false] {
            let what = format!("{what}, {is_put_in}");
            let mut open = Open::new();
            makes(&mut open);
            assert_eq!(version(&open.other()), 3, "{what}");
            add(&mut open.store).unwrap();
            if is_put_in {
                open.store.puts_the_log_in();
            }
            copied(&open);
            let (path, there) = (open.path(), fs::read(open.path()).unwrap());
            let left = open.store.leave("today").unwrap();
            if is_known_later && !is_put_in {
                assert_eq!(left, None, "{what}");
                add(&mut open.store).unwrap();
                drop(open.store);
                assert_eq!(version(&path), 5, "{what}");
                continue;
            }
            assert_eq!(left.unwrap().whole, None, "{what}");
            let log = path.with_file_name("kanz.db-wal");
            assert!(!log.exists() || fs::metadata(&log).unwrap().len() == 0);
            drop(open.store);
            assert!(fs::read(&path).unwrap() == there, "{what}");
            assert_eq!(version(&path), 3, "{what}");
        }
    }
}

/// While somebody reads, a part of the log stays there. It is not forgotten, also when the log was put in because
/// it was long.
#[test]
fn what_a_reader_keeps_in_the_log_is_put_in_later() {
    let alone = |path: &Path| {
        let own = tempfile::tempdir().unwrap();
        let own = own.path().join("own.db");
        fs::copy(path, &own).unwrap();
        Store::open(&own).map_or(0, |store| store.budget().version)
    };
    let puts_in: [(&str, Put); 2] = [
        ("short", |open| {
            open.store.puts_the_log_in();
        }),
        ("long", |open| fill(&open.store, 1000).unwrap()),
    ];
    for (what, puts_in) in puts_in {
        let mut open = Open::new();
        open.store.puts_the_log_in();
        assert_eq!(alone(&open.path()), 3, "{what}");
        let reads = reads(&open.path());
        add(&mut open.store).unwrap();
        puts_in(&open);
        assert_ne!(alone(&open.path()), 4, "{what}");
        drop(reads);
        open.store.puts_the_log_in();
        assert_eq!(alone(&open.path()), 4, "{what}");
        // There is nothing left to do.
        let before = fs::metadata(open.path()).unwrap().modified().unwrap();
        open.store.puts_the_log_in();
        let after = fs::metadata(open.path()).unwrap().modified().unwrap();
        assert_eq!(before, after, "{what}");
        assert_eq!(open.store.place().look(), Found::AsLeft, "{what}");
    }
}

/// The log is begun once after it was put in, and then there is nothing left to do. A change that was saved in
/// between still waits to be put in.
#[test]
fn a_log_that_was_begun_has_only_what_was_saved_since() {
    for is_saved_between in [false, true] {
        let mut open = Open::new();
        assert!(open.store.puts_the_log_in());
        if is_saved_between {
            add(&mut open.store).unwrap();
        }
        open.store.begins_the_log().unwrap();
        assert_eq!(open.store.place().look(), Found::AsLeft);
        assert_eq!(open.store.puts_the_log_in(), is_saved_between);
        assert!(!open.store.puts_the_log_in());
        add(&mut open.store).unwrap();
        assert!(open.store.puts_the_log_in());
    }
}

/// Somebody writes over the file, and then it loses its name or its log as well, before Kanz has looked. What is
/// still open is shorter than it was, and no budget of this machine.
#[test]
fn a_file_that_was_written_over_before_it_went_is_not_kept_as_the_budget() {
    let written: [(&str, Put); 3] = [
        ("the older one", copied),
        ("nothing", |open| {
            fs::write(open.path(), "").unwrap();
        }),
        ("one page of it", |open| {
            let page = fs::read(open.other()).unwrap()[..4096].to_vec();
            fs::write(open.path(), page).unwrap();
        }),
    ];
    let went: [(&str, Put); 3] = [
        ("removed", removed),
        ("another one there", |open| {
            let another = open.other().with_file_name("another.db");
            copies(&open.other(), &another);
            fs::rename(another, open.path()).unwrap();
        }),
        ("without its log", |open| {
            fs::remove_file(open.path().with_file_name("kanz.db-wal")).unwrap();
        }),
    ];
    for (what, writes) in written {
        for (how, goes) in went {
            for asks in [true, false] {
                let mut open = Open::new();
                fill(&open.store, 1000).unwrap();
                open.store.puts_the_log_in();
                // It has as many pages as the file, so what is read from it is a whole budget.
                copies(&open.path(), &open.other());
                add(&mut open.store).unwrap();
                open.store.puts_the_log_in();
                // SQLite remembers none of it, and reads it from the file.
                let forgets = "PRAGMA shrink_memory; SELECT sum(length(bytes)) FROM pages";
                open.store.connection().execute_batch(forgets).unwrap();
                writes(&open);
                goes(&open);
                let path = open.path();
                let there = fs::read(&path).ok();
                if asks {
                    let kept = open.store.leave("today").unwrap().unwrap();
                    // Or all of it, from what SQLite remembers.
                    let is_right = kept.whole.as_ref().is_none_or(|whole| version(whole) == 4);
                    assert!(is_right, "{what}, {how}");
                    // The file is still there, so nobody needs a copy of it.
                    let is_there = how == "without its log" && kept.whole.is_none();
                    assert!(!is_there || in_backups(&path).is_empty(), "{what}, {how}");
                }
                drop(open.store);
                assert!(fs::read(&path).ok() == there, "{what}, {how}");
            }
        }
    }
}

/// Another program puts a part of the log into the file while a third one reads what was there before. The file is
/// between the two versions then, and it is no older one. What was saved stays, now and at the next start.
#[test]
fn a_part_of_the_log_that_another_program_put_in_is_no_older_file() {
    for from_the_end in [0, 1, 3] {
        let mut open = Open::new();
        open.store.puts_the_log_in();
        let path = open.path();
        // Each on a page of its own, so that the version is on one that is not changed again.
        for _ in 0..40 {
            add(&mut open.store).unwrap();
        }
        let reads = reads(&path);
        for _ in 0..from_the_end {
            open.store.set_replaced(0).unwrap();
        }
        let other = Connection::open(&path).unwrap();
        let puts_in = "PRAGMA wal_checkpoint(PASSIVE)";
        other.query_row(puts_in, [], |_| Ok(())).unwrap();
        assert_eq!(open.store.place().look(), Found::Written);
        // It cannot be opened again while somebody reads. Nothing is taken away for that.
        let _ = open.store.leave("today");
        assert_eq!(open.in_backups(), Vec::<PathBuf>::new(), "{from_the_end}");
        drop((reads, other));
        assert_eq!(open.store.leave("today").unwrap(), None, "{from_the_end}");
        assert_eq!(add(&mut open.store).unwrap(), 44);
        drop(open.store);
        assert_eq!(version(&path), 44, "{from_the_end}");
    }
}

/// The last version in the file when it is read without its log. Nothing when it cannot be read so.
fn alone(path: &Path) -> Option<u64> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
    let file = Connection::open_with_flags(format!("file:{}?immutable=1", path.display()), flags);
    let last = "SELECT max(version) FROM applications";
    let last = file.and_then(|file| file.query_row(last, [], |row| row.get::<_, i64>(0)));
    last.ok().map(i64::unsigned_abs)
}

/// The same, and Kanz stops while the third one still reads. The file alone says a version in between, and the next
/// start has all that was saved.
///
/// SQLite leaves out each page that was changed again after what the reader sees. So the change after that has to
/// begin a new page of the table, and the last version that the reader saw is on the one before.
#[test]
fn nothing_is_missing_when_it_stops_with_a_part_of_the_log_in_the_file() {
    let pages = |store: &Store| -> i64 {
        let count = "SELECT count(*) FROM dbstat WHERE name = 'applications' AND pagetype = 'leaf'";
        (store.connection().query_row(count, [], |row| row.get(0))).unwrap()
    };
    for asks in [true, false] {
        let mut open = Open::new();
        let path = open.path();
        let mut tries = 0..300;
        let (reads, saved) = loop {
            tries.next().expect("no change ever began a page");
            open.store.puts_the_log_in();
            let seen = add(&mut open.store).unwrap();
            let (reads, before) = (reads(&path), pages(&open.store));
            let saved = add(&mut open.store).unwrap();
            assert_eq!(alone(&path), Some(seen - 1));
            if before > 1 && pages(&open.store) > before {
                break (reads, saved);
            }
        };
        let other = Connection::open(&path).unwrap();
        let puts_in = "PRAGMA wal_checkpoint(PASSIVE)";
        other.query_row(puts_in, [], |_| Ok(())).unwrap();
        drop(other);
        assert_eq!(alone(&path), Some(saved - 1));
        if asks {
            let _ = open.store.leave("today");
        }
        drop(open.store);
        assert_eq!(in_backups(&path), Vec::<PathBuf>::new(), "{asks}");
        let after = Store::open(&path).unwrap();
        assert_eq!(after.budget().version, saved, "{asks}");
        assert_eq!(after.check().unwrap().problems, Vec::<String>::new());
        drop((after, reads));
    }
}

/// Another program packs the budget, which gives it other pages and another number for its schema. It is still the
/// own file, with all of that in it or with a part.
#[test]
fn a_budget_that_another_program_packed_is_no_other_file() {
    for reads_meanwhile in [false, true] {
        let mut open = Open::new();
        open.store.puts_the_log_in();
        let path = open.path();
        let other = Connection::open(&path).unwrap();
        other.execute_batch("VACUUM").unwrap();
        add(&mut open.store).unwrap();
        let reads = reads_meanwhile.then(|| reads(&path));
        let puts_in = "PRAGMA wal_checkpoint(PASSIVE)";
        if reads_meanwhile {
            add(&mut open.store).unwrap();
        }
        other.query_row(puts_in, [], |_| Ok(())).unwrap();
        drop((other, reads));
        let saved = open.store.budget().version;
        assert_eq!(
            open.store.leave("today").unwrap(),
            None,
            "{reads_meanwhile}"
        );
        assert_eq!(open.in_backups(), Vec::<PathBuf>::new());
        add(&mut open.store).unwrap();
        drop(open.store);
        assert_eq!(version(&path), saved + 1, "{reads_meanwhile}");
    }
}

/// A backup of Kanz is put back right after it was made, when nothing of it is in the file yet. Its pages lie in
/// another order, so the log does not fit them. It has all of the budget, and nothing is lost.
#[test]
fn a_backup_that_is_put_back_at_once_loses_nothing() {
    for later in [0, 1] {
        let mut open = Open::new();
        open.store.puts_the_log_in();
        add(&mut open.store).unwrap();
        packed(&open);
        drop(Store::open(&open.other()).unwrap());
        for _ in 0..later {
            add(&mut open.store).unwrap();
        }
        copied(&open);
        let path = open.path();
        let left = open.store.leave("today").unwrap();
        drop(open.store);
        let there = version(&path);
        assert_eq!(there, if left.is_none() { 4 + later } else { 4 });
        // What the backup lacks is in the log, and that is kept.
        assert!(left.is_none_or(|left| later == 0 || left.log.is_some()));
    }
}

/// A file that has more than what Kanz put into it, and less than all of the budget. Only the comparison can tell what
/// that is.
#[test]
fn a_file_between_the_two_versions_is_no_older_one() {
    let mut open = Open::new();
    open.store.puts_the_log_in();
    let path = open.path();
    add(&mut open.store).unwrap();
    // As it is after a part of the log: with the pages of the fourth change, and the log has the fifth.
    let own = open.folder.path().join("own.db");
    for end in ["", "-wal"] {
        copies(
            &PathBuf::from(format!("{}{end}", path.display())),
            &PathBuf::from(format!("{}{end}", own.display())),
        );
    }
    Connection::open(&own)
        .unwrap()
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    add(&mut open.store).unwrap();
    copies(&own, &path);
    assert_eq!(open.store.leave("today").unwrap(), None);
    assert_eq!(open.in_backups(), Vec::<PathBuf>::new());
    drop(open.store);
    assert_eq!(version(&path), 5);
}

/// A program puts the log in three times a second and writes nothing of its own. Kanz waits for a moment each time and
/// saves nothing meanwhile. So there is nothing to put in, and it goes on.
#[test]
fn a_program_that_puts_the_log_in_again_and_again_stops_nobody() {
    let mut open = Open::new();
    let path = open.path();
    let is_over = Arc::new(AtomicBool::new(false));
    let puts_in = thread::spawn({
        let (path, is_over) = (path.clone(), Arc::clone(&is_over));
        move || {
            let other = Connection::open(path).unwrap();
            while !is_over.load(Ordering::Relaxed) {
                let _ = other.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
                thread::sleep(Duration::from_millis(330));
            }
        }
    });
    let mut saved = 3;
    for _ in 0..25 {
        // It may be met in the very middle, and is asked again.
        if open.store.leave("today").is_ok_and(|left| left.is_none())
            && add(&mut open.store).is_ok()
        {
            saved += 1;
        }
        thread::sleep(Duration::from_millis(100));
    }
    is_over.store(true, Ordering::Relaxed);
    puts_in.join().unwrap();
    assert!(saved > 8, "{saved}");
    assert_eq!(open.store.leave("today").unwrap(), None);
    assert_eq!(open.in_backups(), Vec::<PathBuf>::new());
    drop(open.store);
    assert_eq!(version(&path), saved);
}

/// Nothing was saved since it was made, so it has all of the budget. Kanz cannot go on with a file that says
/// that it has no log, and the next start can.
#[test]
fn a_backup_that_was_never_opened_is_another_file() {
    let mut open = Open::new();
    opened_again(&mut open);
    packed(&open);
    copied(&open);
    let (path, there) = (open.path(), fs::read(open.path()).unwrap());
    let kept = open.store.leave("today").unwrap();
    assert_eq!(kept, Some(KeptBudget::default()));
    drop(open.store);
    assert!(fs::read(&path).unwrap() == there);
    assert_eq!(version(&path), 3);
}

/// Whoever puts a backup there has the budget that they want when nothing was saved since. And another program
/// that puts the log into the file changes nothing of the budget, also when it can only do so with a part of
/// it, since somebody reads.
#[test]
fn a_file_with_all_changes_is_the_same_budget() {
    let ways: [(&str, Did); 3] = [
        ("a backup", |open| {
            open.store.puts_the_log_in();
            packed(open);
            copied(open);
        }),
        ("the log is put in", |open| {
            let other = Connection::open(open.path()).unwrap();
            let puts_in = "PRAGMA wal_checkpoint(TRUNCATE)";
            other.query_row(puts_in, [], |_| Ok(())).unwrap();
        }),
        ("a part of it", |open| {
            fill(&open.store, 10).unwrap();
            open.store.puts_the_log_in();
            fill(&open.store, 10).unwrap();
            let reads = reads(&open.path());
            add(&mut open.store).unwrap();
            let before = fs::read(open.path()).unwrap();
            let other = Connection::open(open.path()).unwrap();
            let puts_in = "PRAGMA wal_checkpoint(PASSIVE)";
            other.query_row(puts_in, [], |_| Ok(())).unwrap();
            assert!(fs::read(open.path()).unwrap() != before);
            drop(reads);
        }),
    ];
    for (what, does) in ways {
        let mut open = Open::new();
        does(&mut open);
        let version_before = open.store.budget().version;
        assert_eq!(open.store.place().look(), Found::Written, "{what}");
        assert_eq!(open.store.leave("today").unwrap(), None, "{what}");
        assert_eq!(open.in_backups(), Vec::<PathBuf>::new(), "{what}");
        add(&mut open.store).unwrap();
        let path = open.path();
        drop(open.store);
        assert_eq!(version(&path), version_before + 1, "{what}");
    }
}

/// Also when nobody looks before the end.
#[test]
fn a_file_that_was_only_touched_is_closed_like_any_other() {
    let ends: [fn(Store); 2] = [drop, |store| store.close().unwrap()];
    for end in ends {
        let open = Open::new();
        let path = open.path();
        touched(&path);
        let Open { store, folder } = open;
        end(store);
        assert!(!path.with_file_name("kanz.db-wal").exists());
        assert_eq!(in_backups(&path), Vec::<PathBuf>::new());
        assert_eq!(version(&path), 3);
        drop(folder);
    }
}

/// It has the same accounts and amounts, and is another budget all the same: one that was restored, or of
/// somebody else.
#[test]
fn a_file_with_another_name_or_count_is_another_budget() {
    for change in ["replaced = replaced + 1", "identity = 'another'"] {
        let mut open = Open::new();
        opened_again(&mut open);
        packed(&open);
        let other = Store::open(&open.other()).unwrap();
        let sql = format!("UPDATE budget SET {change}; PRAGMA wal_checkpoint(TRUNCATE)");
        other.connection().execute_batch(&sql).unwrap();
        copied(&open);
        let there = fs::read(open.path()).unwrap();
        assert_eq!(
            open.store.leave("today").unwrap(),
            Some(KeptBudget::default())
        );
        assert!(fs::read(open.path()).unwrap() == there, "{change}");
    }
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
    assert_eq!(kept.log, None);
    let kept = kept.whole.unwrap();
    assert_eq!(version(&kept), 3);
    assert_eq!(open.in_backups(), [kept]);
}

/// The budget was moved away, there is no place to keep what was open, and the program ends before anybody can
/// try again. What was moved away and the log that is kept have all of it together.
#[test]
fn the_log_of_a_budget_that_was_moved_away_is_kept() {
    let mut open = Open::new();
    let (path, away) = (open.path(), open.folder.path().join("away.db"));
    let reader = reads(&path);
    for _ in 0..5 {
        add(&mut open.store).unwrap();
    }
    fs::write(path.with_file_name("backups"), "Something is in the way.").unwrap();
    fs::rename(&path, &away).unwrap();
    let why = open.store.leave("today").unwrap_err();
    assert!(why.to_string().contains("replaced-today.db-wal"), "{why}");
    let StoreError::NotKept(_, log) = why else {
        panic!("{why}");
    };
    let both = [away, log].map(|file| fs::read(file).unwrap());
    let own = open.folder.path().join("own.db");
    fs::write(&own, &both[0]).unwrap();
    fs::write(own.with_file_name("own.db-wal"), &both[1]).unwrap();
    let store = Store::open(&own).unwrap();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    assert_eq!(store.budget().version, 8);
    drop(reader);
}

/// Somebody removed the log, and SQLite goes on with it until the end. The next start would not find what is in
/// it, so all of the budget is kept. It cannot be when the file has other pages by now, and SQLite does not
/// remember those from before.
#[test]
fn a_budget_whose_log_was_removed_is_kept() {
    for is_touched in [true, false] {
        let mut open = Open::new();
        opened_again(&mut open);
        add(&mut open.store).unwrap();
        fs::remove_file(open.path().with_file_name("kanz.db-wal")).unwrap();
        add(&mut open.store).unwrap();
        if is_touched {
            touched(&open.path());
        } else {
            let forgets = "PRAGMA shrink_memory";
            open.store.connection().execute_batch(forgets).unwrap();
            copied(&open);
        }
        let there = fs::read(open.path()).unwrap();
        let kept = open.store.leave("today").unwrap().unwrap();
        assert_eq!(kept.log, None);
        assert_eq!(kept.whole.is_some(), is_touched);
        assert_eq!(open.in_backups(), Vec::from_iter(kept.whole));
        for kept in open.in_backups() {
            assert_eq!(version(&kept), 5);
        }
        assert!(fs::read(open.path()).unwrap() == there);
    }
}

/// Nothing can be moved out of the folder. The log stays where it is and whoever asks is told.
#[test]
fn a_log_that_cannot_be_moved_stays() {
    for (put, found) in WAYS {
        let mut open = Open::new();
        let (path, log) = (open.path(), open.path().with_file_name("kanz.db-wal"));
        put(&open);
        let before = fs::read(&log).unwrap();
        let data = path.parent().unwrap();
        fs::set_permissions(data, Permissions::from_mode(0o500)).unwrap();
        if File::create(data.join("one")).is_ok() {
            eprintln!("This user writes everywhere, so nothing can be tried here.");
            return;
        }
        let why = open.store.leave("today").unwrap_err();
        if found != Found::Written {
            assert!(why.to_string().contains("kanz.db-wal"), "{why}");
        }
        drop(open.store);
        fs::set_permissions(data, Permissions::from_mode(0o700)).unwrap();
        assert!(fs::read(&log).unwrap() == before, "{found:?}");
    }
}

/// What somebody does to the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Happens {
    /// Another one gets its name, or it is removed. `is_kept` is whether there is a place for the budget.
    Moved {
        is_kept: bool,
    },
    Removed {
        is_kept: bool,
    },
    LinkMoved,
    LinkRemoved,
    Touched,
    Copied,
    /// Somebody goes on writing to it.
    GoesOn,
}

/// What is beside the file then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    /// Nothing was saved since the budget was opened.
    Nothing,
    Saved,
    /// And a change that failed got into the log in part.
    SavedAndMore,
    /// The log was put into the file, and then a change that failed began it again.
    BegunAgain,
    /// It was killed, and nothing was saved since it was opened again. Somebody reads, so the log is there.
    FromBefore,
    /// Somebody brought it with their file.
    Theirs,
    TheirsAndNothingSaved,
    /// An earlier state of both, as `cp -r` of the folder has it.
    Earlier,
    Unreadable,
    NoLog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Becomes {
    Stays,
    /// It is put into its file, which is opened again.
    PutIn,
    /// All of it is kept elsewhere.
    Removed,
    Moved,
}

/// The table in `docs/architecture/store.md`.
fn becomes(happens: Happens, beside: Beside) -> Becomes {
    use Becomes::{Moved, PutIn, Removed, Stays};
    use Beside::{BegunAgain, FromBefore, NoLog, Saved, SavedAndMore, Unreadable};
    match (happens, beside) {
        (Happens::LinkMoved | Happens::LinkRemoved | Happens::GoesOn, _) => Stays,
        (Happens::Touched, Beside::Nothing) => PutIn,
        (_, Beside::Nothing | Beside::Theirs | Beside::TheirsAndNothingSaved | Beside::Earlier) => {
            Stays
        }
        // It cannot be compared either. A file that was not open says by itself that it is another one.
        (Happens::Touched, Unreadable) => Stays,
        (Happens::Touched, Saved | SavedAndMore | BegunAgain | FromBefore) => PutIn,
        // Without the log it is not the same budget.
        (Happens::Touched | Happens::Copied, _) | (_, Unreadable | NoLog) => Moved,
        (Happens::Moved { is_kept } | Happens::Removed { is_kept }, _) => match is_kept {
            true => Removed,
            false => Moved,
        },
    }
}

/// Has a change fail after a part of it is in the log.
fn fails_half_way(store: &mut Store) {
    let sql = store.connection();
    sql.execute_batch("PRAGMA cache_size = 1; PRAGMA cache_spill = 1")
        .unwrap();
    let failed = store.attempt(true, |store| {
        fill(store, 250)?;
        Err::<(), _>(StoreError::Unreadable("something".into()))
    });
    assert!(failed.unwrap().is_err());
}

fn opened_again(open: &mut Open) {
    let path = open.path();
    let store = std::mem::replace(&mut open.store, Store::nowhere().unwrap());
    store.close().unwrap();
    open.store = Store::open(&path).unwrap();
}

/// Goes through one pair of the table.
fn a_pair(happens: Happens, beside: Beside) {
    let what = format!("{happens:?}, {beside:?}");
    let mut open = match happens {
        Happens::LinkMoved | Happens::LinkRemoved => Open::through_a_link(),
        _ => Open::new(),
    };
    let path = open.path();
    let real = fs::canonicalize(&path).unwrap();
    let log = PathBuf::from(format!("{}-wal", real.display()));
    let mut brings = None;
    let mut reader = None;
    match beside {
        Beside::Nothing => opened_again(&mut open),
        Beside::Saved | Beside::NoLog => {}
        Beside::Unreadable => {
            // Then an older file is known without the log. Otherwise it stays, since nobody can tell.
            open.store.puts_the_log_in();
            add(&mut open.store).unwrap();
        }
        Beside::SavedAndMore => {
            let before = fs::metadata(&log).unwrap().len();
            fails_half_way(&mut open.store);
            assert!(fs::metadata(&log).unwrap().len() > before, "{what}");
        }
        Beside::BegunAgain => {
            fill(&open.store, 1000).unwrap();
            let salt = || fs::read(&log).unwrap()[16..24].to_vec();
            let before = salt();
            fails_half_way(&mut open.store);
            assert_ne!(salt(), before, "{what}");
        }
        Beside::FromBefore => {
            let both = [&real, &log].map(|file| (file, fs::read(file).unwrap()));
            opened_again(&mut open);
            open.store = Store::nowhere().unwrap();
            for (file, was) in both {
                fs::write(file, was).unwrap();
            }
            reader = Some(reads(&path));
            open.store = Store::open(&path).unwrap();
            assert!(fs::metadata(&log).unwrap().len() > 0, "{what}");
        }
        Beside::Theirs | Beside::TheirsAndNothingSaved => {
            if beside == Beside::TheirsAndNothingSaved {
                opened_again(&mut open);
            }
            let theirs = open.folder.path().join("theirs.db");
            let mut other = Store::open(&theirs).unwrap();
            for _ in 0..5 {
                add(&mut other).unwrap();
            }
            fs::copy(&theirs, open.other()).unwrap();
            brings = Some((fs::read(theirs.with_file_name("theirs.db-wal")).unwrap(), 5));
        }
        Beside::Earlier => {
            fs::copy(&path, open.other()).unwrap();
            brings = Some((fs::read(&log).unwrap(), 3));
            add(&mut open.store).unwrap();
        }
    }
    drop(reader);
    let saved = open.store.budget().version;

    if let Happens::Moved { is_kept: false } | Happens::Removed { is_kept: false } = happens {
        fs::write(path.with_file_name("backups"), "Something is in the way.").unwrap();
    }
    let is_over = Arc::<AtomicBool>::default();
    let mut goes_on = None;
    match happens {
        Happens::Moved { .. } | Happens::LinkMoved => moved(&open),
        Happens::Removed { .. } | Happens::LinkRemoved => removed(&open),
        Happens::Touched => touched(&path),
        Happens::Copied => copied(&open),
        Happens::GoesOn => {
            let (path, is_over) = (path.clone(), Arc::clone(&is_over));
            touched(&path);
            goes_on = Some(thread::spawn(move || {
                while !is_over.load(Ordering::Relaxed) {
                    touched(&path);
                    thread::sleep(Duration::from_millis(20));
                }
            }));
        }
    }
    if let Some((theirs, _)) = &brings {
        fs::write(&log, theirs).unwrap();
    }
    if beside == Beside::NoLog {
        fs::write(&log, "This is no log. ".repeat(100)).unwrap();
    }
    let (there, was) = (fs::read(&path).ok(), fs::read(&log).unwrap_or_default());
    if beside == Beside::Unreadable {
        fs::set_permissions(&log, Permissions::from_mode(0o000)).unwrap();
        if File::open(&log).is_ok() {
            eprintln!("This user reads everything, so this cannot be tried here.");
            return;
        }
    }

    let left = open.store.leave("today");
    let becomes = becomes(happens, beside);
    let goes_on_here = matches!(left, Ok(None));
    assert_eq!(goes_on_here, becomes == Becomes::PutIn, "{what}: {left:?}");
    let saved = match goes_on_here {
        true => add(&mut open.store).unwrap(),
        false => saved,
    };
    let Open { store, folder } = open;
    drop(store);
    is_over.store(true, Ordering::Relaxed);
    if let Some(goes_on) = goes_on {
        goes_on.join().unwrap();
    }

    assert!(fs::read(&path).ok() == there || goes_on_here, "{what}");
    let is_not_known = match happens {
        Happens::GoesOn => true,
        Happens::Touched => beside == Beside::Unreadable,
        Happens::Moved { is_kept } | Happens::Removed { is_kept } => !is_kept,
        _ => false,
    };
    assert_eq!(left.is_err(), is_not_known, "{what}: {left:?}");
    let (whole, moved_to) = match left {
        Ok(None) => (None, None),
        Ok(Some(KeptBudget { whole, log })) => (whole, log),
        Err(StoreError::NotKept(_, log)) => (None, Some(log)),
        Err(_) => (None, None),
    };
    let is_whole = match happens {
        Happens::Moved { is_kept } | Happens::Removed { is_kept } => is_kept,
        Happens::LinkMoved | Happens::LinkRemoved => true,
        _ => false,
    };
    assert_eq!(
        whole.map(|whole| version(&whole)),
        is_whole.then_some(saved),
        "{what}"
    );
    assert_eq!(moved_to.is_some(), becomes == Becomes::Moved, "{what}");
    for log in moved_to.iter().chain([&log]).filter(|log| log.exists()) {
        fs::set_permissions(log, Permissions::from_mode(0o600)).unwrap();
    }
    if let Some(moved_to) = moved_to {
        assert!(fs::read(moved_to).unwrap() == was, "{what}");
    }
    let is_link = matches!(happens, Happens::LinkMoved | Happens::LinkRemoved);
    match becomes {
        Becomes::Removed | Becomes::Moved | Becomes::PutIn => assert!(!log.exists(), "{what}"),
        // It may have been put into the file that it belongs to.
        Becomes::Stays if is_link => {}
        Becomes::Stays => {
            assert!(fs::read(&log).unwrap_or_default() == was, "{what}");
        }
    }

    // What the next start finds, and each time it adds up.
    let expected = match (happens, beside) {
        // A log of another budget beside this one is of use to nobody. The rest is what `Touched` and
        // `Copied` are for.
        (Happens::Touched, Beside::Theirs | Beside::TheirsAndNothingSaved) => None,
        (Happens::GoesOn, _) | (Happens::Copied, Beside::Unreadable) => None,
        (Happens::Removed { .. } | Happens::LinkRemoved, _) => None,
        (Happens::LinkMoved, Beside::Earlier) => None,
        // The log is not beside the file that a link leads to now.
        (Happens::LinkMoved, Beside::Theirs | Beside::TheirsAndNothingSaved) => None,
        (Happens::LinkMoved, _) => Some(1),
        (Happens::Touched, Beside::NoLog) => None,
        (Happens::Touched, Beside::Earlier) => Some(3),
        (Happens::Touched, _) => Some(saved),
        (_, Beside::Theirs | Beside::TheirsAndNothingSaved | Beside::Earlier) => {
            brings.map(|(_, version)| version)
        }
        _ => Some(1),
    };
    if let Some(expected) = expected {
        let store = Store::open(&path).unwrap_or_else(|why| panic!("{what}: {why}"));
        assert_eq!(
            store.check().unwrap().problems,
            Vec::<String>::new(),
            "{what}"
        );
        assert_eq!(store.budget().version, expected, "{what}");
    }
    drop(folder);
}

const ALL_THAT_IS_BESIDE: [Beside; 10] = [
    Beside::Nothing,
    Beside::Saved,
    Beside::SavedAndMore,
    Beside::BegunAgain,
    Beside::FromBefore,
    Beside::Theirs,
    Beside::TheirsAndNothingSaved,
    Beside::Earlier,
    Beside::Unreadable,
    Beside::NoLog,
];

/// SQLite puts a log into whatever file it is beside, and it may have changes that are nowhere else. So it
/// never is beside a file that it does not belong to, and it is never gone.
#[test]
fn what_becomes_of_the_log_of_a_file_that_lost_its_name() {
    for is_kept in [true, false] {
        for beside in ALL_THAT_IS_BESIDE {
            a_pair(Happens::Moved { is_kept }, beside);
            a_pair(Happens::Removed { is_kept }, beside);
        }
    }
}

#[test]
fn what_becomes_of_the_log_when_only_a_link_changed() {
    for beside in ALL_THAT_IS_BESIDE {
        a_pair(Happens::LinkMoved, beside);
        a_pair(Happens::LinkRemoved, beside);
    }
}

#[test]
fn what_becomes_of_the_log_of_a_file_that_was_written_over() {
    for beside in ALL_THAT_IS_BESIDE {
        a_pair(Happens::Copied, beside);
    }
}

#[test]
fn what_becomes_of_the_log_of_a_file_that_was_touched() {
    for beside in ALL_THAT_IS_BESIDE {
        a_pair(Happens::Touched, beside);
    }
}

/// One of each kind: this waits for as long as the store does.
#[test]
fn what_becomes_of_the_log_while_nobody_knows_what_the_file_is() {
    use Beside::{NoLog, Nothing, Saved, Theirs};
    let all = [Nothing, Saved, Theirs, NoLog]
        .map(|beside| thread::spawn(move || a_pair(Happens::GoesOn, beside)));
    for one in all {
        one.join().unwrap();
    }
}

/// It never could be kept. The log goes away from the file that is of somebody else, and is not lost.
#[test]
fn the_log_is_kept_when_there_is_no_room_for_the_budget() {
    for (put, found) in WAYS {
        let mut open = Open::new();
        let path = open.path();
        fs::write(path.with_file_name("backups"), "Something is in the way.").unwrap();
        let log = fs::read(path.with_file_name("kanz.db-wal")).unwrap();
        put(&open);
        let there = fs::read(&path).ok();
        let kept = match open.store.leave("today") {
            Ok(Some(KeptBudget {
                log: Some(kept), ..
            })) if found == Found::Written => kept,
            Err(StoreError::NotKept(_, kept)) if found != Found::Written => kept,
            other => panic!("{found:?}: {other:?}"),
        };
        let Open { store, folder } = open;
        drop(store);
        assert!(fs::read(&kept).unwrap() == log, "{found:?}");
        assert!(fs::read(&path).ok() == there, "{found:?}");
        assert!(!path.with_file_name("kanz.db-wal").exists(), "{found:?}");
        drop(folder);
    }
}
