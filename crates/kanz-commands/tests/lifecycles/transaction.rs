//! A transaction: entered, changed, deleted and restored.

use kanz_core::{Date, Id};
use kanz_ops::Code;
use proptest::prelude::*;
use proptest::sample::Index;
use serde_json::{Value, json};

use crate::diagram::{Diagram, OUTSIDE};
use crate::world::{World, milli};

#[derive(Clone, Copy, Debug)]
enum Kind {
    Plain,
    Split,
    /// To another account. The walk follows the side of the current account.
    Transfer,
}

#[derive(Clone, Debug)]
enum Step {
    /// Its account is matched to the real balance, which changes nothing here.
    Reconcile,
    Delete,
    Restore,
    Wait(u8),
    Amount,
    Title,
    /// Any change made on it, not only the last.
    Undo(Index),
    Redo(Index),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        2 => Just(Step::Reconcile),
        2 => Just(Step::Delete),
        2 => Just(Step::Restore),
        1 => (1..40_u8).prop_map(Step::Wait),
        2 => Just(Step::Amount),
        1 => Just(Step::Title),
        3 => any::<Index>().prop_map(Step::Undo),
        2 => any::<Index>().prop_map(Step::Redo),
    ]
}

/// What a step does to a transaction in a state.
enum Expected {
    /// By this transition of the diagram: to where, and its words.
    Goes(&'static str, &'static str),
    /// It changes, and stays in its state.
    Stays,
    Refused(Code),
}
use Expected::{Goes, Refused, Stays};

fn expected(step: &Step, state: &str, can_restore: bool) -> Expected {
    match (step, state) {
        (Step::Delete, "Entered") => Goes("Deleted", "delete"),
        (Step::Restore, "Deleted") if can_restore => Goes("Entered", "restore"),
        (Step::Amount | Step::Title, "Entered") => Stays,
        (Step::Delete, "Deleted") | (Step::Restore, "Entered") => Refused(Code::NothingToDo),
        _ => Refused(Code::Refused),
    }
}

fn state(view: &Value) -> &'static str {
    if view["deleted"].is_null() {
        "Entered"
    } else {
        "Deleted"
    }
}

fn deleted_on(view: &Value) -> Option<Date> {
    serde_json::from_value(view["deleted"].clone()).unwrap()
}

/// For 30 days from the day it has now. An undo can bring back a deletion that is older than the
/// last one, with the day of that one.
fn can_restore(view: &Value, today: Date) -> bool {
    deleted_on(view).is_some_and(|day| today.days_since_epoch() - day.days_since_epoch() <= 30)
}

/// What an undo can change of it. The rest of a view follows the day.
fn facts(view: &Value) -> Value {
    json!([
        view["deleted"],
        view["amount"],
        view["title"],
        view["lines"]
    ])
}

/// A change made on it, with the transaction before and after it was last applied or taken back.
struct Made {
    change: Id,
    applied: bool,
    before: Value,
    after: Value,
}

fn walk(diagram: &Diagram, kind: Kind, steps: &[Step]) {
    let world = World::started();
    let add = match kind {
        Kind::Plain => json!({
            "amount": 100, "account": "Current", "title": "Corner shop", "category": "Food"
        }),
        Kind::Split => json!({
            "amount": 100, "account": "Current", "title": "Corner shop",
            "splits": [{"category": "Food", "amount": 60}, {"category": null, "amount": 40}]
        }),
        Kind::Transfer => json!({"amount": 100, "from": "Current", "to": "Cash"}),
    };
    let name = match kind {
        Kind::Transfer => "transfer",
        _ => "add_transaction",
    };
    world.change(name, add).unwrap();
    let list = world.done(
        "find_transactions",
        json!({"limit": 1, "account": "Current"}),
    );
    let id = list["transactions"][0]["id"].as_i64().unwrap();
    diagram.take(OUTSIDE, "Entered", "add");
    let mut now = world.transaction(id);
    assert_eq!(state(&now), "Entered");

    let mut made: Vec<Made> = vec![];
    for (turn, step) in steps.iter().enumerate() {
        let from = state(&now);
        let written = match step {
            Step::Reconcile => {
                let balance = milli(&world.account("Current")["balance"]) / 1000;
                let input = json!({"account": "Current", "balance": balance});
                // It can be refused: once a day is enough when nothing moved.
                let _ = world.call("reconcile", input);
                assert_eq!(facts(&world.transaction(id)), facts(&now));
                continue;
            }
            Step::Delete => world.change("delete_transaction", json!({"transaction": id})),
            Step::Restore => world.change("restore_transaction", json!({"transaction": id})),
            Step::Wait(days) => {
                world.wait(*days);
                continue;
            }
            Step::Amount => {
                let amount = 101 + turn;
                let mut input = json!({"transaction": id, "amount": amount});
                if matches!(kind, Kind::Split) {
                    input["splits"] = json!([
                        {"category": "Fun", "amount": 50},
                        {"category": "Food", "amount": amount - 50}
                    ]);
                }
                world.change("edit_transaction", input)
            }
            Step::Title => world.change(
                "edit_transaction",
                json!({"transaction": id, "title": format!("Title {turn}")}),
            ),
            Step::Undo(at) | Step::Redo(at) => {
                let undo = matches!(step, Step::Undo(_));
                let mut could: Vec<_> = made.iter_mut().filter(|one| one.applied == undo).collect();
                if could.is_empty() {
                    continue;
                }
                let one = at.get_mut(&mut could);
                let name = if undo { "undo" } else { "redo" };
                let done = world.change(name, json!({"change": one.change}));
                let after = world.transaction(id);
                if done.is_ok() {
                    let (was, to) = (facts(&one.before), facts(&one.after));
                    if facts(&now) == to {
                        assert_eq!(facts(&after), was, "{name} is exact");
                    }
                    (one.applied, one.before, one.after) = (!undo, now, after.clone());
                }
                now = after;
                continue;
            }
        };
        let after = world.transaction(id);
        match expected(step, from, can_restore(&now, world.today())) {
            Goes(to, words) => {
                diagram.take(from, to, words);
                assert_eq!(state(&after), to, "after {step:?} from {from}");
            }
            Stays => assert_eq!(state(&after), from, "after {step:?}"),
            Refused(code) => {
                let problem = written.expect_err(&format!("{step:?} from {from} is refused"));
                assert_eq!(problem.code, code, "{problem}");
                assert_eq!(facts(&after), facts(&now));
                continue;
            }
        }
        let change = written.unwrap_or_else(|problem| panic!("{step:?} from {from}: {problem}"));
        if matches!(step, Step::Delete) {
            assert_eq!(deleted_on(&after), Some(world.today()));
        }
        made.push(Made {
            change,
            applied: true,
            before: now,
            after: after.clone(),
        });
        now = after;
    }
}

#[test]
fn a_transaction_goes_where_the_reference_says() {
    let phone = "adding offline waits for a phone client";
    let diagram = Diagram::read(
        "tx",
        &[
            (OUTSIDE, "Fix", "conflicts", phone),
            ("Fix", "Entered", "keep", phone),
            ("Fix", "Deleted", "discard", phone),
        ],
    );
    let kind = prop_oneof![Just(Kind::Plain), Just(Kind::Split), Just(Kind::Transfer)];
    let steps = (kind, prop::collection::vec(step(), 1..16));
    diagram.walk(120, steps, |(kind, steps)| walk(&diagram, *kind, steps));
}

#[test]
fn a_deletion_that_an_undo_brings_back_is_as_old_as_it_was() {
    let world = World::started();
    let add = json!({
        "amount": 100, "account": "Current", "title": "Corner shop", "category": "Food"
    });
    world.change("add_transaction", add).unwrap();
    let list = world.done("find_transactions", json!({"limit": 1}));
    let id = list["transactions"][0]["id"].as_i64().unwrap();
    let this = json!({"transaction": id});
    let first = world.today();
    world.change("delete_transaction", this.clone()).unwrap();
    let restored = world.change("restore_transaction", this.clone()).unwrap();
    world.wait(31);
    let again = world.change("delete_transaction", this.clone()).unwrap();
    assert_eq!(
        deleted_on(&world.transaction(id)),
        Some(first.plus_days(31).unwrap())
    );
    for change in [again, restored] {
        world.change("undo", json!({"change": change})).unwrap();
    }
    assert_eq!(deleted_on(&world.transaction(id)), Some(first));
    let refused = world.change("restore_transaction", this).unwrap_err();
    assert_eq!(refused.code, Code::Refused);
    assert!(refused.message.contains("more than 30 days ago"));
}
