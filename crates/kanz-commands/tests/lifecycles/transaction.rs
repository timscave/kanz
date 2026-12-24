//! A transaction: entered, cleared, reconciled, deleted and restored.

use kanz_core::Id;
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
    /// Marked, or by editing it.
    Clear(bool),
    Unclear(bool),
    Reconcile,
    Unlock,
    Delete {
        unlock: bool,
    },
    Restore,
    Wait(u8),
    Amount {
        unlock: bool,
    },
    Memo,
    /// Any change made on it, not only the last.
    Undo(Index),
    Redo(Index),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => any::<bool>().prop_map(Step::Clear),
        1 => any::<bool>().prop_map(Step::Unclear),
        3 => Just(Step::Reconcile),
        1 => Just(Step::Unlock),
        2 => any::<bool>().prop_map(|unlock| Step::Delete { unlock }),
        2 => Just(Step::Restore),
        1 => (1..40_u8).prop_map(Step::Wait),
        2 => any::<bool>().prop_map(|unlock| Step::Amount { unlock }),
        1 => Just(Step::Memo),
        3 => any::<Index>().prop_map(Step::Undo),
        2 => any::<Index>().prop_map(Step::Redo),
    ]
}

/// What a step does to a transaction in a state.
enum Expected {
    /// By these transitions of the diagram, one after the other.
    Goes(&'static [(&'static str, &'static str)]),
    /// It changes, and stays in its state.
    Stays,
    Refused(Code),
}
use Expected::{Goes, Refused, Stays};

const UNLOCK: (&str, &str) = ("Cleared", "unlock");

fn expected(step: &Step, state: &str, can_restore: bool) -> Expected {
    match (step, state) {
        (Step::Clear(_), "Uncleared") => Goes(&[("Cleared", "mark cleared")]),
        (Step::Unclear(_), "Cleared") => Goes(&[("Uncleared", "unmark")]),
        (Step::Unclear(true), "Reconciled") => Refused(Code::Locked),
        (Step::Unlock, "Reconciled") => Goes(&[UNLOCK]),
        (Step::Delete { .. }, "Uncleared" | "Cleared") => Goes(&[("Deleted", "delete")]),
        // Both in one call: the question is asked once.
        (Step::Delete { unlock: true }, "Reconciled") => Goes(&[UNLOCK, ("Deleted", "delete")]),
        (Step::Amount { unlock: true }, "Reconciled") => Goes(&[UNLOCK]),
        (Step::Delete { .. } | Step::Amount { .. }, "Reconciled") => Refused(Code::Locked),
        (Step::Restore, "Deleted") if can_restore => Goes(&[("Uncleared", "restore")]),
        (Step::Amount { .. }, "Uncleared" | "Cleared") => Stays,
        (Step::Memo, "Uncleared" | "Cleared" | "Reconciled") => Stays,
        _ => Refused(Code::Refused),
    }
}

fn state(view: &Value) -> &'static str {
    match view["cleared"].as_str().unwrap() {
        _ if !view["deleted"].is_null() => "Deleted",
        "uncleared" => "Uncleared",
        "cleared" => "Cleared",
        _ => "Reconciled",
    }
}

/// What an undo can change of it. The rest of a view follows the day.
fn facts(view: &Value) -> Value {
    json!([
        view["cleared"],
        view["deleted"],
        view["amount"],
        view["memo"],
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
            "amount": 100, "account": "Current", "payee": "Corner shop", "category": "Food"
        }),
        Kind::Split => json!({
            "amount": 100, "account": "Current", "payee": "Corner shop",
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
    diagram.take(OUTSIDE, "Uncleared", "add");
    let mut now = world.transaction(id);
    assert_eq!(state(&now), "Uncleared");

    let mut made: Vec<Made> = vec![];
    let mut deleted = world.today();
    for (turn, step) in steps.iter().enumerate() {
        let from = state(&now);
        let written = match step {
            Step::Clear(edit) | Step::Unclear(edit) => {
                let cleared = matches!(step, Step::Clear(_));
                if *edit {
                    world.change(
                        "edit_transaction",
                        json!({"transaction": id, "cleared": cleared}),
                    )
                } else {
                    world.change(
                        "mark_cleared",
                        json!({"transactions": [id], "cleared": cleared}),
                    )
                }
            }
            Step::Reconcile => {
                let balance = milli(&world.account("Current")["cleared"]) / 1000;
                let input = json!({"account": "Current", "balance": balance});
                // It locks the others too, so it may change something whatever this one is.
                let written = world.change("reconcile", input);
                if from != "Cleared" {
                    now = world.transaction(id);
                    assert_eq!(state(&now), from);
                    continue;
                }
                written
            }
            Step::Unlock => world.change(
                "edit_transaction",
                json!({"transaction": id, "unlock": true}),
            ),
            Step::Delete { unlock } => world.change(
                "delete_transaction",
                json!({"transaction": id, "unlock": unlock}),
            ),
            Step::Restore => world.change("restore_transaction", json!({"transaction": id})),
            Step::Wait(days) => {
                world.wait(*days);
                continue;
            }
            Step::Amount { unlock } => {
                let amount = 101 + turn;
                let mut input = json!({"transaction": id, "amount": amount, "unlock": unlock});
                if matches!(kind, Kind::Split) {
                    input["splits"] = json!([
                        {"category": "Fun", "amount": 50},
                        {"category": "Food", "amount": amount - 50}
                    ]);
                }
                world.change("edit_transaction", input)
            }
            Step::Memo => world.change(
                "edit_transaction",
                json!({"transaction": id, "memo": format!("Memo {turn}")}),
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
                    } else if from == "Reconciled" && state(&one.after) != "Reconciled" {
                        // A lock is not gone round by taking back what came before it.
                        assert_ne!(state(&after), "Deleted", "{name} of a locked one");
                        assert_eq!(after["amount"], now["amount"], "{name} of a locked one");
                    }
                    (one.applied, one.before, one.after) = (!undo, now, after.clone());
                }
                now = after;
                continue;
            }
        };
        let days = world.today().days_since_epoch() - deleted.days_since_epoch();
        let after = world.transaction(id);
        match expected(step, from, days <= 30) {
            _ if matches!(step, Step::Reconcile) => {
                diagram.take(from, "Reconciled", "reconcile");
                assert_eq!(state(&after), "Reconciled");
            }
            Goes(path) => {
                let mut at = from;
                for &(to, words) in path {
                    diagram.take(at, to, words);
                    at = to;
                }
                assert_eq!(state(&after), at, "after {step:?} from {from}");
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
        if state(&after) == "Deleted" {
            deleted = world.today();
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
            ("Fix", "Uncleared", "keep", phone),
            ("Fix", "Deleted", "discard", phone),
        ],
    );
    let kind = prop_oneof![Just(Kind::Plain), Just(Kind::Split), Just(Kind::Transfer)];
    let steps = (kind, prop::collection::vec(step(), 1..16));
    diagram.walk(120, steps, |(kind, steps)| walk(&diagram, *kind, steps));
}
