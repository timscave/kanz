//! What is compared before a change goes to the main server, and what waits for one that was set aside (R23 to
//! R31).

use std::sync::atomic::{AtomicU32, Ordering};

use kanz_commands::{Caller, Commands, Door, Who, operation, temporary_numbers};
use kanz_core::Id;
use kanz_ops::{Code, Problem};
use kanz_store::{QueueRow, RowState, Why};
use serde_json::{Value, json};

use crate::{LAPTOP, Two, log};

pub(crate) type Is = (RowState, Option<Why>);

pub(crate) const QUEUED: Is = (RowState::Queued, None);
pub(crate) const SAVED: Is = (RowState::Saved, None);
pub(crate) const CHANGED: Is = (RowState::Conflict, Some(Why::Changed));
pub(crate) const REFUSED: Is = (RowState::Conflict, Some(Why::Refused));
pub(crate) const WAITS: Is = (RowState::Conflict, Some(Why::Waits));

impl Two {
    /// Makes a change on the budget that is shown here, and answers with its number in the queue.
    pub(crate) fn adds(&self, name: &str, mut input: Value) -> Id {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let machine = || self.here().machine();
        let key = format!("{name} {}", COUNT.fetch_add(1, Ordering::Relaxed));
        input["idempotency_key"] = json!(key);
        self.makes(name, input);
        let standing = machine().standing().unwrap();
        let row = machine().queued_as(&format!("{}/{key}", standing.name));
        row.unwrap().expect("it is in the queue").id
    }

    pub(crate) fn is(&self, id: Id) -> Is {
        let row = self.row(id);
        (row.state, row.why)
    }

    /// The main server answered and is away again. A person sees what became of their changes.
    pub(crate) fn away_again(&mut self) {
        self.bring();
        self.back();
        self.away();
    }

    /// What others did that a change was set aside for, newest first.
    fn others(&self, id: Id) -> Vec<String> {
        let problem = self.row(id).problem.expect("it was set aside");
        let problem: Problem = serde_json::from_str(&problem).unwrap();
        assert_eq!(problem.code, Code::Stale);
        problem.changes.into_iter().map(|one| one.did).collect()
    }

    /// A person keeps a change, with the budget of now in front of them.
    fn keeps(&self, id: Id) {
        let version = self.here().confirmed().budget().version;
        self.here().machine().keep(id, version).unwrap();
    }

    /// Another machine of the person has a change of this one and sends it, as one does that was the main
    /// server before.
    pub(crate) fn another_sends(&self, to: &Commands, id: Id) {
        let row = self.row(id);
        let mut input: Value = serde_json::from_str(row.input.as_deref().unwrap()).unwrap();
        input["idempotency_key"] = json!(row.key);
        input["made_at"] = json!(row.made_at);
        input["made_on"] = json!(row.made_on);
        let device = Caller {
            door: Door::App,
            who: Who::Device(LAPTOP),
        };
        to.call(&row.operation, input, device).unwrap();
    }

    /// What the main server has of a transaction.
    fn says(&self, sql: &str, transaction: Id) -> Vec<String> {
        let store = self.there.store();
        let mut says = store.connection().prepare(sql).unwrap();
        let says = says.query_map([transaction], |row| row.get(0)).unwrap();
        says.map(Result::unwrap).collect()
    }

    pub(crate) fn title_of(&self, transaction: Id) -> String {
        self.says("SELECT title FROM transactions WHERE id = ?1", transaction)
            .remove(0)
    }

    pub(crate) fn categories_of(&self, transaction: Id) -> Vec<String> {
        let sql = "SELECT c.name FROM transaction_lines l JOIN categories c ON c.id = l.category_id
                   WHERE l.transaction_id = ?1 ORDER BY l.position";
        self.says(sql, transaction)
    }

    /// Sets a change aside that a later version of Kanz could not read, with what depends on it.
    pub(crate) fn sets_aside(&self, id: Id) {
        let uses = |row: &QueueRow| {
            let input = serde_json::from_str(row.input.as_deref().unwrap()).unwrap();
            temporary_numbers(operation(&row.operation).unwrap(), &input)
        };
        let problem = json!(Problem::refused(
            "This version of Kanz cannot read this change."
        ));
        let machine = self.here().machine();
        machine
            .set_aside(id, Why::Unreadable, &problem.to_string(), &uses)
            .unwrap();
    }
}

pub(crate) fn category(name: &str, group: &str) -> Value {
    json!({"action": "add", "what": "category", "name": name, "group": group})
}

fn group(name: &str) -> Value {
    json!({"action": "add", "what": "group", "name": name})
}

pub(crate) fn title(transaction: Id, title: &str) -> Value {
    json!({"transaction": transaction, "title": title})
}

pub(crate) fn put(transactions: &[Id], category: &str) -> Value {
    json!({"transactions": transactions, "category": category})
}

/// R28: both made the same category. What was put in it here goes into the one that is there. Nobody is asked
/// about what was in front of them, and they are about what they never saw.
#[test]
fn a_category_that_both_made_is_one() {
    for is_made_again in [false, true] {
        let mut two = Two::new();
        two.away();
        let parking = two.transaction("Parking");
        let made = two.adds("manage_setup", category("Sports", "Everyday"));
        let puts = two.adds("set_category", put(&[parking], "Sports"));
        let adds = two.adds("assign", json!({"category": "Sports", "add": 5}));
        let sets = two.adds("assign", json!({"category": "Sports", "amount": 40}));
        let notes = two.adds(
            "set_note",
            json!({"category": "Sports", "text": "Twice a week"}),
        );
        let there = two.there("manage_setup", category("sports", "Everyday"));
        two.there("pin_category", json!({"category": "sports"}));
        // It was put somewhere else before, and nobody saw it there.
        two.there("assign", json!({"category": "Fuel", "add": 1}));
        if is_made_again {
            two.away_again();
            assert_eq!(two.is(made), SAVED);
            assert_eq!([puts, adds, sets].map(|id| two.is(id)), [QUEUED; 3]);
            let found = two.makes("get_category", json!({"category": "sports"}));
            assert_eq!(found["category"]["id"], there["record"]);
            assert_eq!(found["category"]["assigned"]["milli"], 40_000);
        }
        two.sends_all();
        assert_eq!([made, puts, adds, sets].map(|id| two.is(id)), [SAVED; 4]);
        assert_eq!(two.row(made).version, None, "nothing was left to do of it");
        assert_eq!(two.categories_of(parking), ["sports"]);
        assert_eq!(two.assigned("sports"), 40_000);
        assert_eq!(two.is(notes), CHANGED);
        let others = two.others(notes);
        assert_eq!(others.len(), 2, "{others:?}");
        assert!(others[0].contains("Pinned"), "{others:?}");
        assert_eq!(others[1], "Added the category sports in Everyday");
        two.back();
        two.are_the_same();
    }
}

/// R28: the amount that is set there was never in front of whoever set one here. What is added to it is in
/// nobody's way.
#[test]
fn an_amount_in_a_category_that_both_made_is_asked_about() {
    let mut two = Two::new();
    two.away();
    two.adds("manage_setup", category("Sports", "Everyday"));
    let adds = two.adds("assign", json!({"category": "Sports", "add": 5}));
    let sets = two.adds("assign", json!({"category": "Sports", "amount": 40}));
    let next = json!({"category": "Sports", "amount": 40, "month": "2027-01"});
    let next = two.adds("assign", next);
    two.there("manage_setup", category("Sports", "Everyday"));
    two.there("assign", json!({"category": "Sports", "amount": 25}));
    two.away_again();
    assert_eq!(
        [adds, sets, next].map(|id| two.is(id)),
        [QUEUED, CHANGED, QUEUED]
    );
    assert_eq!(two.others(sets), ["Assigned 25.00 to Sports"]);
    assert_eq!(two.assigned_here("Sports"), 30_000);
    two.sends_all();
    assert_eq!(two.is(next), SAVED);
    assert_eq!(two.assigned("Sports"), 30_000);
    two.back();
    two.are_the_same();
}

/// R28: a group with what is in it, and one that only got the name since. A category shares its name with those
/// of its own group alone.
#[test]
fn a_group_that_both_made_is_one_with_what_is_in_it() {
    let mut two = Two::new();
    two.away();
    let [hobby, chess, clay, renamed, moved] = [
        group("Evenings"),
        category("Chess", "Evenings"),
        category("Pottery", "Evenings"),
        category("Sports", "Everyday"),
        category("Hobbies", "Everyday"),
    ]
    .map(|input| two.adds("manage_setup", input));
    let fuel = two.adds("assign", json!({"category": "Fuel", "add": 2}));
    for input in [
        group("Evenings"),
        category("Chess", "Evenings"),
        category("Pottery", "Fun"),
        json!({"action": "rename", "what": "category", "target": "Household", "name": "Sports"}),
        // Everybody knew this one, and it had its name already.
        json!({"action": "move", "what": "category", "target": "Hobbies", "group": "Everyday"}),
    ] {
        two.there("manage_setup", input);
    }
    let version = two.there.budget().version;
    two.sends_all();
    let states = [hobby, chess, renamed].map(|id| (two.is(id), two.row(id).version));
    assert_eq!(states, [(SAVED, None); 3]);
    assert_eq!(
        (two.is(clay), two.row(clay).version),
        (SAVED, Some(version + 1))
    );
    assert_eq!(two.is(moved), REFUSED);
    assert_eq!(two.is(fuel), SAVED);
    let budget = two.there.budget();
    let inside = |group: &str| {
        let groups = budget.groups();
        let group = groups.iter().find(|one| one.name == group).unwrap().id;
        let inside = budget
            .categories()
            .into_iter()
            .filter(|one| one.group == group);
        inside.map(|one| one.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(inside("Evenings"), ["Chess", "Pottery"]);
    assert!(inside("Fun").contains(&"Pottery".to_owned()));
    two.back();
    two.are_the_same();
}

/// R28: a form that is still open has the temporary number.
#[test]
fn a_form_about_a_category_that_both_made_is_compared_from_the_beginning() {
    let mut two = Two::new();
    two.away();
    let made = two.makes("manage_setup", category("Sports", "Everyday"));
    let (number, seen) = (made["record"].clone(), made["version"].clone());
    let parking = two.transaction("Parking");
    two.there("manage_setup", category("Sports", "Everyday"));
    two.there("assign", json!({"category": "Sports", "amount": 25}));
    two.sends_all();
    two.back();
    let sets =
        |month: &str| json!({"category": number, "amount": 40, "month": month, "based_on": seen});
    let refused = two.write(&two.asks("assign", sets("2026-12"))).unwrap_err();
    assert_eq!((refused.code, refused.changes.len()), (Code::Stale, 1));
    two.done("assign", sets("2027-01"));
    let puts = json!({"transactions": [parking], "category": number, "based_on": seen});
    two.done("set_category", puts.clone());
    assert_eq!(two.categories_of(parking), ["Sports"]);
    // By now somebody had it in their hands.
    let refused = two.write(&two.asks(
        "delete_transaction",
        json!({"transaction": parking, "based_on": seen}),
    ));
    assert_eq!(refused.unwrap_err().code, Code::Stale);
    two.are_the_same();
}

/// R24, and the first of the hard places: one of three was split there, and the change would leave it out.
#[test]
fn three_that_are_put_in_a_category_while_one_is_split_are_asked_about() {
    for is_made_again in [false, true] {
        let mut two = Two::new();
        two.away();
        let three = ["Parking", "Taxi", "Station service"].map(|one| two.transaction(one));
        let puts = two.adds("set_category", put(&three, "Books"));
        let parts =
            json!([{"category": "Fuel", "amount": 250}, {"category": "Household", "amount": 50}]);
        two.there(
            "edit_transaction",
            json!({"transaction": three[2], "splits": parts}),
        );
        if is_made_again {
            two.away_again();
        } else {
            two.sends_all();
        }
        assert_eq!(two.is(puts), CHANGED);
        assert_eq!(two.others(puts).len(), 1);
        assert_eq!(two.categories_of(three[1]), ["Outings"]);
        assert_eq!(two.categories_of(three[2]), ["Fuel", "Household"]);
    }
}

/// R25, R29: a person is asked about one change. What goes along with it may still replace something else that
/// they were not asked about.
#[test]
fn what_goes_along_with_a_change_that_is_kept_is_compared_itself() {
    for taxi_is_changed in [false, true] {
        let mut two = Two::new();
        two.away();
        let [parking, taxi] = ["Parking", "Taxi"].map(|one| two.transaction(one));
        let first = two.adds("edit_transaction", title(parking, "Garage"));
        let second = two.adds("set_category", put(&[parking, taxi], "Fuel"));
        two.there("edit_transaction", title(parking, "Car park"));
        if taxi_is_changed {
            two.there("edit_transaction", title(taxi, "Cab"));
        }
        two.away_again();
        assert_eq!((two.is(first), two.is(second)), (CHANGED, WAITS));
        two.keeps(first);
        assert_eq!((two.is(first), two.is(second)), (QUEUED, QUEUED));
        two.sends_all();
        assert_eq!(two.is(first), SAVED);
        assert_eq!(two.title_of(parking), "Garage");
        if taxi_is_changed {
            // What was done to the first one is settled, and is no part of the question.
            assert_eq!(two.is(second), CHANGED);
            assert_eq!(two.others(second).len(), 1);
            assert!(two.others(second)[0].contains("Cab"));
            assert_eq!(two.categories_of(parking), ["Parking and tolls"]);
        } else {
            assert_eq!(two.is(second), SAVED);
            assert_eq!(two.categories_of(taxi), ["Fuel"]);
        }
        two.back();
        two.are_the_same();
    }
}

/// R24: an undo takes later changes with it. One that its maker never saw is somebody else's work, whatever it
/// did. Those that they saw go without a question.
#[test]
fn an_undo_that_takes_somebody_elses_change_along_is_asked_about() {
    for there in [
        ("assign", json!({"category": "Sports", "add": 50})),
        (
            "move_money",
            json!({"from": "Groceries", "to": "Sports", "amount": 30}),
        ),
        ("assign", json!({"category": "Groceries", "add": 50})),
    ] {
        let mut two = Two::new();
        let made = two.there("manage_setup", category("Sports", "Everyday"));
        two.there("assign", json!({"category": "Sports", "add": 5}));
        two.bring();
        two.away();
        two.adds("assign", json!({"category": "Sports", "add": 10}));
        let undo = json!({"change": made["change"], "choice": "undo_later"});
        let undo = two.adds("undo", undo);
        let did = two.there(there.0, there.1.clone())["did"].clone();
        two.sends_all();
        if there.1["category"] == "Groceries" {
            assert_eq!(two.is(undo), SAVED, "that one stays");
            continue;
        }
        assert_eq!(two.is(undo), CHANGED);
        assert_eq!(two.others(undo), [did.as_str().unwrap()]);
        // Whoever keeps it now has seen that.
        two.keeps(undo);
        two.sends_all();
        assert_eq!(two.is(undo), SAVED);
        two.back();
        two.are_the_same();
    }
}

/// R24: a balancing change gives the money back that a change moved. It leaves the transaction alone, and rests on
/// it all the same: somebody may have given the money back already.
#[test]
fn a_balance_for_a_transaction_that_was_changed_since_is_asked_about() {
    for there in ["delete_transaction", "edit_transaction"] {
        let mut two = Two::new();
        let bike = json!({"amount": 40, "title": "Bike", "category": "Fuel", "account": "Cash"});
        let bike = two.there("add_transaction", bike);
        two.bring();
        two.away();
        let undo = json!({"change": bike["change"], "choice": "balance"});
        let undo = two.adds("undo", undo);
        let mut input = json!({"transaction": bike["record"]});
        if there == "edit_transaction" {
            input["amount"] = json!(5);
        }
        two.there(there, input);
        two.sends_all();
        assert_eq!(two.is(undo), CHANGED, "{there}");
    }
}

/// R25, R29: what was done here while a change was set aside is no part of what its maker saw. It is so after
/// another start and in another `offline.db`.
#[test]
fn a_change_that_comes_back_never_replaces_a_later_one() {
    let mut two = Two::new();
    two.there("manage_setup", category("Sports", "Fun"));
    two.bring();
    two.away();
    let parking = two.transaction("Parking");
    let made = two.adds("manage_setup", category("Sports", "Everyday"));
    let puts = two.adds("set_category", put(&[parking], "Everyday: Sports"));
    let moved =
        json!({"action": "move", "what": "category", "target": "Sports", "group": "Everyday"});
    two.there("manage_setup", moved);
    two.away_again();
    assert_eq!((two.is(made), two.is(puts)), (REFUSED, WAITS));
    // The person goes on without it.
    let later = two.adds("set_category", put(&[parking], "Fuel"));
    let rename = json!({"action": "rename", "what": "category", "target": "Sports", "name": "Gym"});
    two.there("manage_setup", rename);
    two.another_sends(&two.there, made);

    two.start_again();
    two.away();
    two.bring();
    assert_eq!(two.row(made).state, RowState::Dropped, "by way of another");
    assert_eq!(two.is(puts), QUEUED);
    assert_eq!(
        two.here().waiting().unwrap(),
        [later, puts],
        "it comes last"
    );
    two.back();
    two.start_again();
    two.away();
    assert_eq!((two.is(later), two.is(puts)), (QUEUED, CHANGED));
    let did = two.row(later).did.did;
    assert_eq!(two.others(puts), std::slice::from_ref(&did));
    two.sends_all();
    assert_eq!(two.categories_of(parking), ["Fuel"]);
    assert_eq!(two.others(puts), [did]);
    // Whoever keeps it now has seen the other one.
    two.keeps(puts);
    two.sends_all();
    assert_eq!(two.is(puts), SAVED);
    assert_eq!(two.categories_of(parking), ["Sports"]);
    two.back();
    two.are_the_same();
}

/// R29: it is sent once both are kept, and not before.
#[test]
fn a_change_that_waits_for_two_is_sent_when_both_are_kept() {
    let mut two = Two::new();
    two.away();
    let both = ["Parking", "Taxi"].map(|one| two.transaction(one));
    let edits = both.map(|one| two.adds("edit_transaction", title(one, &format!("Here {one}"))));
    let puts = two.adds("set_category", put(&both, "Fuel"));
    let other = two.adds("assign", json!({"category": "Fuel", "add": 1}));
    for one in both {
        two.there("edit_transaction", title(one, &format!("There {one}")));
    }
    two.sends_all();
    assert_eq!(edits.map(|id| two.is(id)), [CHANGED; 2]);
    assert_eq!(
        (two.is(puts), two.row(puts).waits_for),
        (WAITS, edits.to_vec())
    );
    assert_eq!(two.is(other), SAVED, "the others go on");
    assert_eq!((two.waits().queued, two.waits().conflicts), (0, 2));
    two.keeps(edits[1]);
    two.sends_all();
    assert_eq!((two.is(edits[1]), two.is(puts)), (SAVED, WAITS));
    assert_eq!(two.categories_of(both[1]), ["Outings"]);
    two.start_again();
    two.keeps(edits[0]);
    two.away();
    assert_eq!((two.is(edits[0]), two.is(puts)), (QUEUED, QUEUED));
    two.sends_all();
    assert_eq!([edits[0], puts].map(|id| two.is(id)), [SAVED; 2]);
    for one in both {
        assert_eq!(two.categories_of(one), ["Fuel"]);
        assert_eq!(two.title_of(one), format!("Here {one}"));
    }
    two.back();
    two.are_the_same();
}

/// R28, R29: a person made a group once more with what was in it, since the first one was not there. Then the
/// first one comes after all. There is one of each, and all that was put in either of the two is in it.
#[test]
fn what_was_made_twice_here_is_one() {
    let mut two = Two::new();
    two.away();
    let [parking, taxi] = ["Parking", "Taxi"].map(|one| two.transaction(one));
    let makes = |two: &Two, transaction: Id| {
        let group = two.adds("manage_setup", group("Evenings"));
        let chess = two.makes("manage_setup", category("Chess", "Evenings"));
        let puts = two.adds("set_category", put(&[transaction], "Chess"));
        (group, chess["record"].clone(), puts)
    };
    let (group, first, puts) = makes(&two, parking);
    two.sets_aside(group);
    two.away_again();
    assert_eq!(two.is(puts), WAITS);
    let (again, second, later) = makes(&two, taxi);
    two.another_sends(&two.there, group);
    two.away_again();

    assert_eq!((two.is(again), two.row(again).version), (SAVED, None));
    // The first category waits for the second one: who knows what becomes of that.
    assert_eq!((two.is(puts), two.is(later)), (QUEUED, QUEUED));
    assert_eq!(two.waits().queued, 4);
    let named = |two: &Two, number: &Value| {
        let found = two.makes("get_category", json!({"category": number}));
        (
            found["category"]["id"].clone(),
            found["category"]["activity"]["milli"].clone(),
        )
    };
    let both = named(&two, &first);
    assert_eq!(both.0, second);
    assert_eq!(both.1, json!(-64_000));
    assert_eq!(named(&two, &second), both);

    two.sends_all();
    assert_eq!((two.is(puts), two.is(later)), (SAVED, SAVED));
    assert_eq!(two.waits().queued + two.waits().conflicts, 0);
    for one in [parking, taxi] {
        assert_eq!(two.categories_of(one), ["Chess"]);
    }
    assert_eq!(two.times("Added the category Chess in Evenings"), 1);
    two.back();
    assert_eq!(named(&two, &first), named(&two, &second));
    two.are_the_same();
}

/// R43: on a main server that was a copy, and when another machine sends it what was set aside there.
#[test]
fn a_main_server_makes_what_waited_for_a_change_that_comes() {
    let mut two = Two::new();
    two.there("manage_setup", category("Sports", "Fun"));
    two.bring();
    two.away();
    let parking = two.transaction("Parking");
    let made = two.adds("manage_setup", category("Sports", "Everyday"));
    let puts = two.adds("set_category", put(&[parking], "Everyday: Sports"));
    let fuel = two.adds("assign", json!({"category": "Fuel", "add": 2}));
    let moved =
        json!({"action": "move", "what": "category", "target": "Sports", "group": "Everyday"});
    two.there("manage_setup", moved);
    two.bring();
    two.back();
    two.here().leave_main("Disconnected").unwrap();
    assert_eq!(
        [made, puts, fuel].map(|id| two.is(id)),
        [REFUSED, WAITS, SAVED]
    );
    let here = two.here();
    here.add_device("Phone", &"1".repeat(64)).unwrap();
    let rename = json!({"action": "rename", "what": "category", "target": "Sports", "name": "Gym"});
    here.call("manage_setup", rename, Caller::OWNER).unwrap();
    two.another_sends(here, made);
    assert_eq!(two.row(made).state, RowState::Dropped);
    assert_eq!(two.is(puts), SAVED);
    assert!(two.row(puts).version > two.row(made).version);
    assert_eq!(two.waits().queued + two.waits().conflicts, 0);
    let last = log(here, 0).pop().unwrap();
    assert_eq!(last.key.as_deref(), Some(&*two.row(puts).key));
    assert_eq!(here.check().unwrap(), Vec::<String>::new());
}
