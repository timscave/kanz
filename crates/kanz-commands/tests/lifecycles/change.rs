//! A change: made, taken back and put back, whatever was done since.

use std::collections::BTreeSet;

use kanz_core::Id;
use kanz_ops::{Code, Problem};
use kanz_store::ApplicationKind;
use proptest::prelude::*;
use proptest::sample::Index;
use serde_json::{Value, json};

use crate::diagram::{Diagram, OUTSIDE};
use crate::everything::busy;
use crate::inputs::{Inputs, Rolls, rolls};
use crate::world::{World, same};

/// What to do when later changes depend on the one to undo.
#[derive(Clone, Copy, Debug)]
enum Choice {
    Keep,
    UndoLater,
    Balance,
}

#[derive(Clone, Debug)]
enum Step {
    Make(&'static str, Rolls),
    /// Any change that stands, not only the last.
    Undo(Index, Choice),
    /// Any change that is undone.
    Redo(Index),
    Wait(u8),
}

/// The writes whose changes lean on each other, the ones that do so most first.
const MAKES: [&str; 14] = [
    "add_transaction",
    "manage_setup",
    "edit_transaction",
    "manage_setup",
    "assign",
    "delete_transaction",
    "restore_transaction",
    "transfer",
    "reconcile",
    "mark_cleared",
    "set_goal",
    "set_loan",
    "record_loan_payment",
    "set_note",
];

fn step() -> impl Strategy<Value = Step> {
    let choice = prop_oneof![
        1 => Just(Choice::Keep),
        2 => Just(Choice::UndoLater),
        2 => Just(Choice::Balance)
    ];
    prop_oneof![
        5 => (prop::sample::select(&MAKES[..]), rolls())
            .prop_map(|(name, rolls)| Step::Make(name, rolls)),
        3 => (any::<Index>(), choice).prop_map(|(at, choice)| Step::Undo(at, choice)),
        2 => any::<Index>().prop_map(Step::Redo),
        1 => (1..40_u8).prop_map(Step::Wait),
    ]
}

/// Undoes a change with those that depend on it, puts them all back, and undoes them again.
/// Answers with every change it took back.
fn undo_with_later(world: &World, change: Id) -> Result<Vec<Id>, Problem> {
    let undo = json!({"change": change, "choice": "undo_later"});
    let before = world.figures();
    world.told();
    world.call("undo", undo.clone())?;
    let told = world.told();
    let after = world.figures();
    let undone: Vec<_> = told
        .iter()
        .filter(|one| one.kind == ApplicationKind::Undo)
        .map(|one| one.change)
        .collect();
    assert_eq!(undone.last(), Some(&change), "the one named is last");
    // A balance that had to be lifted is not put back by putting its change back.
    if undone.len() < told.len() {
        return Ok(undone);
    }
    for one in undone.iter().rev() {
        world.done("redo", json!({"change": one}));
    }
    same(&before, &world.figures(), "putting them all back");
    world.done("undo", undo);
    same(&after, &world.figures(), "undoing them all again");
    Ok(undone)
}

/// Whether a change stands and may be taken back, or is undone and may be put back.
struct Seen {
    id: Id,
    undone: bool,
    can_undo: bool,
}

fn history(world: &World) -> Vec<Seen> {
    let history = world.done("list_changes", json!({"limit": 500}));
    let seen = |one: &Value| Seen {
        id: one["id"].as_i64().unwrap(),
        undone: one["undone"].as_bool().unwrap(),
        can_undo: one["can_undo"].as_bool().unwrap(),
    };
    history["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(seen)
        .collect()
}

/// Does what a refusal says: reverses the newest of the changes in the way. False when that is one
/// the budget made again by itself.
fn clear_the_way(world: &World, problem: &Problem, tries: &mut u32) -> bool {
    assert_eq!(problem.code, Code::Refused, "{problem}");
    assert!(*tries > 0, "no end to it: {problem}");
    *tries -= 1;
    let Some(newest) = problem.changes.first() else {
        panic!("nothing to do about it: {problem}");
    };
    let mut history = history(world).into_iter();
    let seen = history.find(|one| one.id == newest.change).unwrap();
    if !seen.undone && !seen.can_undo {
        assert_eq!(problem.next, None);
        return false;
    }
    let name = if seen.undone { "redo" } else { "undo" };
    bring(world, name, newest.change, tries)
}

/// Undoes or redoes a change, whatever has to be cleared out of the way before.
fn bring(world: &World, name: &str, change: Id, tries: &mut u32) -> bool {
    let mut input = json!({"change": change});
    if name == "undo" {
        input["choice"] = json!("undo_later");
    }
    while let Err(problem) = world.call(name, input.clone()) {
        if !clear_the_way(world, &problem, tries) {
            return false;
        }
        // Clearing the way may have done it.
        let mut history = history(world).into_iter();
        if history.any(|one| one.id == change && one.undone == (name == "undo")) {
            return true;
        }
    }
    true
}

fn undone_now(world: &World) -> BTreeSet<Id> {
    let undone = history(world).into_iter().filter(|one| one.undone);
    undone.map(|one| one.id).collect()
}

/// How many refusals in a row are followed.
const TRIES: u32 = 30;

fn walk(diagram: &Diagram, steps: &[Step]) {
    let world = busy();
    // The changes that are undone.
    let mut undone: BTreeSet<Id> = BTreeSet::new();
    for step in steps {
        let pick = |at: &Index, fits: fn(&Seen) -> bool| {
            let some: Vec<_> = history(&world).into_iter().filter(fits).collect();
            (!some.is_empty()).then(|| at.get(&some).id)
        };
        match step {
            Step::Make(name, rolls) => {
                let input = Inputs::new(&world, rolls).of(name);
                if world.change(name, input).is_ok() {
                    diagram.take(OUTSIDE, "Applied", "make a change");
                }
            }
            Step::Wait(days) => world.wait(*days),
            Step::Undo(at, choice) => {
                let Some(change) = pick(at, |one| one.can_undo) else {
                    continue;
                };
                let Err(problem) = world.change("undo", json!({"change": change})) else {
                    diagram.take("Applied", "Undone", "undo");
                    undone.insert(change);
                    continue;
                };
                // It is never a dead end: the changes in the way are named, with what to do.
                assert!(problem.changes.iter().all(|one| one.change != change));
                if problem.code != Code::NeedsChoice {
                    let back = bring(&world, "undo", change, &mut TRIES.clone());
                    undone = undone_now(&world);
                    assert_eq!(back, undone.contains(&change));
                    continue;
                }
                assert!(!problem.changes.is_empty());
                diagram.take("Applied", "Resolve", "depend on it");
                match choice {
                    Choice::Keep => diagram.take("Resolve", "Applied", "keep it"),
                    Choice::UndoLater => match undo_with_later(&world, change) {
                        Ok(all) => {
                            diagram.take("Resolve", "Undone", "undo them too");
                            undone.extend(all);
                        }
                        Err(_) => {
                            let back = bring(&world, "undo", change, &mut TRIES.clone());
                            undone = undone_now(&world);
                            assert_eq!(back, undone.contains(&change));
                        }
                    },
                    Choice::Balance => {
                        let balance = json!({"change": change, "choice": "balance"});
                        // Only a change that moved money has one.
                        if world.change("undo", balance).is_ok() {
                            diagram.take("Resolve", "Undone", "balancing change");
                            undone.insert(change);
                        }
                    }
                }
            }
            Step::Redo(at) => {
                let Some(change) = pick(at, |one| one.undone) else {
                    continue;
                };
                if world.change("redo", json!({"change": change})).is_ok() {
                    diagram.take("Undone", "Applied", "redo");
                    undone.remove(&change);
                } else {
                    let back = bring(&world, "redo", change, &mut TRIES.clone());
                    undone = undone_now(&world);
                    assert_ne!(back, undone.contains(&change));
                }
            }
        }
        for one in history(&world) {
            assert_eq!(one.undone, undone.contains(&one.id), "change {}", one.id);
        }
    }
}

#[test]
fn a_change_can_always_be_taken_back_and_put_back() {
    let phone = "a change made offline waits for a phone client";
    let diagram = Diagram::read(
        "cs",
        &[
            (OUTSIDE, "Queued", "offline phone", phone),
            ("Queued", "Applied", "sent when back online", phone),
            ("Queued", "Discarded", "discard it", phone),
            ("Discarded", "Queued", "bring it back", phone),
        ],
    );
    let steps = prop::collection::vec(step(), 1..20);
    diagram.walk(120, steps, |steps| walk(&diagram, steps));
}
