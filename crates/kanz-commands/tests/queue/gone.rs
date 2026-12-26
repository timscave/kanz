//! What a change needs and somebody took out of the budget, and what is left when both did the same.

use kanz_commands::conflicts::{Keep, Reason};
use kanz_ops::Code;
use kanz_store::RowState;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::conflicts::{CHANGED, SAVED, WAITS, category, title};
use crate::settle::did;
use crate::{Two, log};

fn removes(action: &str, what: &str, target: &str, into: &str) -> Value {
    json!({"action": action, "what": what, "target": target, "into": into})
}

/// R24, step 5 of the issue: the list names what is gone, what took it away and when.
#[test]
fn what_is_gone_is_named_with_what_took_it_away() {
    let mut two = Two::new();
    two.away();
    let spent = json!({"amount": 20, "title": "Tram", "category": "Outings", "account": "Cash"});
    let tram = two.adds("add_transaction", spent);
    two.there(
        "manage_setup",
        removes("delete", "category", "Outings", "Books"),
    );
    two.sends_all();
    let only = two.only();
    assert_eq!((only.conflict, only.why), (tram, Reason::Refused));
    assert_eq!(only.short, "Not possible now");
    assert_eq!(only.message, "There is no category Outings any more.");
    assert_eq!(
        only.next,
        "Make it again the way you want it. Then keep theirs to take this one off the list."
    );
    assert_eq!(only.choices, [Keep::Theirs]);
    let [theirs] = &only.theirs[..] else {
        panic!("{:?}", only.theirs)
    };
    assert!(
        theirs
            .did
            .starts_with("Deleted the category Outings, its money and ")
            && theirs.did.ends_with(" went into Books"),
        "{}",
        theirs.did
    );
    assert_eq!((&*theirs.when.text, theirs.here), ("today at 09:12", false));
    let refused = two.settles(tram, Keep::Mine, None).unwrap_err();
    assert_eq!(refused.message, only.message);

    // It is there again, and so is the choice.
    let last = theirs.change.unwrap();
    two.there("undo", json!({"change": last}));
    two.away_again();
    assert_eq!(two.only().choices, [Keep::Mine, Keep::Theirs]);
    two.keeps_mine(tram);
    assert_eq!(two.is(tram), SAVED);
}

/// The same for everything that a change can need.
#[test]
fn each_kind_that_is_gone_is_named() {
    let rename = |what: &str, target: &str| json!({"action": "rename", "what": what, "target": target, "name": "Other"});
    let spent = |category: &str, account: &str| json!({"amount": 20, "title": "Tram", "category": category, "account": account});
    for (makes, name, input, message, by) in [
        (
            json!({"action": "add", "what": "account", "name": "Old purse", "kind": "cash", "balance": 0}),
            "manage_setup",
            rename("account", "Old purse"),
            "There is no account Old purse any more.",
            "Undone: Added the account Old purse",
        ),
        (
            json!({"action": "add", "what": "group", "name": "Hobbies"}),
            "manage_setup",
            rename("group", "Hobbies"),
            "There is no group Hobbies any more.",
            "Undone: Added the group Hobbies",
        ),
        (
            category("Sports", "Everyday"),
            "assign",
            json!({"category": "Sports", "add": 20}),
            "There is no category Sports any more.",
            "Undone: Added the category Sports",
        ),
    ] {
        let mut two = Two::new();
        let made = two.there("manage_setup", makes);
        two.bring();
        two.away();
        let row = two.adds(name, input);
        two.there("undo", json!({"change": made["change"]}));
        two.sends_all();
        let only = two.only();
        assert_eq!((only.conflict, &*only.message), (row, message));
        assert!(
            only.theirs.len() == 1 && only.theirs[0].did.starts_with(by),
            "{:?}",
            only.theirs
        );
    }

    // A transaction, with its title and without one.
    for (called, message) in [
        ("Tram", "There is no transaction Tram any more."),
        ("", "The transaction is not in the budget any more."),
    ] {
        let mut two = Two::new();
        let mut input = spent("Fuel", "Cash");
        input["title"] = json!(called);
        let made = two.there("add_transaction", input);
        two.bring();
        two.away();
        let input = json!({"transaction": made["record"], "amount": 5});
        two.adds("edit_transaction", input);
        two.there("undo", json!({"change": made["change"]}));
        two.sends_all();
        let only = two.only();
        assert_eq!(only.message, message);
        assert!(
            only.theirs[0].did.starts_with("Undone: "),
            "{:?}",
            only.theirs
        );
    }

    // An account that is closed is still there, and the list says who closed it.
    let mut two = Two::new();
    let purse = json!({"action": "add", "what": "account", "name": "Old purse", "kind": "cash", "balance": 0});
    two.there("manage_setup", purse);
    two.bring();
    two.away();
    two.adds("add_transaction", spent("Fuel", "Old purse"));
    let close = json!({"action": "close", "what": "account", "target": "Old purse"});
    two.there("manage_setup", close);
    // What was done to it after that did not close it.
    let rename = json!({"action": "rename", "what": "account", "target": "Old purse", "name": "Older purse"});
    two.there("manage_setup", rename);
    two.sends_all();
    let only = two.only();
    assert_eq!(only.message, "Older purse is closed.");
    assert!(only.next.starts_with("Reopen it first."), "{}", only.next);
    assert_eq!(did(&only.theirs), ["Closed Old purse"]);
}

/// R27: both took the same thing out of the budget, and what it held went to the same place.
#[test]
fn nobody_is_asked_when_both_took_the_same_thing_away() {
    let asked = |mine: (&str, Value), theirs: (&str, Value)| {
        let mut two = Two::new();
        two.away();
        let row = two.adds(mine.0, mine.1);
        two.there(theirs.0, theirs.1);
        two.sends_all();
        let version = two.there.budget().version;
        let row = two.row(row);
        // Whatever becomes of it, nothing is made.
        assert_eq!(version, two.here().confirmed().budget().version);
        match (row.state, row.why) {
            SAVED => {
                assert_eq!(row.version, None);
                false
            }
            (RowState::Conflict, _) => true,
            other => panic!("{other:?}"),
        }
    };
    let setup = |action, what, target, into| ("manage_setup", removes(action, what, target, into));
    let outings = |action, into| setup(action, "category", "Outings", into);
    assert!(!asked(outings("delete", "Fuel"), outings("delete", "Fuel")));
    assert!(!asked(outings("merge", "Fuel"), outings("merge", "Fuel")));
    assert!(!asked(outings("merge", "Fuel"), outings("delete", "Fuel")));
    let group = |into| setup("delete", "group", "Everyday", into);
    assert!(!asked(group("Goals"), group("Goals")));
    // What it held went somewhere else.
    assert!(asked(outings("delete", "Fuel"), outings("delete", "Books")));
    assert!(asked(outings("merge", "Fuel"), outings("merge", "Books")));
}

/// R27: what is to be deleted was never made, as far as the main server knows.
#[test]
fn a_transaction_that_was_undone_there_needs_no_deletion() {
    let mut two = Two::new();
    let spent = json!({"amount": 20, "title": "Tram", "category": "Fuel", "account": "Cash"});
    let made = two.there("add_transaction", spent);
    two.bring();
    two.away();
    let gone = two.adds("delete_transaction", json!({"transaction": made["record"]}));
    two.there("undo", json!({"change": made["change"]}));
    two.sends_all();
    assert_eq!(two.is(gone), SAVED);
    assert_eq!(two.row(gone).version, None);
}

/// R27: an undo of a change that had nothing to do, since somebody else did the same.
#[test]
fn an_undo_of_what_somebody_else_did_too_has_nothing_to_do() {
    for is_away in [false, true] {
        for makes_one in [false, true] {
            let mut two = Two::new();
            two.away();
            let (name, input) = match makes_one {
                true => ("manage_setup", category("Sports", "Everyday")),
                false => ("edit_transaction", title(two.transaction("Taxi"), "Cab")),
            };
            let made = two.adds(name, input.clone());
            let undo = two.adds("undo", json!({}));
            two.there(name, input);
            if is_away {
                // Nothing is decided while the first one can still be refused.
                two.away_again();
                assert_eq!(two.waits().conflicts, 0);
            }
            two.sends_all();
            let states = [made, undo].map(|id| (two.is(id), two.row(id).version));
            assert_eq!(states, [(SAVED, None), (SAVED, None)]);
            assert_eq!(two.waits().queued, 0);
            two.back();
            two.are_the_same();
        }
    }
}

/// R25: what was put over something is known to the changes behind it, also when nothing was left to do of it.
#[test]
fn a_later_change_goes_with_one_that_the_budget_has_already() {
    for is_away in [true, false] {
        let mut two = Two::new();
        let taxi = two.transaction("Taxi");
        two.away();
        let first = two.adds("edit_transaction", title(taxi, "Cab"));
        let then = two.adds(
            "edit_transaction",
            json!({"transaction": taxi, "amount": 48}),
        );
        two.there(
            "edit_transaction",
            json!({"transaction": taxi, "category": "Fuel"}),
        );
        two.away_again();
        assert_eq!((two.is(first), two.is(then)), (CHANGED, WAITS));
        two.there("edit_transaction", title(taxi, "Cab"));
        two.away_again();
        let list = two.list();
        assert_eq!(
            list[0].with[0].then,
            "It is made with mine, and dropped with theirs."
        );
        let version = two.here().list_conflicts().unwrap().version;
        if is_away {
            let input = kanz_commands::conflicts::SettleConflictInput {
                conflict: first,
                keep: Keep::Mine,
                based_on: Some(version),
            };
            let here = two.here();
            here.settle(here.history(), &input, kanz_commands::Who::Owner)
                .unwrap();
            two.away_again();
            assert_eq!(two.waits().conflicts, 0);
            two.sends_all();
        } else {
            two.keeps_mine(first);
        }
        assert_eq!((two.is(first), two.is(then)), (SAVED, SAVED));
        assert!(two.row(then).version.is_some());
    }
}

/// R43: a main server cannot save what a person keeps. The choice is not made in secret later: the conflict is in
/// the list as it was, and can be settled once the disk works.
#[test]
fn a_choice_that_cannot_be_saved_leaves_the_list_as_it_is() {
    let mut two = Two::new();
    two.away();
    let taxi = two.transaction("Taxi");
    let edit = two.adds("edit_transaction", title(taxi, "Mine"));
    let gone = two.adds("delete_transaction", json!({"transaction": taxi}));
    two.there("edit_transaction", title(taxi, "Theirs"));
    two.sends_all();
    two.back();
    two.here().leave_main("Disconnected").unwrap();
    for was_dropped in [false, true] {
        if was_dropped {
            two.keeps_theirs(edit);
        }
        let rows = || [edit, gone].map(|id| format!("{:?}", two.row(id)));
        let (list, before) = (two.list(), rows());
        let version = two.here().list_conflicts().unwrap().version;
        let disk = Connection::open(&two.path).unwrap();
        disk.execute_batch(
            "CREATE TRIGGER fails BEFORE INSERT ON applications
             BEGIN SELECT RAISE(ABORT, 'the disk fails'); END",
        )
        .unwrap();
        let failed = two.settles(edit, Keep::Mine, Some(version)).unwrap_err();
        assert_eq!(failed.code, Code::Internal);
        disk.execute_batch("DROP TRIGGER fails").unwrap();
        assert_eq!((two.list(), rows()), (list, before));
        // Neither the next write nor the next start makes it.
        two.makes("assign", json!({"category": "Fuel", "add": 1}));
        assert_eq!(two.row(edit).version, None);
    }
    two.start_again();
    two.here().make_what_waits().unwrap();
    assert_eq!(two.row(edit).state, RowState::Dropped);
    assert_eq!(two.keeps_mine(edit).changes.len(), 2);
    assert_eq!((two.is(edit), two.is(gone)), (SAVED, SAVED));
}

/// R43: what waited when a copy became a main server, and could not be made then, is made before the next write.
#[test]
fn what_could_not_be_made_is_made_before_the_next_write() {
    let mut two = Two::new();
    two.away();
    let first = two.adds("assign", json!({"category": "Fuel", "amount": 7}));
    two.back();
    let disk = Connection::open(&two.path).unwrap();
    let fails = "CREATE TRIGGER fails BEFORE INSERT ON application_rows
                 BEGIN SELECT RAISE(ABORT, 'the disk fails'); END";
    disk.execute_batch(fails).unwrap();
    two.here().leave_main("Disconnected").unwrap();
    assert_eq!(two.waits().queued, 1);
    disk.execute_batch("DROP TRIGGER fails").unwrap();
    two.makes("assign", json!({"category": "Books", "add": 1}));
    assert_eq!((two.is(first), two.waits().queued), (SAVED, 0));
    let all = log(two.here(), 0);
    let last: Vec<_> = all
        .iter()
        .rev()
        .take(2)
        .map(|one| &*one.change.did)
        .collect();
    assert!(
        last[0].contains("Books") && last[1].contains("Fuel"),
        "{last:?}"
    );
}
