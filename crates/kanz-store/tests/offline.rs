//! `offline.db`, and the numbers of what is made in it. The rules are those of
//! `docs/architecture/sync.md`.

#[path = "common/inputs.rs"]
mod inputs;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use kanz_core::{
    Assignment, Category, Change, Counts, Entity, Group, Id, Line, Money, Transaction,
    TransactionKind, Transfer, made,
};
use kanz_store::{
    Act, Applied, Area, Did, Does, Entry, Given, How, Kept, Machine, MadeOn, Numbered, Numbers,
    OFFLINE_FILE, Queued, REAL_NUMBERS_END, Real, Replacement, Store, Touch, copy_file,
    in_the_numbers_of, leave_offline, log, new_file, open_here, open_reader, open_to_replace,
};
use rusqlite::Connection;

use inputs::Plain;

const OF_0_2_0: &str = include_str!("files/budget-0.2.0.sql");
const WHEN: &str = "2026-12-15-1";
const FIRST: Numbers = Numbers::TEMPORARY;

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        let folder = Self(tempfile::tempdir().unwrap());
        let old = Connection::open(folder.file("kanz.db")).unwrap();
        old.execute_batch(OF_0_2_0).unwrap();
        folder
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn open(&self) -> (Machine, Store) {
        let (machine, store) = open_here(&self.file("kanz.db"), WHEN).unwrap();
        (machine, store.unwrap())
    }

    /// What is there of `offline.db`.
    fn offline(&self) -> Vec<String> {
        let all = std::fs::read_dir(self.0.path()).unwrap();
        let names = all.map(|one| one.unwrap().file_name().to_string_lossy().into_owned());
        let mut names: Vec<_> = names
            .filter(|name| name.starts_with(OFFLINE_FILE))
            .collect();
        names.sort();
        names
    }
}

/// An `offline.db` that shows nothing which was set aside.
const NEW_FILE: MadeOn<'_> = MadeOn {
    shows: &|_| Ok(false),
    uses: &|_| BTreeSet::new(),
};

/// An account, a group and a category of the budget.
fn some(store: &Store) -> (Id, Id, Id) {
    let budget = store.budget();
    let account = budget.accounts().into_iter().find(|one| one.on_budget);
    let category = budget.categories().remove(0);
    (account.unwrap().id, category.group, category.id)
}

fn spent(id: Id, account: Id, category: Id, amount: i64) -> Transaction {
    Transaction {
        id,
        date: "2026-12-15".parse().unwrap(),
        account,
        title: "Bakery".into(),
        amount: Money::units(-amount),
        kind: TransactionKind::Normal,
        transfer: None,
        deleted: None,
        lines: vec![Line {
            category: Counts::Category(category),
            amount: Money::units(-amount),
            memo: String::new(),
        }],
    }
}

fn category(id: Id, group: Id, name: &str) -> Category {
    Category {
        id,
        group,
        name: name.into(),
        position: 900,
        hidden: false,
        pinned: None,
        note: String::new(),
    }
}

fn group(id: Id, name: &str) -> Group {
    Group {
        id,
        name: name.into(),
        colour: "#3B5BC0".into(),
        position: 900,
        hidden: false,
    }
}

fn make(store: &mut Store, changes: Vec<Change>) -> Applied {
    let entry = Entry {
        operation: "test".into(),
        area: Area::Budget,
        did: "Did something".into(),
        reason: None,
        automatic: false,
        door: "app".into(),
    };
    store
        .commit(&entry, &Act::default(), changes, None)
        .unwrap()
}

fn queued(key: &str) -> Queued {
    Queued {
        key: key.into(),
        format: 1,
        operation: "test".into(),
        input: "{}".into(),
        request: "test {}".into(),
        reason: None,
        made_at: 1_797_325_918,
        made_on: "2026-12-15".parse().unwrap(),
        door: "app".into(),
        connection: None,
        did: Did {
            based_on: 5,
            did: "Did something".into(),
            effect: "{}".into(),
            touches: Vec::new(),
        },
    }
}

/// The numbers of what a change made.
fn given(applied: &Applied) -> Given {
    let mut given = Given::default();
    for (entity, place, id) in made(&applied.changes) {
        given.give(Numbered::Record(entity), place, id);
    }
    given.give(Numbered::Change, 0, applied.change);
    given
}

/// R1, R2, R20.
#[test]
fn offline_db_goes_on_from_the_budget_with_numbers_of_its_own() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    let (account, _, category) = some(&store);
    let mut away = store.go_offline(FIRST).unwrap();
    assert_eq!(away.path(), folder.file(OFFLINE_FILE));
    let mode = std::fs::metadata(away.path()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(away.identity(), store.identity());
    // It has a version of its own before there is a change in it.
    assert_eq!(away.budget().version, FIRST.version);
    let facts = |store: &Store| {
        let mut facts = store.budget().snapshot();
        facts.version = 0;
        facts
    };
    assert_eq!(facts(&away), facts(&store));
    assert_eq!(away.check().unwrap().problems, Vec::<String>::new());

    let one = spent(FIRST.record, account, category, 5);
    let applied = make(&mut away, vec![Change::new(one)]);
    assert_eq!(
        (applied.change, applied.version),
        (FIRST.change, FIRST.version + 1)
    );
    let next = Numbers {
        record: FIRST.record + 1,
        change: FIRST.change + 1,
        version: FIRST.version + 2,
    };
    assert_eq!(away.next_numbers().unwrap(), next);
    assert!(!store.has_temporary_numbers().unwrap());
    assert_eq!(
        log::rows(&open_reader(away.path()).unwrap(), applied.version)
            .unwrap()
            .len(),
        1
    );

    // Another one takes the place of what is left of the last.
    drop(away);
    assert!(folder.offline().len() > 1, "its log is left beside it");
    let away = store.go_offline(next).unwrap();
    assert_eq!(facts(&away), facts(&store));
    away.close_offline();
    assert!(leave_offline(store.path(), WHEN, true).unwrap());
    assert_eq!(folder.offline(), Vec::<String>::new());

    // And a start removes it.
    drop(store.go_offline(next).unwrap());
    drop((machine, store));
    let (_, store) = folder.open();
    assert_eq!(folder.offline(), Vec::<String>::new());
    assert!(!store.has_temporary_numbers().unwrap());
}

/// R20.
#[test]
fn what_is_made_again_gets_the_numbers_it_had() {
    let folder = Folder::new();
    let (_machine, store) = folder.open();
    let (account, _, category) = some(&store);
    let mut away = store.go_offline(FIRST).unwrap();
    // Numbers that were given before, and those that come next.
    let (had, next) = (
        FIRST.change + 3,
        Numbers {
            record: FIRST.record + 20,
            change: FIRST.change + 20,
            version: FIRST.version + 20,
        },
    );
    away.number_from(next);
    let kept = Kept {
        change: Some(had),
        transactions: Vec::new(),
    };
    let two = [
        Change::new(spent(FIRST.record + 7, account, category, 5)),
        Change::new(spent(FIRST.record + 4, account, category, 6)),
    ];
    // What is only tried takes none of them.
    away.keep(kept.clone());
    let tried = away.attempt(false, |away| {
        Ok::<_, kanz_store::StoreError>(make(away, two.to_vec()).change)
    });
    assert_eq!(tried.unwrap().unwrap(), had);
    let first = make(&mut away, two.to_vec());
    assert_eq!(first.change, had);
    // The one after it is a new one.
    let other = make(
        &mut away,
        vec![Change::new(spent(next.record, account, category, 7))],
    );
    assert_eq!(other.change, next.change);

    // The transactions of a balance, in the order they are written.
    let numbers = |applied: &[Applied]| -> Vec<Id> {
        let all = applied.iter().flat_map(|one| made(&one.changes));
        all.map(|(.., id)| id).collect()
    };
    let today = "2026-12-16".parse().unwrap();
    let act = Act::default();
    let undone = |away: &mut Store, change| away.undo(change, How::Balance(today), &act).unwrap();
    away.keep(Kept {
        change: None,
        transactions: vec![FIRST.record + 9],
    });
    // It was one more than is known when it is made again.
    let new = away.next_numbers().unwrap().record;
    assert_eq!(
        numbers(&undone(&mut away, first.change)),
        [FIRST.record + 9, new]
    );
    assert_eq!(numbers(&undone(&mut away, other.change)), [new + 1]);
}

/// R20: also when what they were given for was only tried, or could not be saved.
#[test]
fn numbers_are_given_once_whatever_becomes_of_them() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    let mut away = store.go_offline(FIRST).unwrap();
    let interest = |loan: Id| format!("interest/{loan}/2027-01");
    let of = |next: Numbers| {
        let mut given = Given::default();
        given.give(Numbered::Record(Entity::Transaction), 0, next.record);
        given.give(Numbered::Change, 0, next.change);
        given
    };
    let after = |next: Numbers| Numbers {
        record: next.record + 1,
        change: next.change + 1,
        ..next
    };
    let first = away.next_numbers().unwrap();
    let tried = away.attempt(false, |away| {
        away.given_until(after(first));
        machine.give(&[(interest(7), of(first))], after(first))
    });
    tried.unwrap().unwrap();
    let next = away.next_numbers().unwrap();
    assert_eq!(next, after(first));

    // It gets others the next time, and those are the ones it has from then on.
    away.given_until(after(next));
    let given = [(interest(7), of(next))];
    machine.give(&given, after(next)).unwrap();
    assert_eq!(machine.given(&interest(7)).unwrap(), of(next));
    // Those before it were given, and so were these.
    away.given_until(first);
    assert_eq!(away.next_numbers().unwrap(), after(next));
    assert_eq!(machine.next_numbers().unwrap(), after(next));
    // One number for two things is an error, and neither has another one after it.
    let another = [(interest(8), of(next))];
    assert!(machine.give(&another, after(next)).is_err());
    assert_eq!(machine.given(&interest(7)).unwrap(), of(next));
    assert!(machine.given(&interest(8)).unwrap().is_empty());
}

/// R20: a change and its numbers are in the queue at once, or neither is.
#[test]
fn the_numbers_of_a_change_are_queued_with_it() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    let mut one = Given::default();
    one.give(Numbered::Record(Entity::Transaction), 0, FIRST.record);
    one.give(Numbered::Record(Entity::Transaction), 1, FIRST.record + 2);
    one.give(Numbered::Record(Entity::Category), 0, FIRST.record + 1);
    one.give(Numbered::Change, 0, FIRST.change);
    let next = Numbers {
        record: FIRST.record + 3,
        change: FIRST.change + 1,
        version: FIRST.version + 2,
    };
    let queue_with = |key, given, next| machine.queue_with(&queued(key), given, next, &NEW_FILE);
    queue_with("m/one", &one, next).unwrap();
    // A number is given once, so nothing of this one is there.
    assert!(queue_with("m/two", &one, next).is_err());
    drop((machine, store));

    let (machine, _store) = folder.open();
    assert_eq!(machine.given("m/one").unwrap(), one);
    assert_eq!(machine.next_numbers().unwrap(), next);
    assert!(machine.queued_as("m/two").unwrap().is_none());
    assert!(machine.given("m/two").unwrap().is_empty());
    let of = |what| one.of(what).collect::<Vec<_>>();
    assert_eq!(
        of(Numbered::Record(Entity::Transaction)),
        [FIRST.record, FIRST.record + 2]
    );
    assert_eq!(of(Numbered::Record(Entity::Account)), Vec::<Id>::new());
    assert_eq!(of(Numbered::Change), [FIRST.change]);

    // R31: they go with it too, and nothing gets them again.
    let row = machine.queued_as("m/one").unwrap().unwrap();
    machine.was_refused(row.id).unwrap();
    assert!(machine.given("m/one").unwrap().is_empty());
    assert_eq!(machine.next_numbers().unwrap(), next);
}

/// R21.
#[test]
fn a_temporary_number_stands_for_the_one_that_the_main_server_gave() {
    let folder = Folder::new();
    let (machine, mut store) = folder.open();
    let (account, _, category_id) = some(&store);
    let id = |at: Id| FIRST.record + at;
    // The new group and what is in it are in another order there, and one transaction more is here.
    let made_here = |id: &dyn Fn(Id) -> Id| {
        vec![
            Change::new(group(id(0), "Trips")),
            Change::new(category(id(1), id(0), "Train")),
            Change::new(spent(id(2), account, category_id, 5)),
            Change::new(spent(id(3), account, category_id, 6)),
        ]
    };
    let mut away = store.go_offline(FIRST).unwrap();
    let here = make(&mut away, made_here(&id));
    let mut numbers = given(&here);
    numbers.give(Numbered::Record(Entity::Transaction), 2, id(9));
    let next = away.next_numbers().unwrap();
    machine
        .queue_with(&queued("m/one"), &numbers, next, &NEW_FILE)
        .unwrap();
    assert_eq!(machine.real(id(1)).unwrap(), None);

    let first = store.next_id();
    let there = |at: Id| first + 3 - at;
    let made_there = made_here(&there);
    let [group, category, one, two] = <[Change; 4]>::try_from(made_there).unwrap();
    let there = make(&mut store, vec![one, group, two, category]);
    let version = there.version;
    assert!(
        machine
            .is_over(store.connection(), "m/one", version, 9)
            .unwrap()
            .is_some()
    );
    let real = |temporary| machine.real(temporary).unwrap();
    for (at, is) in [(0, 3), (1, 2), (2, 1), (3, 0)] {
        let expected = Real {
            number: first + is,
            since: version,
            is_of_another: false,
        };
        assert_eq!(real(id(at)), Some(expected), "{at}");
    }
    assert_eq!(real(here.change).unwrap().number, there.change);
    // What has no counterpart, and what nobody gave.
    assert_eq!((real(id(9)), real(id(100))), (None, None));
    // What a change is about keeps its number in the queue.
    assert_eq!(machine.given("m/one").unwrap(), numbers);
}

/// R21: an undo makes a change of its own only for the queue.
#[test]
fn an_undo_has_no_number_and_its_balance_has() {
    let folder = Folder::new();
    let (machine, mut store) = folder.open();
    let (account, _, category) = some(&store);
    let bought = spent(store.next_id(), account, category, 5);
    let bought = make(&mut store, vec![Change::new(bought)]);
    let mut away = store.go_offline(FIRST).unwrap();
    let how = How::Balance("2026-12-16".parse().unwrap());
    let act = Act::default();
    let mut here = away.undo(bought.change, how, &act).unwrap();
    let mut numbers = Given::default();
    for (entity, place, id) in made(&here.remove(0).changes) {
        numbers.give(Numbered::Record(entity), place, id);
    }
    assert_eq!(numbers.numbers().collect::<Vec<_>>(), [FIRST.record]);
    let next = away.next_numbers().unwrap();
    machine
        .queue_with(&queued("m/undo"), &numbers, next, &NEW_FILE)
        .unwrap();

    let there = store.undo(bought.change, how, &act).unwrap().remove(0);
    machine
        .is_over(store.connection(), "m/undo", there.version, 9)
        .unwrap();
    let real = machine.real(FIRST.record).unwrap().unwrap();
    assert_eq!(real.number, made(&there.changes)[0].2);
}

/// R49.
#[test]
fn a_version_of_an_offline_db_says_what_it_was_made_from() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    let at = FIRST.version;
    let from = |version| machine.made_from(version).unwrap();
    assert_eq!(from(at + 5), None);
    let numbers = |version| Numbers { version, ..FIRST };
    machine
        .give_to_a_file(at, 849, &[], numbers(at + 4))
        .unwrap();
    let mut interest = Given::default();
    interest.give(Numbered::Record(Entity::Transaction), 0, FIRST.record);
    let key = "interest/7/2026-11".to_owned();
    let given = [(key.clone(), interest.clone())];
    machine
        .give_to_a_file(at + 4, 860, &given, numbers(at + 9))
        .unwrap();
    assert_eq!(machine.given(&key).unwrap(), interest);
    for (version, expected) in [(at, 849), (at + 3, 849), (at + 4, 860), (at + 99, 860)] {
        assert_eq!(from(version), Some(expected), "{version}");
    }
    assert_eq!(from(849), None, "a real one is of kanz.db");
    drop((machine, store));
    let (machine, _store) = folder.open();
    assert_eq!(machine.made_from(at + 8).unwrap(), Some(860));
    assert_eq!(machine.next_numbers().unwrap().version, at + 9);
}

/// R44: a number may be that of another record in the history that comes.
#[test]
fn another_history_undoes_the_pairs() {
    let folder = Folder::new();
    let (machine, mut store) = folder.open();
    let (account, _, category) = some(&store);
    let mut numbers = Given::default();
    numbers.give(Numbered::Record(Entity::Transaction), 0, FIRST.record);
    machine
        .queue_with(&queued("m/one"), &numbers, FIRST, &NEW_FILE)
        .unwrap();
    machine
        .give_to_a_file(FIRST.version, 849, &[], FIRST)
        .unwrap();
    let budget = folder.file("kanz.db");
    let backup = folder.file("backup.db");
    copy_file(&budget, &backup).unwrap();
    let one = spent(store.next_id(), account, category, 5);
    let there = make(&mut store, vec![Change::new(one)]);
    machine
        .is_over(store.connection(), "m/one", there.version, 9)
        .unwrap();
    assert!(machine.real(FIRST.record).unwrap().is_some());
    let identity = store.identity().to_owned();
    drop((machine, store));

    let (machine, here) = open_to_replace(&budget, WHEN).unwrap();
    drop(here);
    copy_file(&backup, &new_file(&budget)).unwrap();
    let by = Replacement {
        identity: &identity,
        replaced: 1,
        apart: Some(&Plain),
        here: None,
        follows: None,
        queue: None,
        at: 1,
        did: "Restored",
    };
    machine.replace(&budget, &by, WHEN).unwrap();
    assert_eq!(machine.real(FIRST.record).unwrap(), None);
    // Compared from the beginning, and never let through.
    assert_eq!(machine.made_from(FIRST.version).unwrap(), Some(0));
    assert_eq!(machine.given("m/one").unwrap(), numbers);
}

/// R21, R24.
#[test]
fn what_a_change_touches_is_found_in_another_file() {
    let known = |id: Id| (id == FIRST.record).then_some(14);
    let there = |one: Touch| in_the_numbers_of(&[one], known);
    let assigned = |category| {
        let one = Assignment {
            category,
            month: "2026-12".parse().unwrap(),
            amount: Money::units(5),
        };
        Touch::of(&Change::new(one), Does::Adds)
    };
    let one = |id| Touch::of(&Change::new(spent(id, 3, 14, 5)), Does::Replaces);
    assert_eq!(there(assigned(FIRST.record)), [assigned(14)]);
    assert_eq!(there(assigned(7)), [assigned(7)]);
    assert_eq!(there(assigned(FIRST.record + 1)), []);
    assert_eq!(there(one(FIRST.record)), [one(14)]);
    assert_eq!(there(one(FIRST.record + 1)), []);
    assert_eq!(there(one(REAL_NUMBERS_END)), [one(REAL_NUMBERS_END)]);

    // What it makes on `kanz.db` has a number that this machine guessed. The main server may give that one
    // to something else.
    let new = |id| Touch::of(&Change::new(category(id, 1, "Sports")), Does::Makes);
    let guessed = [new(57), assigned(57), one(512)];
    assert_eq!(in_the_numbers_of(&guessed, known), [one(512)]);
    let given = [new(FIRST.record), assigned(FIRST.record)];
    assert_eq!(in_the_numbers_of(&given, known), [new(14), assigned(14)]);
}

/// The two sides of a transfer are found by their places, whatever their old numbers are.
#[test]
fn both_sides_of_a_balanced_transfer_keep_their_numbers() {
    let folder = Folder::new();
    let (_machine, mut store) = folder.open();
    let budget = store.budget();
    let on_budget = budget.accounts().into_iter().filter(|one| one.on_budget);
    let accounts: Vec<_> = on_budget.map(|one| one.id).take(2).collect();
    let first = store.next_id();
    let side = |at: usize, amount: i64| Transaction {
        // The second one that is written has the lower number.
        id: first + 1 - Id::try_from(at).unwrap(),
        account: accounts[at],
        amount: Money::units(amount),
        lines: Vec::new(),
        transfer: Some(Transfer {
            transaction: first + Id::try_from(at).unwrap(),
            account: accounts[1 - at],
        }),
        ..spent(0, 0, 0, 0)
    };
    let moved = vec![Change::new(side(0, -5)), Change::new(side(1, 5))];
    let moved = make(&mut store, moved).change;
    let how = How::Balance("2026-12-16".parse().unwrap());
    let act = Act::default();
    let made_once = |first, kept: Vec<Id>| {
        let mut away = store.go_offline(first).unwrap();
        away.keep(Kept {
            change: None,
            transactions: kept,
        });
        let applied = away.undo(moved, how, &act).unwrap().remove(0).changes;
        away.close_offline();
        applied
    };
    let one = made_once(FIRST, Vec::new());
    let kept: Vec<_> = made(&one).into_iter().map(|(.., id)| id).collect();
    let later = Numbers {
        record: FIRST.record + 50,
        ..FIRST
    };
    assert_eq!(made_once(later, kept), one);
}
