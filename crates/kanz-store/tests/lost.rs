//! A copy whose `kanz.db` is lost while it works on an `offline.db`: that one is the last whole budget on the
//! computer, and nothing removes it (R2 and R4 in `docs/architecture/sync.md`).

#[path = "common/inputs.rs"]
mod inputs;

use std::cell::RefCell;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use kanz_core::{Assignment, Change, Money};
use kanz_store::{
    Act, Area, Entry, Follows, Last, Machine, MainServer, Numbers, OFFLINE_FILE, Replacement,
    Store, can_be_read, copy_file, last_whole, leave_offline, new_file, open_here, open_reader,
    open_to_replace,
};
use rusqlite::Connection;

use inputs::Plain;

const OF_0_2_0: &str = include_str!("files/budget-0.2.0.sql");
const WHEN: &str = "2026-12-15-1";
const KEPT: &str = "offline-2026-12-15-1.db";
const SPOILT: u8 = 0x55;

/// A copy that has an `offline.db`, with a change made on it that is only in the log beside it.
struct Copy(tempfile::TempDir);

impl Copy {
    fn new() -> Self {
        let copy = Self(tempfile::tempdir().unwrap());
        let old = Connection::open(copy.path()).unwrap();
        old.execute_batch(OF_0_2_0).unwrap();
        drop(old);
        let (machine, store) = open_here(&copy.path(), WHEN).unwrap();
        let store = store.unwrap();
        let follows = Follows {
            main: MainServer {
                address: "http://127.0.0.1:1".into(),
                token: "the token of this device".into(),
            },
            last: store.last().unwrap(),
        };
        machine.follow(&follows, 0, 1, "Connected").unwrap();
        let mut away = store.go_offline(Numbers::TEMPORARY).unwrap();
        assigns(&mut away);
        away.close_offline();
        assert_eq!(
            copy.names(),
            ["offline.db", "offline.db-shm", "offline.db-wal"]
        );
        copy
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn path(&self) -> PathBuf {
        self.file("kanz.db")
    }

    /// Whether the next start has a budget.
    fn starts(&self) -> bool {
        open_here(&self.path(), WHEN).unwrap().1.is_some()
    }

    /// What there is of an `offline.db`, and of those that were kept.
    fn names(&self) -> Vec<String> {
        names(self.0.path())
    }

    fn budget(&self) -> String {
        let machine = open_reader(&self.file("queue.db")).unwrap();
        let budget = "SELECT budget FROM machine";
        machine.query_row(budget, [], |row| row.get(0)).unwrap()
    }

    fn last_whole(&self) -> Option<PathBuf> {
        last_whole(&self.path(), &self.budget())
    }
}

fn names(folder: &Path) -> Vec<String> {
    let all = std::fs::read_dir(folder).unwrap();
    let names = all.map(|one| one.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.filter(|name| name.starts_with("offline")).collect();
    names.sort();
    names
}

fn assigns(store: &mut Store) {
    let entry = Entry {
        operation: "assign".into(),
        area: Area::Budget,
        did: "Assigned 5.00 to Groceries".into(),
        reason: None,
        automatic: false,
        door: "app".into(),
    };
    let category = store.budget().categories()[0].id;
    let assigned = Change::new(Assignment {
        category,
        // Nothing is assigned there yet.
        month: "2031-01".parse().unwrap(),
        amount: Money::units(5),
    });
    let act = Act::default();
    store.commit(&entry, &act, vec![assigned], None).unwrap();
}

/// How many versions a budget has: those of the main server, and those that only an `offline.db` has.
fn versions(path: &Path) -> (i64, i64) {
    let first = i64::try_from(Numbers::TEMPORARY.version).unwrap();
    let says = "SELECT count(*) FILTER (WHERE version < ?1), count(*) FILTER (WHERE version >= ?1)
         FROM applications";
    let sql = open_reader(path).unwrap();
    sql.query_row(says, [first], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
}

fn spoil(path: &Path, from: u64, bytes: usize) {
    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(from)).unwrap();
    file.write_all(&vec![SPOILT; bytes]).unwrap();
}

/// Spoils one page that nobody reads at a start, so that the file seems to be fine.
fn spoil_where_nobody_looks(path: &Path) {
    let bytes = std::fs::read(path).unwrap();
    let page = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
    let folder = tempfile::tempdir().unwrap();
    let is_it = |at: &usize| {
        let copy = folder.path().join(format!("{at}.db"));
        std::fs::write(&copy, &bytes).unwrap();
        spoil(&copy, (at * page) as u64, page);
        let opens = Store::open(&copy).is_ok_and(|store| store.last().is_ok());
        opens && !can_be_read(&copy).unwrap()
    };
    let at = (1..bytes.len() / page).find(is_it).unwrap();
    spoil(path, (at * page) as u64, page);
}

type Loses = fn(&Path);

/// The ways to lose a budget.
const WAYS: [(&str, Loses); 5] = [
    ("damaged", |path| {
        let length = std::fs::metadata(path).unwrap().len();
        spoil(path, 0, usize::try_from(length).unwrap());
    }),
    ("damaged where nobody looks", spoil_where_nobody_looks),
    ("gone", |path| std::fs::remove_file(path).unwrap()),
    ("another budget", |path| {
        std::fs::remove_file(path).unwrap();
        drop(Store::open(path).unwrap());
    }),
    ("damaged where only Kanz looks", |path| {
        let word = "UPDATE changes SET search = CAST(x'ff41' AS TEXT) WHERE id = (SELECT max(id) FROM changes)";
        let sql = Connection::open(path).unwrap();
        assert_eq!(sql.execute(word, []).unwrap(), 1);
    }),
];

/// The store does not read there when it opens the file.
fn is_seen_by_the_store(way: &str) -> bool {
    way != WAYS[1].0 && way != WAYS[4].0
}

/// It gets another name, with all that was made on it, and no start after that touches it.
#[test]
fn a_start_keeps_the_last_whole_budget() {
    for (way, loses) in WAYS {
        let copy = Copy::new();
        let whole = versions(&copy.path());
        loses(&copy.path());
        assert!(!copy.starts(), "{way}");
        assert_eq!(copy.names(), [KEPT], "{way}: one file, with its log in it");
        let kept = copy.file(KEPT);
        assert!(can_be_read(&kept).unwrap(), "{way}");
        assert_eq!(versions(&kept), (whole.0, 1), "{way}");
        let mode = std::fs::metadata(&kept).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{way}");
        assert_eq!(copy.last_whole().as_ref(), Some(&kept), "{way}");

        let bytes = std::fs::read(&kept).unwrap();
        // Where nobody looks, the next start finds nothing wrong. The server reads all of it right after.
        for _ in 0..2 {
            assert_eq!(copy.starts(), !is_seen_by_the_store(way), "{way}");
        }
        assert_eq!(copy.names(), [KEPT], "{way}");
        assert!(std::fs::read(&kept).unwrap() == bytes, "{way}");
    }
}

/// R2: an `offline.db` that this Kanz cannot start with is still the last one. An update leaves it with the format
/// of the version before, since nobody opens it, and a bad letter leaves all the rest.
#[test]
fn a_start_keeps_one_that_this_kanz_cannot_read() {
    for spoils in [
        "ALTER TABLE changes RENAME COLUMN search TO words",
        "UPDATE changes SET search = CAST(x'ff41' AS TEXT) WHERE id = (SELECT max(id) FROM changes)",
    ] {
        let copy = Copy::new();
        let left = copy.file(OFFLINE_FILE);
        Connection::open(&left)
            .unwrap()
            .execute_batch(spoils)
            .unwrap();
        assert!(!can_be_read(&left).unwrap(), "{spoils}");
        WAYS[0].1(&copy.path());
        assert!(!copy.starts(), "{spoils}");
        assert_eq!(copy.names(), [KEPT], "{spoils}");
        assert_eq!(copy.last_whole(), Some(copy.file(KEPT)), "{spoils}");
    }
}

/// R2: with a whole budget nothing is only in it.
#[test]
fn a_start_removes_it_once_all_of_the_budget_could_be_read() {
    let copy = Copy::new();
    assert!(copy.starts());
    assert_eq!(copy.names(), Vec::<String>::new());
    assert_eq!(copy.last_whole(), None);
}

/// Neither of the two is whole then.
#[test]
fn one_that_is_damaged_too_is_not_kept() {
    let copy = Copy::new();
    for name in ["kanz.db", OFFLINE_FILE, "offline.db-wal"] {
        let length = std::fs::metadata(copy.file(name)).unwrap().len();
        spoil(&copy.file(name), 0, usize::try_from(length).unwrap());
    }
    assert!(!copy.starts());
    assert_eq!(copy.names(), Vec::<String>::new());
    assert_eq!(copy.last_whole(), None);
}

/// Whichever step a start is killed at, a whole budget is there under one of its names, and the next start ends
/// with it as if nothing had been.
#[cfg(debug_assertions)]
#[test]
fn a_start_that_is_killed_loses_nothing() {
    let copy = Copy::new();
    let whole = versions(&copy.path());
    WAYS[0].1(&copy.path());
    let cuts = Rc::new(RefCell::new(Vec::new()));
    let (from, noted) = (copy.0.path().to_owned(), Rc::clone(&cuts));
    kanz_store::at_each_step(Some(Box::new(move |step| {
        let cut = tempfile::tempdir().unwrap();
        for one in std::fs::read_dir(&from).unwrap() {
            let one = one.unwrap();
            if one.file_type().unwrap().is_file() {
                std::fs::copy(one.path(), cut.path().join(one.file_name())).unwrap();
            }
        }
        noted.borrow_mut().push((step.to_owned(), cut));
    })));
    assert!(!copy.starts());
    kanz_store::at_each_step(None);
    let cuts = cuts.take();
    let steps: Vec<_> = cuts.iter().map(|(step, _)| &**step).collect();
    assert_eq!(steps, kanz_store::STEPS_OF_A_LOSS);
    for (step, cut) in cuts {
        let there = names(cut.path());
        assert_eq!(there.len(), 1, "{step}: {there:?}");
        assert_eq!(
            versions(&cut.path().join(&there[0])),
            (whole.0, 1),
            "{step}"
        );
        let next = Copy(cut);
        assert!(!next.starts(), "{step}");
        assert_eq!(next.names(), [KEPT], "{step}");
        assert_eq!(versions(&next.file(KEPT)), (whole.0, 1), "{step}");
    }
}

/// The names are given once, also within one second.
#[test]
fn each_one_that_is_kept_has_a_name_of_its_own() {
    let copy = Copy::new();
    let one = copy.file("one.db");
    copy_file(&copy.file(OFFLINE_FILE), &one).unwrap();
    std::fs::remove_file(copy.path()).unwrap();
    assert!(!copy.starts());
    std::fs::rename(&one, copy.file(OFFLINE_FILE)).unwrap();
    // The one that is served, or that could not be moved, is the newest.
    assert_eq!(copy.last_whole(), Some(copy.file(OFFLINE_FILE)));
    assert!(!copy.starts());
    let second = "offline-2026-12-15-1-2.db";
    assert_eq!(copy.names(), [second, KEPT]);
    // Those of another budget are not for this one.
    assert_eq!(last_whole(&copy.path(), "another"), None);
}

/// It is made again while Kanz runs, as after a full disk or when a conflict was settled. The old one stays
/// when there is nothing to make a new one of.
#[test]
fn making_it_again_never_begins_with_a_loss() {
    let copy = Copy::new();
    let path = copy.path();
    let (_machine, store) = {
        // As a server has it: the `offline.db` is of its own.
        let away = tempfile::tempdir().unwrap();
        for name in copy.names() {
            std::fs::rename(copy.file(&name), away.path().join(&name)).unwrap();
        }
        let open = open_here(&path, WHEN).unwrap();
        for name in names(away.path()) {
            std::fs::rename(away.path().join(&name), copy.file(&name)).unwrap();
        }
        open
    };
    let store = store.unwrap();
    let before = versions(&copy.file(OFFLINE_FILE));
    assert_eq!(before.1, 1);
    let another = Connection::open(&path).unwrap();
    let writes = "CREATE TABLE another (one); DROP TABLE another; PRAGMA wal_checkpoint(TRUNCATE)";
    another.execute_batch(writes).unwrap();
    WAYS[0].1(&path);
    assert!(store.go_offline(Numbers::TEMPORARY).is_err());
    assert_eq!(versions(&copy.file(OFFLINE_FILE)), before);
}

fn replacement<'a>(identity: &'a str, same_history: bool) -> Replacement<'a> {
    Replacement {
        identity,
        replaced: 0,
        apart: (!same_history).then_some(&Plain as _),
        here: None,
        follows: None,
        queue: None,
        at: 1,
        did: "Something came",
    }
}

/// What comes has all that was here, or it does not. In the second case nobody could tell after it that the budget
/// from before was lost, so it is kept before anything is decided.
#[test]
fn what_takes_the_place_of_a_lost_budget_takes_nothing_whole_with_it() {
    for (is_lost, same_history, names) in [
        (Some(0), false, vec![KEPT]),
        (Some(4), false, vec![KEPT]),
        (Some(0), true, vec![]),
        (None, false, vec![]),
        (None, true, vec![]),
    ] {
        let about = format!("lost: {is_lost:?}, the same history: {same_history}");
        let copy = Copy::new();
        let path = copy.path();
        copy_file(&path, &new_file(&path)).unwrap();
        let machine = opens_to_replace(&copy);
        if let Some(way) = is_lost {
            WAYS[way].1(&path);
        }
        let budget = copy.budget();
        machine
            .replace(&path, &replacement(&budget, same_history), WHEN)
            .unwrap();
        drop(machine);
        assert!(copy.starts(), "{about}");
        assert_eq!(copy.names(), names, "{about}");
    }
}

/// `queue.db` as `kanz backups restore` has it, and a server that closed all the rest. The new file is there.
fn opens_to_replace(copy: &Copy) -> Machine {
    let coming = new_file(&copy.path());
    let kept = copy.file("kept-for-the-test");
    std::fs::rename(&coming, &kept).unwrap();
    let (machine, here) = open_to_replace(&copy.path(), WHEN).unwrap();
    drop(here);
    std::fs::rename(&kept, &coming).unwrap();
    assert_eq!(copy.names().len(), 3, "nothing is decided about it yet");
    machine
}

/// The disk gives no answer about `kanz.db`: that says nothing of what is in it. Nothing is removed for it.
#[test]
fn what_nobody_knows_decides_nothing() {
    let copy = Copy::new();
    let before = copy.names();
    // A folder cannot be opened as a file, and is not damaged.
    std::fs::remove_file(copy.path()).unwrap();
    std::fs::create_dir(copy.path()).unwrap();
    assert!(leave_offline(&copy.path(), WHEN, true).unwrap());
    assert_eq!(copy.names(), before);
}

/// The last version of the main server is still known, so what comes can be compared with it.
#[test]
fn queue_db_still_knows_how_far_the_lost_one_was() {
    let copy = Copy::new();
    let (version, _) = versions(&copy.path());
    WAYS[2].1(&copy.path());
    let (machine, store) = open_here(&copy.path(), WHEN).unwrap();
    assert!(store.is_none());
    let last: Option<Last> = machine.follows().unwrap().unwrap().last;
    assert_eq!(last.unwrap().version, u64::try_from(version).unwrap());
}
