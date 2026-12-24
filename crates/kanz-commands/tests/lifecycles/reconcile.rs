//! Matching an account to its real balance. Until it is confirmed, everything is a question: a dry
//! run or a refusal, and nothing has changed.

use kanz_ops::{Code, Problem};
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::diagram::{Diagram, OUTSIDE};
use crate::world::{World, milli, same};

#[derive(Clone, Debug)]
enum Step {
    /// Starts over, or enters the real balance: what the budget has cleared, and this much more.
    Enter(i64),
    /// Enters a transaction the bank has, which was missing.
    Fix,
    AddAdjustment,
    RemoveAdjustment,
    Confirm,
    Cancel,
    Undo,
    /// The bank goes on: something else clears there.
    Later(u8),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        5 => prop::sample::select(vec![0, 0, 25, -40]).prop_map(Step::Enter),
        2 => Just(Step::Fix),
        3 => Just(Step::AddAdjustment),
        1 => Just(Step::RemoveAdjustment),
        4 => Just(Step::Confirm),
        1 => Just(Step::Cancel),
        2 => Just(Step::Undo),
        1 => (0..20_u8).prop_map(Step::Later),
    ]
}

/// The account in units, as the bank would say it.
fn cleared(world: &World) -> i64 {
    milli(&world.account("Current")["cleared"]) / 1000
}

fn spend(world: &World, amount: i64, payee: &str) {
    let input = json!({
        "amount": amount, "account": "Current", "payee": payee, "category": "Food", "cleared": true
    });
    world.done("add_transaction", input);
}

/// What the screen asks while nothing is confirmed.
fn ask(world: &World, balance: i64, adjust: bool) -> Result<Value, Problem> {
    let input = json!({
        "account": "Current", "balance": balance, "adjust": adjust, "dry_run": true
    });
    world.call("reconcile", input)
}

/// How many transactions of the account are cleared or reconciled.
fn count(world: &World, state: &str) -> usize {
    let found = world.done(
        "find_transactions",
        json!({"account": "Current", "limit": 500}),
    );
    let all = found["transactions"].as_array().unwrap();
    all.iter().filter(|one| one["cleared"] == state).count()
}

fn walk(diagram: &Diagram, steps: &[Step]) {
    let world = World::started();
    spend(&world, 60, "Bakery");
    let mut state = OUTSIDE;
    // What was typed.
    let mut real = 0;
    // The figures when it was last asked: they stay so until it is confirmed.
    let mut before = world.figures();
    let mut confirmed = None;
    for step in steps {
        let from = state;
        match (step, state) {
            (Step::Enter(more), OUTSIDE | "Enter" | "Locked") => {
                if from == "Locked" {
                    // Another day, another balance. There is something new to match.
                    spend(&world, 15, "Shop");
                    before = world.figures();
                }
                if from != "Enter" {
                    diagram.take(OUTSIDE, "Enter", "start");
                }
                real = cleared(&world) + more;
                state = match ask(&world, real, false) {
                    Ok(answer) => {
                        assert_eq!(*more, 0);
                        assert_eq!(answer["effect"]["accounts"], json!([]));
                        diagram.take("Enter", "Match", "matches");
                        "Match"
                    }
                    Err(problem) => {
                        assert_eq!(problem.code, Code::Differs, "{problem}");
                        assert_ne!(*more, 0);
                        diagram.take("Enter", "Differs", "differs");
                        "Differs"
                    }
                };
            }
            (Step::Fix, "Differs") => {
                let has = cleared(&world);
                if real < has {
                    spend(&world, has - real, "Forgotten");
                } else {
                    let input = json!({
                        "amount": real - has, "account": "Current", "payee": "Refund",
                        "direction": "received", "cleared": true
                    });
                    world.done("add_transaction", input);
                }
                before = world.figures();
                diagram.take("Differs", "Enter", "check again");
                assert!(ask(&world, real, false).is_ok(), "it matches now");
                diagram.take("Enter", "Match", "matches");
                state = "Match";
            }
            (Step::AddAdjustment, "Differs") => {
                let answer = ask(&world, real, true).unwrap();
                let difference = (real - cleared(&world)) * 1000;
                let moved = &answer["effect"]["accounts"][0];
                assert_eq!(
                    milli(&moved["after"]) - milli(&moved["before"]),
                    difference,
                    "the adjustment is told before it is made"
                );
                diagram.take("Differs", "Adjust", "add an adjustment");
                state = "Adjust";
            }
            (Step::RemoveAdjustment, "Adjust") => {
                diagram.take("Adjust", "Differs", "remove the adjustment");
                assert_eq!(ask(&world, real, false).unwrap_err().code, Code::Differs);
                state = "Differs";
            }
            (Step::Confirm, "Match" | "Adjust") => {
                let adjust = from == "Adjust";
                let ready = world.ready();
                let difference = (real - cleared(&world)) * 1000;
                let input = json!({"account": "Current", "balance": real, "adjust": adjust});
                confirmed = Some(world.change("reconcile", input).unwrap());
                diagram.take(from, "Locked", "confirm");
                state = "Locked";
                let account = world.account("Current");
                assert_eq!(milli(&account["cleared"]), real * 1000);
                assert_eq!(account["reconciled"], json!(world.today()));
                assert_eq!(account["to_reconcile"], false);
                assert_eq!(count(&world, "cleared"), 0, "every one is locked");
                assert_eq!(
                    world.ready() - ready,
                    difference,
                    "it goes to Ready to assign"
                );
                continue;
            }
            // Not confirmed while it differs: it is asked, and nothing is written.
            (Step::Confirm, "Differs") => {
                let input = json!({"account": "Current", "balance": real});
                assert_eq!(world.refused("reconcile", input).code, Code::Differs);
            }
            (Step::Cancel, "Enter" | "Match" | "Differs" | "Adjust") => {
                diagram.take(from, OUTSIDE, "cancel");
                state = OUTSIDE;
            }
            (Step::Undo, "Locked") => {
                let change = confirmed.expect("it was confirmed");
                world.change("undo", json!({"change": change})).unwrap();
                diagram.take("Locked", "Enter", "undo the reconcile");
                state = "Enter";
                // In one step: unlocked, and without the adjustment.
                same(&before, &world.figures(), "undoing a reconcile");
            }
            (Step::Later(days), OUTSIDE) => {
                world.wait(*days);
                spend(&world, 15, "Shop");
                before = world.figures();
            }
            _ => continue,
        }
        if state != "Locked" {
            same(&before, &world.figures(), "asking");
        }
    }
    if state == "Enter" {
        diagram.take("Enter", OUTSIDE, "cancel");
    }
}

#[test]
fn a_reconcile_changes_nothing_until_it_is_confirmed() {
    let diagram = Diagram::read("rec", &[]);
    let steps = prop::collection::vec(step(), 1..20);
    diagram.walk(200, steps, |steps| walk(&diagram, steps));
}
