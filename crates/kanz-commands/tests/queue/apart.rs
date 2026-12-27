//! Two histories of one budget that went apart: an old main server that comes back, and a backup that was
//! restored (R44 and R45 in `docs/architecture/sync.md`). `kanz-sync` brings the file. Here the test does.

use std::sync::Arc;

use jiff::tz::TimeZone;
use kanz_commands::conflicts::{Conflict, Keep, Reason};
use kanz_commands::{Clock, Commands, TheInputs, restore};
use kanz_core::Id;
use kanz_ops::Code;
use kanz_store::{Follows, MainServer, Replacement, RowState, Why, copy_file, new_file};
use serde_json::{Value, json};

use crate::conflicts::title;
use crate::settle::did;
use crate::{NOW, Two, log, open};

const WHEN: &str = "2026-12-15-1";

impl Two {
    /// It goes on alone, as a main server that nobody follows. The other one is a main server too.
    fn goes_its_own_way(&self) {
        self.here().leave_main("Disconnected").unwrap();
    }

    /// Lets go of the budget, so that another file can take its place.
    fn closes(&mut self) -> kanz_commands::Closed {
        let here = Arc::into_inner(self.here.take().unwrap()).unwrap();
        let here = match here.is_offline() {
            true => Arc::into_inner(here.leave_offline()).unwrap(),
            false => here,
        };
        here.close()
    }

    fn makes_if(&self, is_so: bool, name: &str, input: Value) {
        if is_so {
            self.makes(name, input);
        }
    }

    /// It gets the whole budget of the other one, and is a copy of that from then on.
    fn comes_back(&mut self) {
        let failed = self.tries_to_come_back();
        assert!(failed.is_none(), "{failed:?}");
        assert_eq!(self.here().budget().version, self.there.budget().version);
    }

    /// The same, with the reason why it could not.
    fn tries_to_come_back(&mut self) -> Option<kanz_ops::Problem> {
        let there = self.there.holds().unwrap();
        let closed = self.closes();
        copy_file(self.there.path(), &new_file(&self.path)).unwrap();
        let follows = Follows {
            main: MainServer {
                address: "http://100.64.0.10:4765".to_owned(),
                token: "the token of the device".to_owned(),
            },
            last: there.last,
        };
        let by = Replacement {
            identity: &there.standing.budget.unwrap(),
            replaced: there.standing.replaced,
            apart: Some(&TheInputs),
            here: Some(&closed.place),
            follows: Some(&follows),
            queue: None,
            at: NOW,
            did: "Connected",
        };
        let done = closed.machine().replace(&self.path, &by, WHEN);
        let opened = closed.open().map_err(|failed| failed.problem).unwrap();
        self.here = Some(Arc::new(opened));
        done.err().map(kanz_commands::problem)
    }

    /// A file of the same budget with a change that this machine never had.
    fn another_file(&self) -> std::path::PathBuf {
        let folder = self.path.with_file_name("elsewhere");
        std::fs::create_dir(&folder).unwrap();
        let another = folder.join("kanz.db");
        copy_file(self.here().path(), &another).unwrap();
        let commands = open(&another, self.limits);
        let not_mine = spends("Not mine", 9);
        (commands.call("add_transaction", not_mine, kanz_commands::Caller::OWNER)).unwrap();
        drop(commands.close());
        another
    }

    /// The main server goes back to the backup that `backs_up` made.
    fn restores(&mut self, backup: &std::path::Path) {
        let clock = Clock::fixed(TimeZone::UTC, NOW);
        let path = self.there.path().to_owned();
        // Another one has to be there while the file of this one is replaced.
        let elsewhere = tempfile::tempdir().unwrap();
        let other = open(&elsewhere.path().join("kanz.db"), self.limits);
        drop(std::mem::replace(&mut self.there, other));
        restore(&path, backup, clock.now()).unwrap();
        self.there = open(&path, self.limits);
    }

    fn backs_up(&self) -> std::path::PathBuf {
        let backup = self.there.path().with_file_name("backup.db");
        copy_file(self.there.path(), &backup).unwrap();
        backup
    }

    /// Each conflict by what it did, the oldest first.
    fn listed(&self) -> Vec<String> {
        let mut all = self.list();
        all.sort_by_key(|one| self.row(one.conflict).position);
        all.into_iter().map(|one| one.mine.did).collect()
    }

    fn about(&self, sentence: &str) -> Conflict {
        let mut all = self.list().into_iter();
        let one = all.find(|one| one.mine.did.contains(sentence));
        one.unwrap_or_else(|| panic!("no “{sentence}” in {:?}", self.listed()))
    }
}

fn spends(title: &str, amount: i64) -> Value {
    json!({"title": title, "amount": amount, "category": "Groceries", "account": "Cash"})
}

fn made(answer: &Value) -> Id {
    answer["record"].as_i64().expect("it made a record")
}

/// The title of a transaction, by its number.
fn named(of: &Commands, transaction: Id) -> String {
    let found = kanz_store::transaction(of.store().connection(), transaction);
    found.unwrap().map_or_else(String::new, |found| found.title)
}

/// Each change that only the old main server had is in the list with what it needs, and both choices do what
/// they say. The numbers that both gave to different things are never mixed up.
#[test]
fn what_only_the_old_main_server_had_is_kept_for_a_person() {
    let mut two = Two::new();
    let taxi = two.transaction("Taxi");
    two.goes_its_own_way();
    let bread = made(&two.makes("add_transaction", spends("Bread", 5)));
    two.makes("edit_transaction", title(bread, "Rye bread"));
    two.makes("edit_transaction", title(taxi, "Cab"));
    two.makes("set_note", json!({"text": "A quiet month"}));
    // The other one gives the same number to something else.
    let shoes = made(&two.there("add_transaction", spends("Shoes", 60)));
    assert_eq!(bread, shoes, "or this test is about nothing");
    let before = two.there.budget();

    two.comes_back();
    assert_eq!(two.waits().queued, 0);
    let [add, cab, note] = [two.about("Bread"), two.about("Cab"), two.about("note")];
    assert_eq!(two.list().len(), 3, "{:?}", two.listed());
    for one in [&add, &cab, &note] {
        assert_eq!(one.why, Reason::OnlyHere);
        assert_eq!(one.message, "The budget does not have this change.");
        assert_eq!(one.choices, [Keep::Mine, Keep::Theirs]);
        assert!(one.mine.here && one.theirs.is_empty(), "{one:?}");
    }
    let [edit] = &add.with[..] else {
        panic!("{:?}", add.with)
    };
    assert_eq!(
        edit.then,
        "It comes into this list after you keep mine, and is dropped with theirs.".replace(
            "It comes",
            "It has a reason of its own to wait: The budget does not have this change. It comes"
        )
    );

    let (rye, mine) = (edit.conflict, two.keeps_mine(add.conflict));
    assert_eq!(mine.changes.len(), 1);
    two.keeps_mine(rye);
    two.keeps_theirs(cab.conflict);
    two.keeps_mine(note.conflict);
    assert_eq!(two.list(), []);
    assert_eq!(named(&two.there, shoes), "Shoes");
    let kept = two.transaction("Rye bread");
    assert!(kept > shoes);
    assert_eq!(two.transaction("Taxi"), taxi);
    assert_eq!(two.there.budget().version, before.version + 3);
    two.are_the_same();
}

/// A new group with a category and money in it, and the undo of something: what needs another one waits for it.
#[test]
fn what_needs_another_one_comes_with_it() {
    let mut two = Two::new();
    two.goes_its_own_way();
    let add = json!({"action": "add", "what": "category", "name": "Sports", "group": "Everyday"});
    two.makes("manage_setup", add);
    two.makes("assign", json!({"category": "Sports", "amount": 40}));
    two.makes(
        "add_transaction",
        json!({
            "title": "Racket", "amount": 30, "category": "Sports", "account": "Cash"
        }),
    );
    let fuel = two.makes("assign", json!({"category": "Fuel", "add": 5}));
    two.makes("undo", json!({"change": fuel["change"]}));
    // The numbers of the other one are of something else.
    for name in ["One", "Two", "Three"] {
        two.there("add_transaction", spends(name, 1));
    }
    let add = json!({"action": "add", "what": "category", "name": "Painting", "group": "Everyday"});
    two.there("manage_setup", add);

    two.comes_back();
    let (sports, fuel) = (two.about("Sports"), two.about("Fuel"));
    assert_eq!(two.list().len(), 2, "{:?}", two.listed());
    assert_eq!((sports.with.len(), fuel.with.len()), (2, 1));
    two.keeps_mine(sports.conflict);
    for one in &sports.with {
        two.keeps_mine(one.conflict);
    }
    assert_eq!(two.assigned("Sports"), 40_000);
    assert_eq!(two.assigned("Painting"), 0);
    let before = two.assigned("Fuel");
    two.keeps_mine(fuel.conflict);
    two.keeps_mine(fuel.with[0].conflict);
    assert_eq!(two.assigned("Fuel"), before);
    assert_eq!(two.list(), []);
    two.are_the_same();
}

/// Nobody keeps mine over something they did not see.
#[test]
fn what_both_changed_shows_both_sides() {
    let mut two = Two::new();
    let taxi = two.transaction("Taxi");
    two.goes_its_own_way();
    two.makes("edit_transaction", title(taxi, "Cab"));
    two.there("edit_transaction", title(taxi, "Minicab"));
    two.comes_back();
    let one = two.about("Cab");
    let both = "The budget does not have this change, and the same thing was changed there too.";
    assert_eq!((one.why, &*one.message), (Reason::OnlyHere, both));
    assert_eq!(one.theirs.len(), 1);
    assert!(did(&one.theirs)[0].contains("Minicab"), "{one:?}");
    // Somebody was quicker than the person who looks at it.
    let version = two.here().list_conflicts().unwrap().version;
    two.there("edit_transaction", title(taxi, "Tuk-tuk"));
    two.bring();
    let refused = two.settles(one.conflict, Keep::Mine, Some(version));
    assert_eq!(refused.unwrap_err().code, Code::Stale);
    two.keeps_mine(one.conflict);
    assert_eq!(named(&two.there, taxi), "Cab");
    two.are_the_same();
}

/// R7, R14: the answer was lost with the old main server, and the one that took its place made the change
/// itself. Nobody is asked about it, and what came after it at the old one finds its record.
#[test]
fn a_change_that_both_have_is_not_asked_about() {
    let mut two = Two::new();
    two.there("add_transaction", spends("Before", 1));
    two.bring();
    let asked = two.asks("add_transaction", spends("Bread", 5));
    let id = two.queued(&asked);
    two.send(id, None).unwrap().unwrap();
    let bread = two.transaction("Bread");
    // The one there is lost with its answer. This one was asked for more before it went on alone.
    two.there("edit_transaction", title(bread, "Rye bread"));
    two.goes_its_own_way();
    assert_eq!(two.row(id).state, RowState::Saved);

    // And now the other way round: the old one becomes a copy of this one.
    let [new, old] = [two.path.clone(), two.there.path().to_owned()];
    let elsewhere = tempfile::tempdir().unwrap();
    let other = open(&elsewhere.path().join("kanz.db"), two.limits);
    drop(std::mem::replace(&mut two.there, other));
    drop(two.here.take());
    two.there = open(&new, two.limits);
    two.path = old;
    two.here = Some(Arc::new(open(&two.path, two.limits)));
    two.there("add_transaction", spends("Shoes", 60));
    two.comes_back();
    let one = two.about("Rye bread");
    assert_eq!(two.list().len(), 1, "{:?}", two.listed());
    two.there.add_device("Again", &"1".repeat(64)).unwrap();
    two.keeps_mine(one.conflict);
    assert_eq!(two.times(&one.mine.did), 1);
    let found = two.there("find_transactions", json!({"text": "bread", "limit": 9}));
    assert_eq!(found["transactions"].as_array().unwrap().len(), 1);
    two.are_the_same();
}

/// R44: what a copy had in its queue names nothing from after the backup, so it is sent as ever. What does
/// waits for that, and nothing is made on another record.
#[test]
fn what_waits_while_a_backup_is_restored_is_sent() {
    let mut two = Two::new();
    let taxi = two.transaction("Taxi");
    let backup = two.backs_up();
    let bread = made(&two.there("add_transaction", spends("Bread", 5)));
    two.bring();
    two.away();
    let cab = two.adds("edit_transaction", title(taxi, "Cab"));
    let more = two.adds("assign", json!({"category": "Fuel", "add": 7}));
    let rye = two.adds("edit_transaction", title(bread, "Rye bread"));
    two.back();
    two.restores(&backup);
    let shoes = made(&two.there("add_transaction", spends("Shoes", 60)));
    assert_eq!(bread, shoes);

    two.comes_back();
    assert_eq!(two.waits().queued, 2);
    assert_eq!(two.row(rye).state, RowState::Conflict);
    let before = two.assigned("Fuel").as_i64().unwrap();
    two.sends_all();
    for id in [cab, more] {
        assert_eq!(two.row(id).state, RowState::Saved);
    }
    assert_eq!(named(&two.there, taxi), "Cab");
    assert_eq!(two.assigned("Fuel"), before + 7000);

    let one = two.about("Bread");
    assert!(!one.mine.here, "it was made at the main server");
    assert_eq!(one.with.len(), 1);
    assert_eq!(
        one.with[0].then,
        "It is made with mine, and dropped with theirs."
    );
    two.keeps_mine(one.conflict);
    assert_eq!(two.row(rye).state, RowState::Saved);
    assert_eq!(named(&two.there, shoes), "Shoes");
    assert!(two.transaction("Rye bread") > shoes);
    assert_eq!(two.list(), []);
    two.are_the_same();
}

/// R14, R25: another machine brought the change back first. Whoever made a later one here had it in front of them,
/// and is not asked. What that machine put it over is something that nobody here has seen.
#[test]
fn what_another_machine_brought_back_first_was_known_here() {
    for is_put_over_another in [false, true] {
        let mut two = Two::new();
        let taxi = two.transaction("Taxi");
        let backup = two.backs_up();
        let cab = two.done("edit_transaction", title(taxi, "Cab"));
        assert_eq!(cab["queued"], Value::Null);
        two.away();
        let own = two.adds(
            "edit_transaction",
            json!({"transaction": taxi, "amount": 48}),
        );
        let key = two.here().machine().queued(1).unwrap().unwrap().key;
        two.back();
        two.restores(&backup);
        if is_put_over_another {
            two.there("edit_transaction", title(taxi, "Minicab"));
        }
        // The other copy sends it with the key that it has everywhere.
        let mut again = title(taxi, "Cab");
        let version = two.there.budget().version;
        for (field, value) in [
            ("idempotency_key", json!(key)),
            ("based_on", json!(version)),
            ("made_at", json!(NOW)),
            ("made_on", json!("2026-12-15")),
        ] {
            again[field] = value;
        }
        let device = kanz_commands::Caller {
            door: kanz_commands::Door::App,
            who: kanz_commands::Who::Device(crate::LAPTOP),
        };
        two.there.call("edit_transaction", again, device).unwrap();
        two.comes_back();
        two.sends_all();
        if is_put_over_another {
            assert_eq!(two.is(own), (RowState::Conflict, Some(Why::Changed)));
            let [one] = <[Conflict; 1]>::try_from(two.list()).unwrap();
            assert_eq!(did(&one.theirs).len(), 1, "{one:?}");
            assert!(did(&one.theirs)[0].contains("Minicab"), "{one:?}");
        } else {
            assert_eq!(two.row(own).state, RowState::Saved, "{:?}", two.list());
        }
    }
}

/// R45: the machine that restores it says nothing of what is gone, and that never comes back by itself.
#[test]
fn a_restored_backup_brings_nothing_back_by_itself() {
    let mut two = Two::new();
    let backup = two.path.with_file_name("backup.db");
    copy_file(&two.path, &backup).unwrap();
    let saved = json!({"category": "Fuel", "add": 7, "idempotency_key": "mine"});
    two.done("assign", saved.clone());
    let name = two.here().holds().unwrap().standing.name;
    let key = format!("{name}/mine");
    let id = two.here().machine().queued_as(&key).unwrap().unwrap().id;
    two.goes_its_own_way();
    two.makes("assign", json!({"category": "Fuel", "add": 3}));
    let limits = two.limits;
    drop(two.here.take());
    let now = Clock::fixed(TimeZone::UTC, NOW).now();
    restore(&two.path, &backup, now).unwrap();
    for _ in 0..2 {
        two.here = Some(Arc::new(open(&two.path, limits)));
        assert_eq!(two.list(), []);
        let row = two.row(id);
        assert_eq!((row.state, row.version), (RowState::Dropped, None));
        // R13: whoever asks again hears what became of it.
        let refused = two
            .here()
            .call("assign", saved.clone(), kanz_commands::Caller::OWNER);
        let refused = refused.unwrap_err();
        assert_eq!(
            refused.message,
            "This change was made, and the budget that is here now does not have it."
        );
        assert_eq!(
            refused.next.as_deref(),
            Some("Make it again with another key.")
        );
        drop(two.here.take());
    }
    two.here = Some(Arc::new(open(&two.path, limits)));
}

/// A conflict names a transaction that the backup does not have, and the next one gets its number. The file
/// from before may be readable or not.
#[test]
fn mine_never_changes_another_transaction_after_a_backup() {
    for is_damaged in [false, true] {
        let mut two = Two::new();
        let backup = two.path.with_file_name("backup.db");
        copy_file(&two.path, &backup).unwrap();
        let bread = made(&two.there("add_transaction", spends("Bread", 5)));
        two.bring();
        two.away();
        let rye = two.adds("edit_transaction", title(bread, "Rye bread"));
        two.there("edit_transaction", title(bread, "White bread"));
        two.sends_all();
        two.back();
        assert_eq!(two.row(rye).why, Some(Why::Changed));
        two.goes_its_own_way();
        let limits = two.limits;
        drop(two.here.take());
        if is_damaged {
            std::fs::write(&two.path, "What the disk made of it").unwrap();
        }
        let now = Clock::fixed(TimeZone::UTC, NOW).now();
        restore(&two.path, &backup, now).unwrap();
        two.here = Some(Arc::new(open(&two.path, limits)));
        let shoes = made(&two.makes("add_transaction", spends("Shoes", 60)));
        assert_eq!(bread, shoes);
        let [one] = <[Conflict; 1]>::try_from(two.list()).unwrap();
        assert_eq!((one.conflict, one.why), (rye, Reason::Unreadable));
        assert_eq!(one.choices, [Keep::Theirs]);
        assert!(two.settles(rye, Keep::Mine, None).is_err());
        assert_eq!(named(two.here(), shoes), "Shoes");
        two.keeps_theirs(rye);
        assert!(two.settles(rye, Keep::Mine, None).is_err());
        assert_eq!(named(two.here(), shoes), "Shoes");
    }
}

/// `kanz.db` is lost here, and the main server went back to a backup meanwhile. Nobody can say what a real
/// number stood for.
#[test]
fn without_a_file_only_what_was_made_here_is_known() {
    let mut two = Two::new();
    let backup = two.backs_up();
    two.done("assign", json!({"category": "Fuel", "add": 7}));
    let saved = two.here().machine().queued(1).unwrap().unwrap();
    two.away();
    let add = json!({"action": "add", "what": "group", "name": "Hobbies"});
    let group = two.adds("manage_setup", add);
    let more = two.adds("assign", json!({"category": "Fuel", "add": 5}));
    let add = json!({"action": "add", "what": "category", "name": "Chess", "group": "Hobbies"});
    let chess = two.adds("manage_setup", add);
    two.back();
    two.restores(&backup);
    std::fs::write(&two.path, "What the disk made of it").unwrap();
    two.comes_back();

    // It was in the budget, and nobody has it any more.
    assert_eq!(
        two.is(saved.id),
        (RowState::Conflict, Some(Why::Unreadable))
    );
    assert_eq!(two.is(more), (RowState::Conflict, Some(Why::Unreadable)));
    let [one, other] = <[Conflict; 2]>::try_from(two.list()).unwrap();
    assert!(one.choices == [Keep::Theirs] && other.choices == [Keep::Theirs]);
    // What cannot be made again can be taken off the list.
    for one in [&one, &other] {
        two.keeps_theirs(one.conflict);
        assert!(two.settles(one.conflict, Keep::Mine, None).is_err());
    }
    assert_eq!(two.list(), []);
    for id in [group, chess] {
        let row = two.row(id);
        assert_eq!((row.state, row.did.based_on), (RowState::Queued, 0));
    }
    two.sends_all();
    assert_eq!(two.assigned("Chess"), 0);
    assert_eq!(two.waits().queued, 0);
    two.are_the_same();
}

/// A main server whose History cannot be read may have changes that nobody else has. Nobody would hear of them, so
/// nothing is done. A copy has nothing of its own in that file.
#[test]
fn a_main_server_that_cannot_say_what_it_has_is_not_replaced() {
    // A main server may have been told already that another one took its place (R41).
    for (is_copy, is_told) in [(false, false), (false, true), (true, false)] {
        let mut two = Two::new();
        if !is_copy {
            two.goes_its_own_way();
        }
        two.makes_if(!is_copy, "assign", json!({"category": "Fuel", "add": 3}));
        two.there("assign", json!({"category": "Fuel", "add": 5}));
        two.there("assign", json!({"category": "Fuel", "add": 6}));
        if is_copy {
            two.bring();
            // The main server went back, so the histories go apart all the same.
            let backup = two.path.with_file_name("sample.db");
            copy_file(&two._seed.path().join("kanz.db"), &backup).unwrap();
            two.restores(&backup);
        }
        let spoils = "UPDATE applications SET kind = 'x' WHERE version = (SELECT max(version) FROM applications)";
        let sql = rusqlite::Connection::open(&two.path).unwrap();
        sql.execute(spoils, []).unwrap();
        drop(sql);
        if is_told {
            let tells = "UPDATE machine SET seen = replaced + 1";
            two.queue_file().execute(tells, []).unwrap();
        }
        let before = two.here().machine().standing().unwrap();
        assert_eq!(before.was_replaced(), is_told);
        let failed = two.tries_to_come_back();
        let after = two.here().machine().standing().unwrap();
        assert_eq!(failed.is_some(), !is_copy, "{failed:?}");
        assert_eq!(before == after, !is_copy);
        let Some(failed) = failed else { continue };
        let says = "The History on this computer cannot be read, and it may have changes that no other computer has.";
        assert!(failed.message.starts_with(says), "{failed}");
        // What it says to do then leads out of it.
        let next = failed.next.unwrap();
        assert!(next.contains("Move `kanz.db`"), "{next}");
        assert!(!next.contains("restore"), "{next}");
        drop(two.here.take());
        for file in ["kanz.db", "kanz.db-wal", "kanz.db-shm"] {
            let file = two.path.with_file_name(file);
            if file.exists() {
                std::fs::rename(&file, file.with_extension("moved")).unwrap();
            }
        }
        two.here = Some(Arc::new(open(&two.path, two.limits)));
        two.comes_back();
        two.are_the_same();
        // As it says, it is not in the list.
        assert_eq!(two.list(), []);
    }
}

/// What the budget did by itself is no change of a person. The other one does the same.
#[test]
fn interest_is_not_in_the_list() {
    let mut two = Two::new();
    two.goes_its_own_way();
    two.makes("assign", json!({"category": "Fuel", "add": 3}));
    let clock = |two: &Two| two.here().clock().set("2027-02-10".parse().unwrap(), 9, 0);
    clock(&two);
    let before = two.here().budget().version;
    two.here().new_day().unwrap();
    assert!(two.here().budget().version > before, "it has interest");
    two.comes_back();
    assert_eq!(two.list().len(), 1, "{:?}", two.listed());
}

/// An undo that takes a later change with it is two applications and one choice.
#[test]
fn an_undo_of_several_is_one_change() {
    let mut two = Two::new();
    let bread = two.there("add_transaction", spends("Bread", 5));
    let edit = title(made(&bread), "Rye bread");
    two.there("edit_transaction", edit);
    two.bring();
    two.goes_its_own_way();
    let undo = json!({"change": bread["change"], "choice": "undo_later"});
    two.makes("undo", undo);
    let gone = log(two.here(), two.there.budget().version);
    assert_eq!(gone.len(), 2);
    two.there("assign", json!({"category": "Fuel", "add": 3}));
    two.comes_back();
    let one = two.about("Bread");
    assert_eq!(two.list().len(), 1);
    two.keeps_mine(one.conflict);
    assert_eq!(two.list(), []);
    let found = two.there("find_transactions", json!({"text": "bread", "limit": 9}));
    assert_eq!(found["transactions"], json!([]));
    two.are_the_same();
}

/// A person chose once. Coming back again asks nothing twice, and forgets nothing.
#[test]
fn a_machine_that_comes_back_twice_keeps_what_was_chosen() {
    let mut two = Two::new();
    two.goes_its_own_way();
    let add = |category: &str, add: i64| json!({"category": category, "add": add});
    for (category, amount) in [("Fuel", 3), ("Groceries", 4), ("Pharmacy", 5)] {
        two.makes("assign", add(category, amount));
    }
    two.there("assign", add("Outings", 1));
    two.comes_back();
    let dropped = two.about("Fuel").conflict;
    let kept = two.about("Groceries").conflict;
    let left = two.about("Pharmacy").conflict;
    two.keeps_theirs(dropped);
    two.keeps_mine(kept);
    two.goes_its_own_way();
    two.makes("assign", add("Vacation", 6));
    two.there("assign", add("Outings", 2));
    two.comes_back();
    assert_eq!(two.row(dropped).state, RowState::Dropped);
    assert_eq!(two.row(kept).state, RowState::Saved);
    let mut all: Vec<_> = two.list().into_iter().map(|one| one.conflict).collect();
    all.sort_unstable();
    assert_eq!(all, [left, two.about("Vacation").conflict]);
    // They can still change their mind.
    let before = two.assigned("Fuel").as_i64().unwrap();
    two.keeps_mine(dropped);
    assert_eq!(two.assigned("Fuel"), before + 3000);
    two.are_the_same();
}

/// How another file comes to the place of `kanz.db`: under its name, and written into it.
#[cfg(debug_assertions)]
const WAYS: [fn(&std::path::Path, &std::path::Path); 2] = [
    |another, path| std::fs::rename(another, path).unwrap(),
    |another, path| {
        std::fs::copy(another, path).unwrap();
    },
];

/// The same while the budget here is about to be replaced: before it is closed, or after that.
#[cfg(debug_assertions)]
fn comes_back_with_another_file(
    two: &mut Two,
    way: fn(&std::path::Path, &std::path::Path),
    is_closed: bool,
) -> Option<kanz_ops::Problem> {
    let (another, path) = (two.another_file(), two.path.clone());
    if !is_closed {
        way(&another, &path);
        return two.tries_to_come_back();
    }
    let happens = std::cell::Cell::new(Some(move || way(&another, &path)));
    kanz_store::at_each_step(Some(Box::new(move |step| {
        if step == "kanz.new.db is ready"
            && let Some(happens) = happens.take()
        {
            happens();
        }
    })));
    let failed = two.tries_to_come_back();
    kanz_store::at_each_step(None);
    failed
}

/// R4: nothing of a file that somebody put there is taken for what only this machine had. An old main server
/// stays one, and the file stays where it is: it may be the one that a person wants.
#[test]
#[cfg(debug_assertions)]
fn another_file_is_not_what_only_the_old_main_server_had() {
    for way in WAYS {
        for is_closed in [false, true] {
            let mut two = Two::new();
            two.goes_its_own_way();
            two.makes("add_transaction", spends("Bread", 5));
            two.there("add_transaction", spends("Shoes", 60));
            let failed = comes_back_with_another_file(&mut two, way, is_closed);
            assert_eq!(failed.unwrap().code, Code::NoBudget, "{is_closed}");
            assert!(!two.here().is_copy());
            assert_eq!(two.list(), []);
            let found = two.here().call(
                "find_transactions",
                json!({"text": "Not mine"}),
                kanz_commands::Caller::OWNER,
            );
            let found = found.unwrap();
            assert_eq!(found["transactions"].as_array().unwrap().len(), 1);
        }
    }
}

/// A copy gets the budget of its main server whatever is there (R4). The file goes to `backups/`.
#[test]
#[cfg(debug_assertions)]
fn another_file_is_not_what_only_a_copy_had() {
    for way in WAYS {
        for is_closed in [false, true] {
            let mut two = Two::new();
            let backup = two.backs_up();
            two.there("add_transaction", spends("Bread", 5));
            two.bring();
            two.restores(&backup);
            two.there("add_transaction", spends("Shoes", 60));
            let failed = comes_back_with_another_file(&mut two, way, is_closed);
            assert!(failed.is_none(), "{failed:?}");
            assert!(two.here().is_copy());
            assert_eq!(two.list(), [], "{is_closed}");
            let kept = std::fs::read_dir(two.path.with_file_name("backups")).unwrap();
            let has_it = |path: &std::path::Path| {
                let sql = kanz_store::open_reader(path).unwrap();
                let says = "SELECT count(*) FROM transactions WHERE title = 'Not mine'";
                sql.query_row(says, [], |row| row.get::<_, i64>(0)).unwrap() == 1
            };
            let mut kept = kept.map(|one| one.unwrap().path());
            assert!(kept.any(|one| one.extension().is_some_and(|end| end == "db") && has_it(&one)));
            two.are_the_same();
        }
    }
}

/// R14: a change that waited is in `kanz.db`, and `queue.db` could not be written after that, so its row says that it
/// waits. It was made once. A backup takes it away, and what an old main server has goes into its list. Nobody makes
/// it again by themselves. What needs it goes with it.
#[test]
fn what_was_made_and_still_says_that_it_waits_is_not_made_again() {
    for is_restored in [true, false] {
        let mut two = Two::new();
        let backup = two.path.with_file_name("backup.db");
        copy_file(&two.path, &backup).unwrap();
        two.away();
        let fuel = two.adds("assign", json!({"category": "Fuel", "add": 7}));
        let add =
            json!({"action": "add", "what": "category", "name": "Sports", "group": "Everyday"});
        let sports = two.adds("manage_setup", add);
        two.back();
        let fails =
            "CREATE TRIGGER fails BEFORE UPDATE OF version ON queue WHEN new.version IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 'the disk fails'); END";
        two.queue_file().execute_batch(fails).unwrap();
        // Both are made by this.
        drop(two.here().take_over(0, "Became the main server"));
        two.queue_file()
            .execute_batch("DROP TRIGGER fails")
            .unwrap();
        let made = |two: &Two, id| {
            let key = two.row(id).key;
            log(two.here(), 0)
                .iter()
                .filter(|one| one.key.as_ref() == Some(&key))
                .count()
        };
        for id in [fuel, sports] {
            assert_eq!(made(&two, id), 1, "or this test is about nothing");
            assert!(two.row(id).state.waits());
        }

        if is_restored {
            let limits = two.limits;
            drop(two.here.take());
            let now = Clock::fixed(TimeZone::UTC, NOW).now();
            restore(&two.path, &backup, now).unwrap();
            two.here = Some(Arc::new(open(&two.path, limits)));
            two.here().make_what_waits().unwrap();
            for id in [fuel, sports] {
                assert_eq!(two.is(id), (RowState::Dropped, None));
                assert_eq!(made(&two, id), 0);
            }
            assert_eq!(two.list(), []);
        } else {
            two.there("assign", json!({"category": "Groceries", "add": 1}));
            two.comes_back();
            assert_eq!(two.waits().queued, 0);
            assert_eq!(two.listed().len(), 2, "{:?}", two.listed());
            assert_eq!(two.is(fuel), (RowState::Conflict, Some(Why::OnlyHere)));
            let before = two.assigned("Fuel").as_i64().unwrap();
            two.keeps_mine(fuel);
            two.sends_all();
            assert_eq!(two.assigned("Fuel"), before + 7000);
            two.keeps_theirs(sports);
            two.are_the_same();
        }
    }
}
