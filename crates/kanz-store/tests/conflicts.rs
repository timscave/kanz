//! What is set aside and what waits for it (R14, R25 and R28 to R31 in `docs/architecture/sync.md`). An
//! input here is made up: it says which temporary numbers it uses.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use kanz_core::{Entity, Id};
use kanz_store::{
    Asks, Did, Does, Given, MACHINE_FILE, Machine, MadeOn, Numbered, Numbers, QueueRow, Queued,
    Real, RowState, Subject, Told, Touch, Waiting, Why, open_here,
};
use proptest::prelude::*;
use rusqlite::Connection;

const WHEN: &str = "2026-12-15-1";
const FIRST: Numbers = Numbers::TEMPORARY;
const PROBLEM: &str = r#"{"code":"stale","message":"Changed."}"#;

/// The temporary numbers in an input, as `kanz-commands` finds them.
fn uses(row: &QueueRow) -> BTreeSet<Id> {
    let input = row.input.as_deref().unwrap_or_default();
    let words = input.split(' ').filter_map(|word| word.parse().ok());
    words.collect()
}

const NOTHING_ASIDE: MadeOn<'_> = MadeOn {
    shows: &|_| Ok(false),
    uses: &uses,
};

/// The queue of a machine whose changes were made on an `offline.db`.
struct Queue {
    folder: tempfile::TempDir,
    machine: Machine,
    /// The number that the next record gets.
    next: Cell<Id>,
}

/// A record that was there before.
fn old(id: Id, does: Does) -> Touch {
    Touch {
        on: Subject::Record(Entity::Transaction, id),
        does,
    }
}

fn replaces(id: Id) -> Touch {
    old(id, Does::Replaces)
}

fn assigns(category: Id, does: Does) -> Touch {
    Touch {
        on: Subject::Assigned(category, "2026-12".parse().unwrap()),
        does,
    }
}

impl Queue {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let machine = open_here(&folder.path().join("kanz.db"), WHEN).unwrap().0;
        Self {
            folder,
            machine,
            next: Cell::new(FIRST.record),
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// The same after a start.
    fn again(self) -> Self {
        let Self {
            folder,
            machine,
            next,
        } = self;
        drop(machine);
        let machine = open_here(&folder.path().join("kanz.db"), WHEN).unwrap().0;
        Self {
            folder,
            machine,
            next,
        }
    }

    fn sql(&self) -> Connection {
        Connection::open(self.file(MACHINE_FILE)).unwrap()
    }

    /// Another machine with the same budget and the same queue.
    fn copy(&self) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for name in ["kanz.db", MACHINE_FILE] {
            let from = Connection::open(self.file(name)).unwrap();
            let to = folder.path().join(name);
            from.execute("VACUUM INTO ?1", [to.to_str()]).unwrap();
        }
        let machine = open_here(&folder.path().join("kanz.db"), WHEN).unwrap().0;
        Self {
            folder,
            machine,
            next: self.next.clone(),
        }
    }

    /// Queues a change that uses the numbers of others. It gets one of its own, whatever it makes.
    fn add_on(&self, key: &str, uses: &[Id], touches: Vec<Touch>, made_on: &MadeOn<'_>) -> Id {
        let own = self.next.replace(self.next.get() + 1);
        let words: Vec<_> = uses.iter().map(Id::to_string).collect();
        let mut given = Given::default();
        given.give(Numbered::Record(Entity::Category), 0, own);
        let next = Numbers {
            record: own + 1,
            ..FIRST
        };
        let change = Queued {
            key: key.into(),
            format: 1,
            operation: "test".into(),
            input: format!("{key} {}", words.join(" ")),
            request: "test".into(),
            reason: None,
            made_at: 1_797_325_918,
            made_on: "2026-12-15".parse().unwrap(),
            door: "app".into(),
            connection: None,
            did: Did {
                based_on: 849,
                did: "Did something".into(),
                effect: "{}".into(),
                touches,
            },
        };
        (self.machine.queue_with(&change, &given, next, made_on)).unwrap()
    }

    fn add(&self, key: &str, uses: &[Id], touches: Vec<Touch>) -> Id {
        self.add_on(key, uses, touches, &NOTHING_ASIDE)
    }

    /// The number that a change made.
    fn made(&self, key: &str) -> Id {
        let given = self.machine.given(key).unwrap();
        given.get(Numbered::Record(Entity::Category), 0).unwrap()
    }

    fn row(&self, id: Id) -> QueueRow {
        self.machine.queued(id).unwrap().unwrap()
    }

    fn set_aside(&self, id: Id, why: Why) {
        self.machine.set_aside(id, why, PROBLEM, &uses).unwrap();
    }

    /// The log has the change of a row. Answers with those that are queued again.
    fn is_over(&self, id: Id, version: u64) -> Vec<Id> {
        let budget = self.budget(version);
        let key = self.row(id).key;
        let over = self.machine.is_over(&budget, &key, version, 9).unwrap();
        over.unwrap_or_default()
    }

    /// A log that has a change at a version, which made nothing that anybody asks about.
    fn budget(&self, version: u64) -> Connection {
        let budget = Connection::open_in_memory().unwrap();
        budget
            .execute_batch(&format!(
                "CREATE TABLE applications (version INTEGER, change_id INTEGER, kind TEXT);
                 CREATE TABLE application_rows
                     (version INTEGER, position INTEGER, entity TEXT, before TEXT, after TEXT);
                 INSERT INTO applications VALUES ({version}, 7, 'do');"
            ))
            .unwrap();
        budget
    }

    /// What a person sees of a row: its state, its reason, and what it waits for.
    fn is(&self, id: Id) -> (RowState, Option<Why>, Vec<Id>) {
        let row = self.row(id);
        (row.state, row.why, row.waits_for)
    }

    fn waiting(&self) -> Vec<Id> {
        let waiting = self.machine.waiting().unwrap();
        waiting.into_iter().map(|row| row.id).collect()
    }
}

const QUEUED: (RowState, Option<Why>, Vec<Id>) = (RowState::Queued, None, Vec::new());

fn waits(waits_for: &[Id]) -> (RowState, Option<Why>, Vec<Id>) {
    (RowState::Conflict, Some(Why::Waits), waits_for.to_vec())
}

fn aside(waits_for: &[Id]) -> (RowState, Option<Why>, Vec<Id>) {
    (RowState::Conflict, Some(Why::Changed), waits_for.to_vec())
}

/// R29: by the number that it made, by a record in either direction, and by what waits itself.
#[test]
fn what_depends_on_a_change_waits_with_it() {
    let queue = Queue::new();
    let before = queue.add("m/before", &[], vec![replaces(7)]);
    let first = queue.add("m/first", &[], vec![replaces(7), assigns(14, Does::Adds)]);
    let number = queue.made("m/first");
    let by_number = queue.add("m/by number", &[number], vec![old(1, Does::Adds)]);
    let rests_on_it = queue.add("m/rests on it", &[], vec![assigns(14, Does::Replaces)]);
    let it_rests_on = queue.add("m/it rests on", &[], vec![old(7, Does::Adds)]);
    let in_turn = queue.add("m/in turn", &[queue.made("m/by number")], vec![]);
    let other = queue.add("m/other", &[], vec![replaces(8), assigns(15, Does::Adds)]);
    let adds_too = queue.add("m/adds too", &[], vec![assigns(16, Does::Adds)]);
    queue.machine.mark_sent(first).unwrap();
    queue.set_aside(first, Why::Changed);

    assert_eq!(queue.is(before), QUEUED, "it was made before");
    assert_eq!(queue.is(first), aside(&[]));
    assert_eq!(queue.row(first).problem.as_deref(), Some(PROBLEM));
    assert_eq!(queue.is(by_number), waits(&[first]));
    assert_eq!(queue.row(by_number).problem, None);
    // Both touch what the first one does, and one of the two replaces it.
    assert_eq!(queue.is(rests_on_it), waits(&[first]));
    assert_eq!(queue.is(it_rests_on), waits(&[first]));
    assert_eq!(queue.is(in_turn), waits(&[by_number]));
    assert_eq!(queue.waiting(), [before, other, adds_too]);
    // One question, whatever waits for its answer.
    let counted = Waiting {
        queued: 3,
        conflicts: 1,
    };
    assert_eq!(queue.machine.how_many_wait().unwrap(), counted);
    let all = queue.machine.aside().unwrap().into_iter();
    let all: Vec<_> = all.map(|row| row.id).collect();
    assert_eq!(all, [first, by_number, rests_on_it, it_rests_on, in_turn]);

    // R30.
    let queue = queue.again();
    assert_eq!(queue.is(in_turn), waits(&[by_number]));
    assert_eq!(queue.machine.how_many_wait().unwrap(), counted);
}

/// R21, R29: the number that this machine guessed may be that of something else, and the temporary one of a
/// record and its real one are the same record.
#[test]
fn a_change_depends_on_records_and_not_on_what_they_are_called() {
    let queue = Queue::new();
    let guessed = queue.add("m/guessed", &[], vec![old(513, Does::Makes)]);
    let other = queue.add("m/other", &[], vec![replaces(513)]);
    queue.set_aside(guessed, Why::Refused);
    assert_eq!(queue.is(other), QUEUED);

    // An `offline.db` that was made since gave it a temporary one, and that is the one others know it by.
    let category = |id, does| Touch {
        on: Subject::Record(Entity::Category, id),
        does,
    };
    let guessed = queue.add("m/new", &[], vec![category(57, Does::Makes)]);
    let there = category(queue.made("m/new"), Does::Replaces);
    let moves_it = queue.add("m/moves it", &[], vec![there]);
    let other = queue.add("m/another", &[], vec![category(57, Does::Replaces)]);
    queue.set_aside(guessed, Why::Refused);
    assert_eq!(queue.is(moves_it), waits(&[guessed]));
    assert_eq!(queue.is(other), QUEUED);

    // A category that has its real number by now, and two changes from before and after it.
    let maker = queue.add("m/maker", &[], vec![]);
    let temporary = queue.made("m/maker");
    let one = queue.add("m/one", &[], vec![assigns(temporary, Does::Replaces)]);
    let two = queue.add("m/two", &[], vec![assigns(14, Does::Adds)]);
    queue.machine.mark_sent(maker).unwrap();
    queue.is_over(maker, 850);
    let set = "UPDATE numbers SET real = 14 WHERE temporary = ?1";
    queue.sql().execute(set, [temporary]).unwrap();
    queue.set_aside(one, Why::Changed);
    assert_eq!(queue.is(two), waits(&[one]));
}

/// R29: one that has a reason of its own waits for what it could not be made without, and for nothing else.
#[test]
fn one_with_a_reason_of_its_own_waits_for_what_made_its_numbers() {
    let queue = Queue::new();
    let maker = queue.add("m/maker", &[], vec![replaces(7)]);
    let number = queue.made("m/maker");
    let uses_it = queue.add("m/uses it", &[number], vec![replaces(7)]);
    let shares = queue.add("m/shares", &[], vec![replaces(7)]);
    let dropped = queue.add("m/dropped", &[number], vec![]);
    let only_waits = queue.add("m/only waits", &[], vec![replaces(8), replaces(7)]);
    let eight = queue.add("m/eight", &[], vec![replaces(8)]);
    for id in [uses_it, shares, dropped] {
        queue.set_aside(id, Why::Refused);
    }
    queue.machine.leave_out(dropped, 5).unwrap();
    assert_eq!(queue.is(only_waits), waits(&[uses_it, shares]));
    assert_eq!(queue.is(eight), waits(&[only_waits]));
    queue.set_aside(maker, Why::Changed);

    let refused = |waits_for| (RowState::Conflict, Some(Why::Refused), waits_for);
    assert_eq!(queue.is(uses_it), refused(vec![maker]));
    assert_eq!(queue.is(shares), refused(vec![]));
    assert_eq!(
        queue.is(dropped),
        (RowState::Dropped, Some(Why::Refused), vec![maker])
    );
    // It waits for one more, as if it was still queued.
    assert_eq!(queue.is(only_waits), waits(&[maker, uses_it, shares]));
    assert_eq!(queue.is(eight), waits(&[only_waits]));
}

/// R14, R29: what the log brings lets go of what waited for it alone. That goes to the end of the queue,
/// with all that waits for it and in the order it had.
#[test]
fn what_the_log_brings_lets_go_of_what_waited_for_it() {
    let queue = Queue::new();
    let one = queue.add("m/one", &[], vec![]);
    let two = queue.add("m/two", &[], vec![]);
    let (of_one, of_two) = (queue.made("m/one"), queue.made("m/two"));
    let needs_one = queue.add("m/needs one", &[of_one], vec![]);
    let needs_both = queue.add("m/needs both", &[of_one, of_two], vec![]);
    let in_turn = queue.add("m/in turn", &[queue.made("m/needs one")], vec![]);
    let own = queue.add("m/own", &[of_one], vec![]);
    let after_both = queue.add("m/after both", &[queue.made("m/needs both")], vec![]);
    let other = queue.add("m/other", &[], vec![]);
    queue.set_aside(own, Why::Changed);
    queue.set_aside(one, Why::Changed);
    queue.set_aside(two, Why::Changed);
    assert_eq!(queue.is(needs_both), waits(&[one, two]));
    assert_eq!(queue.waiting(), [other]);

    let queue = queue.again();
    assert_eq!(queue.is_over(one, 850), [needs_one, in_turn]);
    assert_eq!(queue.row(one).state, RowState::Dropped);
    assert_eq!(queue.waiting(), [other, needs_one, in_turn]);
    assert_eq!(queue.row(needs_one).why, None);
    assert_eq!(queue.is(needs_both), waits(&[two]));
    // It is a conflict for its own reason, and stands by itself now.
    assert_eq!(queue.is(own), aside(&[]));
    // All of them moved, in the order they had: the log can still let go of the rest.
    let places = [needs_one, needs_both, in_turn, own, after_both].map(|id| queue.row(id).position);
    assert!(places.is_sorted(), "{places:?}");
    assert!(queue.row(other).position < places[0]);
    assert_eq!(queue.is_over(two, 851), [needs_both, after_both]);
    assert_eq!(
        queue.waiting(),
        [other, needs_one, in_turn, needs_both, after_both]
    );
    assert!(queue.is_over(two, 851).is_empty(), "once is enough");
}

/// `mine` and `theirs`, and `mine` on what was dropped.
#[test]
fn a_person_keeps_a_change_or_goes_on_without_it() {
    let queue = Queue::new();
    let one = queue.add("m/one", &[], vec![]);
    let two = queue.add("m/two", &[], vec![]);
    let (of_one, of_two) = (queue.made("m/one"), queue.made("m/two"));
    let needs_one = queue.add("m/needs one", &[of_one], vec![]);
    let by_itself = queue.add("m/by itself", &[of_one], vec![]);
    let needs_both = queue.add("m/needs both", &[of_one, of_two], vec![]);
    let own = queue.add("m/own", &[of_one], vec![]);
    let other = queue.add("m/other", &[], vec![]);
    for id in [own, one, two] {
        queue.set_aside(id, Why::Changed);
    }
    let dropped = |id| {
        let row = queue.row(id);
        (row.state == RowState::Dropped, row.dropped_with)
    };
    let conflicts = || queue.machine.how_many_wait().unwrap().conflicts;
    let leave_out = |id| queue.machine.leave_out(id, 9).unwrap();
    assert_eq!(conflicts(), 2);
    assert_eq!(leave_out(by_itself), 1);
    assert_eq!(dropped(by_itself), (true, vec![by_itself]));
    assert_eq!(leave_out(one), 4, "three wait for it");
    assert_eq!(leave_out(one), 0, "it is done");
    assert_eq!(dropped(needs_both), (true, vec![one]));
    assert_eq!(dropped(by_itself), (true, vec![one, by_itself]));
    assert_eq!(conflicts(), 1);
    assert_eq!(leave_out(two), 1);
    assert_eq!(dropped(needs_both), (true, vec![one, two]));
    assert_eq!(conflicts(), 0);
    // What it was dropped for is still known, and so is what it asks.
    assert_eq!(queue.row(own).why, Some(Why::Changed));
    assert!(queue.row(own).input.is_some());
    assert_eq!(queue.waiting(), [other]);

    // What a person dropped by itself stays dropped, and so does what needs another one.
    let queue = queue.again();
    let keep = |id| queue.machine.keep(id, 860);
    assert!(keep(needs_one).is_err(), "it needs one that is not there");
    assert_eq!(keep(one).unwrap(), [one, needs_one]);
    assert_eq!(queue.waiting(), [other, one, needs_one]);
    assert_eq!(queue.is(own), aside(&[]));
    let state = |id| (queue.row(id).state, queue.row(id).dropped_with);
    assert_eq!(state(by_itself), (RowState::Dropped, vec![by_itself]));
    assert_eq!(state(needs_both), (RowState::Dropped, vec![two]));
    // The person had the budget of today in front of them, and was asked about that one alone.
    let based_on = |id| queue.row(id).did.based_on;
    assert_eq!((based_on(one), based_on(needs_one)), (860, 849));
    assert_eq!(keep(two).unwrap(), [two, needs_both]);
    assert_eq!(keep(by_itself).unwrap(), [by_itself]);
    assert!(keep(by_itself).is_err(), "it is queued");
    assert_eq!(state(needs_both), (RowState::Queued, vec![]));
}

/// R29: the `offline.db` that is served while the queue is sent still shows what was set aside.
#[test]
fn a_change_that_is_made_with_what_was_set_aside_waits_for_it() {
    let queue = Queue::new();
    let one = queue.add("m/one", &[], vec![replaces(7)]);
    let gone = queue.add("m/gone", &[], vec![replaces(9)]);
    queue.set_aside(gone, Why::Changed);
    let without = queue.add("m/without", &[], vec![replaces(9)]);
    assert_eq!(queue.is(without), QUEUED, "nobody had it there any more");
    queue.set_aside(one, Why::Changed);
    let shows = |key: &str| Ok(key != "m/gone");
    let made_on = MadeOn {
        shows: &shows,
        uses: &uses,
    };
    let by_number = [queue.made("m/one")];
    let by_number = queue.add_on("m/by number", &by_number, vec![], &made_on);
    let by_record = queue.add_on("m/by record", &[], vec![replaces(7)], &made_on);
    let in_turn = queue.add_on("m/in turn", &[queue.made("m/by number")], vec![], &made_on);
    let other = queue.add_on("m/other", &[], vec![replaces(9)], &made_on);
    assert_eq!(queue.is(by_number), waits(&[one]));
    assert_eq!(queue.is(by_record), waits(&[one]));
    assert_eq!(queue.is(in_turn), waits(&[by_number]));
    assert_eq!(queue.is(other), QUEUED);
    // R25: whoever made them had it in front of them, and whoever made that one before had not.
    queue.machine.keep(one, 860).unwrap();
    let was_with = |id, other| queue.row(id).was_made_with(&queue.row(other));
    for id in [by_number, by_record, other] {
        assert!(was_with(id, one), "{id}");
    }
    queue.machine.keep(gone, 860).unwrap();
    for id in [without, by_number, other] {
        assert!(!was_with(id, gone), "{id}");
    }
}

/// R25: which changes of this machine whoever made another one had in front of them, whatever became of
/// either since. It is the same after a start, in another data format, and for each `offline.db`.
#[test]
fn a_change_knows_which_others_were_there_when_it_was_made() {
    let queue = Queue::new();
    let one = queue.add("m/one", &[], vec![replaces(7)]);
    let with = queue.add("m/with", &[], vec![replaces(7)]);
    queue.set_aside(one, Why::Changed);
    let without = queue.add("m/without", &[], vec![]);
    let later = queue.add("m/later", &[], vec![]);
    let was_with = |queue: &Queue, id, other| queue.row(id).was_made_with(&queue.row(other));
    assert!(was_with(&queue, later, without));
    assert!(!was_with(&queue, without, later), "it did not exist");

    // Another machine sent it. It is in the budget here since then.
    assert_eq!(queue.is_over(one, 850), [with]);
    let bring = |asks: &Asks| {
        Some(Asks {
            format: 2,
            ..asks.clone()
        })
    };
    let told = Told {
        unreadable: "{}",
        readable_again: "{}",
    };
    queue.machine.bring_to(2, told, bring, &uses).unwrap();
    let queue = queue.again();
    let next = Numbers {
        version: FIRST.version + 1,
        ..queue.machine.next_numbers().unwrap()
    };
    let machine = &queue.machine;
    machine
        .give_to_a_file(FIRST.version, 850, &[], next)
        .unwrap();
    assert!(
        was_with(&queue, with, one),
        "it was there when that was made"
    );
    assert!(!was_with(&queue, without, one));
    assert!(!was_with(&queue, with, without), "that was made later");
    // One that is made now has all of them.
    let now = queue.add("m/now", &[], vec![]);
    for id in [one, with, without, later] {
        assert!(was_with(&queue, now, id), "{id}");
    }

    // Whoever keeps a change has everything in front of them that is there then.
    queue.set_aside(with, Why::Changed);
    let meanwhile = queue.add("m/meanwhile", &[], vec![]);
    assert!(!was_with(&queue, with, meanwhile));
    queue.machine.keep(with, 860).unwrap();
    assert!(was_with(&queue, with, meanwhile));
    let after = queue.add("m/after", &[], vec![]);
    assert!(!was_with(&queue, with, after));
}

/// R25: what an earlier version of Kanz wrote had no such places. What was before it was there, and what was
/// set aside is as if it had gone at once.
#[test]
fn the_rows_of_an_earlier_version_get_their_places() {
    let queue = Queue::new();
    let [one, aside, dropped, after] =
        ["m/one", "m/aside", "m/dropped", "m/after"].map(|key| queue.add(key, &[], vec![]));
    let Queue {
        folder, machine, ..
    } = queue;
    drop(machine);
    let sql = Connection::open(folder.path().join(MACHINE_FILE)).unwrap();
    sql.execute_batch(
        "UPDATE queue SET state = 'conflict', why = 'changed' WHERE key = 'm/aside';
         UPDATE queue SET state = 'dropped' WHERE key = 'm/dropped';
         DROP INDEX queue_depending;
         ALTER TABLE queue DROP COLUMN seen;
         ALTER TABLE queue DROP COLUMN until;
         ALTER TABLE queue DROP COLUMN dropped_with;
         ALTER TABLE numbers DROP COLUMN since;
         ALTER TABLE queue DROP COLUMN for_its_format;
         ALTER TABLE queue DROP COLUMN was_sent;
         ALTER TABLE machine DROP COLUMN main_name;
         ALTER TABLE machine DROP COLUMN old_name;
         ALTER TABLE machine DROP COLUMN heard;
         ALTER TABLE queue DROP COLUMN knew;
         PRAGMA user_version = 3;",
    )
    .unwrap();
    drop(sql);
    let machine = open_here(&folder.path().join("kanz.db"), WHEN).unwrap().0;
    let was_with = |id: Id, other: Id| {
        let row = |id| machine.queued(id).unwrap().unwrap();
        row(id).was_made_with(&row(other))
    };
    assert!(was_with(after, one) && was_with(aside, one));
    assert!(!was_with(one, after));
    // Each comes into the budget again, which whoever made the last one never saw.
    machine.keep(aside, 860).unwrap();
    machine.keep(dropped, 860).unwrap();
    assert!(!was_with(after, aside) && !was_with(after, dropped));
    assert!(was_with(dropped, aside));
}

/// R28.
#[test]
fn a_new_category_can_count_as_one_of_somebody_else() {
    let queue = Queue::new();
    let sports = queue.add("m/sports", &[], vec![]);
    let number = queue.made("m/sports");
    let uses_it = queue.add("m/uses it", &[number], vec![assigns(number, Does::Adds)]);
    queue.set_aside(sports, Why::Refused);
    assert_eq!(queue.machine.real(number).unwrap(), None);
    let there = (Entity::Category, 57);
    let queued = queue.machine.counts_as(sports, there, 851, 9).unwrap();
    assert_eq!(queued, [uses_it]);
    assert_eq!(queue.waiting(), [uses_it]);
    let row = queue.row(sports);
    assert_eq!(
        (row.state, row.version, row.input),
        (RowState::Saved, None, None)
    );
    let real = Real {
        number: 57,
        since: 851,
        is_of_another: true,
    };
    let queue = queue.again();
    assert_eq!(queue.machine.real(number).unwrap(), Some(real));
    // R29: by the same record, whatever it is called.
    let sets_it = queue.add("m/sets it", &[], vec![assigns(57, Does::Replaces)]);
    queue.set_aside(uses_it, Why::Refused);
    assert_eq!(queue.is(sets_it), waits(&[uses_it]));

    // Somebody sent the very change after all. Then it is that one.
    let budget = queue.budget(860);
    budget
        .execute(
            "INSERT INTO application_rows VALUES (860, 0, 'category', NULL, ?1)",
            [r#"{"id":58,"group":1,"name":"Sports","position":1,"hidden":false,"pinned":null,"note":""}"#],
        )
        .unwrap();
    let over = queue.machine.is_over(&budget, "m/sports", 860, 9).unwrap();
    assert_eq!(over, Some(vec![]));
    let real = Real {
        number: 58,
        since: 860,
        is_of_another: false,
    };
    assert_eq!(queue.machine.real(number).unwrap(), Some(real));
}

/// R29, R38: what depends on a change that no version could bring along waits for it too.
#[test]
fn what_needs_a_change_that_cannot_be_read_waits_for_it() {
    let queue = Queue::new();
    let lost = queue.add("m/lost", &[], vec![replaces(7)]);
    let number = queue.made("m/lost");
    let uses_it = queue.add("m/uses it", &[number], vec![]);
    let shares = queue.add("m/shares", &[], vec![replaces(7)]);
    let own = queue.add("m/own", &[number], vec![replaces(8)]);
    let other = queue.add("m/other", &[], vec![]);
    queue.set_aside(own, Why::Changed);
    let told = Told {
        unreadable: r#"{"message":"unreadable"}"#,
        readable_again: r#"{"message":"again"}"#,
    };
    let to = |format, cannot: Option<Id>| {
        let cannot = cannot.map(|id| queue.row(id).input.unwrap());
        let bring = |asks: &Asks| {
            let can = Some(&asks.input) != cannot.as_ref();
            can.then(|| Asks {
                format,
                ..asks.clone()
            })
        };
        queue.machine.bring_to(format, told, bring, &uses).unwrap();
    };
    to(2, Some(lost));
    let unreadable = |waits_for| (RowState::Conflict, Some(Why::Unreadable), waits_for);
    assert_eq!(queue.is(lost), unreadable(vec![]));
    assert_eq!(queue.is(uses_it), waits(&[lost]));
    assert_eq!(queue.is(shares), waits(&[lost]));
    assert_eq!(queue.is(own), aside(&[lost]));
    assert_eq!(queue.waiting(), [other]);

    // One that waited cannot be read either. It has a reason of its own from then on.
    to(3, Some(uses_it));
    assert_eq!(queue.is(uses_it), unreadable(vec![lost]));
    let refused = |waits_for| (RowState::Conflict, Some(Why::Refused), waits_for);
    assert_eq!(queue.is(lost), refused(vec![]));
    to(4, None);
    assert_eq!(queue.is(uses_it), refused(vec![lost]));
    assert_eq!(queue.machine.keep(lost, 860).unwrap(), [lost, shares]);
    assert_eq!(queue.waiting(), [other, lost, shares]);
}

/// A change of the random test: how many before it that it uses the number of, and what it touches.
type Random = (Vec<usize>, Vec<(Id, bool)>);

fn random() -> impl Strategy<Value = (Vec<Random>, Vec<usize>)> {
    let touches = prop::collection::vec((1..5_i64, any::<bool>()), 0..3);
    let change = (prop::collection::vec(1..5_usize, 0..2), touches);
    let changes = prop::collection::vec(change, 2..9);
    changes.prop_flat_map(|changes| {
        let all = (0..changes.len()).collect::<Vec<_>>();
        let most = all.len().min(4);
        let aside = prop::sample::subsequence(all, 1..=most).prop_shuffle();
        (Just(changes), aside)
    })
}

/// What is to be true of the queue whatever happened, by the letter of R29.
fn holds(rows: &BTreeMap<Id, QueueRow>) {
    for row in rows.values() {
        for one in &row.waits_for {
            let other = &rows[one];
            assert!(!other.state.waits(), "{row:?} waits for what is there");
            assert!(other.position < row.position, "{row:?} is before {other:?}");
            // Nobody could find it in the list.
            let is_lost = row.state == RowState::Conflict && other.state == RowState::Dropped;
            assert!(!is_lost, "{row:?} waits for what was dropped");
        }
        assert!(row.waits_for.is_sorted());
        assert!(!row.only_waits() || !row.waits_for.is_empty(), "{row:?}");
        assert!(!row.state.waits() || row.waits_for.is_empty(), "{row:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    /// R29: which of two changes is set aside first is by chance. What waits for what is the same after it.
    #[test]
    fn the_order_in_which_changes_are_set_aside_says_nothing((changes, order) in random()) {
        let rows = |queue: &Queue| -> BTreeMap<Id, QueueRow> {
            let ids = (1..).take(changes.len());
            ids.map(|id| (id, queue.row(id))).collect()
        };
        let one = Queue::new();
        for (at, (uses, touches)) in changes.iter().enumerate() {
            let uses = uses.iter().filter_map(|back| at.checked_sub(*back));
            let uses: Vec<_> = uses.map(|one_before| one.made(&format!("m/{one_before}"))).collect();
            let touches = touches.iter().map(|&(id, replaces)| {
                old(id, if replaces { Does::Replaces } else { Does::Adds })
            });
            one.add(&format!("m/{at}"), &uses, touches.collect());
        }
        let other = one.copy();
        let ids: Vec<_> = order.iter().map(|at| Id::try_from(at + 1).unwrap()).collect();
        let set_aside = |queue: &Queue, id: Id| {
            queue.set_aside(id, Why::Changed);
            holds(&rows(queue));
        };
        ids.iter().for_each(|id| set_aside(&one, *id));
        ids.iter().rev().for_each(|id| set_aside(&other, *id));
        let (first, second) = (rows(&one), rows(&other));
        for (id, row) in &first {
            let now = |row: &QueueRow| (row.state, row.why, row.waits_for.clone(), row.position);
            prop_assert_eq!(now(row), now(&second[id]), "{}", id);
        }
        // Then the person keeps some and drops the others, and all of them come to an end.
        for (at, id) in ids.into_iter().enumerate() {
            if at % 2 == 0 {
                one.machine.leave_out(id, 9).unwrap();
            } else if one.row(id).waits_for.is_empty() {
                one.machine.keep(id, 860).unwrap();
            }
            holds(&rows(&one));
        }
        loop {
            let found = one.machine.aside().unwrap();
            let Some(next) = found.iter().find(|row| row.waits_for.is_empty()) else {
                prop_assert_eq!(found.len(), 0, "nobody can settle these");
                break;
            };
            one.machine.keep(next.id, 860).unwrap();
            holds(&rows(&one));
        }
    }
}

/// R14, R29: the file says for a moment longer that a change is `sent` which the budget has. It is not looked
/// at with those that can still be made, and it does not go with one that is set aside.
#[test]
fn a_change_that_the_budget_has_is_not_set_aside_with_another() {
    let queue = Queue::new();
    let goes = queue.add("m/goes", &[], vec![replaces(7)]);
    let made = Queued {
        key: "m/made".into(),
        format: 1,
        operation: "test".into(),
        input: "m/made".into(),
        request: "test".into(),
        reason: None,
        made_at: 1_797_325_918,
        made_on: "2026-12-15".parse().unwrap(),
        door: "app".into(),
        connection: None,
        did: Did {
            based_on: 849,
            did: "Did something".into(),
            effect: "{}".into(),
            touches: vec![replaces(7)],
        },
    };
    let made = queue.machine.queue_as_sent(&made).unwrap();
    assert!(queue.machine.is_over_soon("m/made", 850, 9).unwrap());
    let state = |id: Id| -> String {
        let says = "SELECT state FROM queue WHERE id = ?1";
        queue.sql().query_row(says, [id], |row| row.get(0)).unwrap()
    };
    assert_eq!(state(made), "sent", "in the file");
    let ids = |rows: Vec<QueueRow>| -> Vec<Id> { rows.iter().map(|row| row.id).collect() };
    let can_be_made = queue.machine.not_over().unwrap();
    assert_eq!(ids(can_be_made), [goes]);
    let kept = queue.machine.kept_without_a_version(0).unwrap();
    assert_eq!(ids(kept), [goes]);

    queue.set_aside(goes, Why::Changed);
    assert_eq!(state(made), "saved", "in the file");
    assert_eq!(ids(queue.machine.aside().unwrap()), [goes]);
    let queue = queue.again();
    assert_eq!(queue.is(goes), aside(&[]));
    assert_eq!(queue.is(made), (RowState::Saved, None, Vec::new()));
    let counted = Waiting {
        queued: 0,
        conflicts: 1,
    };
    assert_eq!(queue.machine.how_many_wait().unwrap(), counted);
}
