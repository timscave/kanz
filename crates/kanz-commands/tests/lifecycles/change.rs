//! A change: made, taken back and put back, whatever was done since.

use std::collections::BTreeSet;
use std::sync::Arc;

use kanz_commands::Published;
use kanz_core::Id;
use kanz_ops::{Code, Problem};
use kanz_store::ApplicationKind;
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::diagram::{Diagram, OUTSIDE, walk_until};
use crate::everything::busy;
use crate::inputs::{Inputs, Rolls, Seen as _};
use crate::world::{At, World, at, rolls, same};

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
    AddCategory,
    /// Any transaction, to any category that it was never in.
    Move(At, At),
    /// Any change that stands, not only the last.
    Undo(At, Choice),
    /// A balancing change for any change that stands, taken out again right away. It leaves the budget as it
    /// was, and the change with a higher version than what was done since.
    BalanceAndBack(At),
    /// Any change that is undone.
    Redo(At),
    Wait(u8),
}

/// The writes whose changes lean on each other, the ones that do so most first.
const MAKES: [&str; 13] = [
    "add_transaction",
    "manage_setup",
    "edit_transaction",
    "manage_setup",
    "assign",
    "delete_transaction",
    "restore_transaction",
    "transfer",
    "reconcile",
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
        3 => (at(), choice).prop_map(|(at, choice)| Step::Undo(at, choice)),
        1 => at().prop_map(Step::BalanceAndBack),
        2 => at().prop_map(Step::Redo),
        1 => (1..40_u8).prop_map(Step::Wait),
    ]
}

/// Transactions that go from one new category to another, then balancing changes that are taken out again, and
/// undos. So most undos take several changes with them, and what was done last is often not what has the
/// highest version.
fn moves() -> impl Strategy<Value = Vec<Step>> {
    // History and the transactions have the newest first.
    let recent = || (0..u64::MAX / 3).prop_map(At);
    let move_one = prop_oneof![
        2 => Just(Step::AddCategory),
        1 => rolls().prop_map(|rolls| Step::Make("add_transaction", rolls)),
        4 => (recent(), at()).prop_map(|(one, to)| Step::Move(one, to)),
    ];
    let take_back = prop_oneof![
        3 => recent().prop_map(Step::BalanceAndBack),
        2 => recent().prop_map(|at| Step::Undo(at, Choice::UndoLater)),
        1 => recent().prop_map(Step::Redo),
    ];
    let steps = (
        prop::collection::vec(move_one, 2..10),
        prop::collection::vec(take_back, 1..8),
    );
    steps.prop_map(|(moves, back)| [moves, back].concat())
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
    let undone = taken_back(&told);
    assert_eq!(undone.last(), Some(&change), "the one named is last");
    // A balance that had to be lifted is not put back by putting its change back.
    if undone.len() < told.len() {
        return Ok(undone);
    }
    for one in undone.iter().rev() {
        world.done("redo", json!({"change": one}));
    }
    same(&before, &world.figures(), "putting them all back");
    world.told();
    world.done("undo", undo);
    same(&after, &world.figures(), "undoing them all again");
    let again: BTreeSet<_> = taken_back(&world.told()).into_iter().collect();
    let first: BTreeSet<_> = undone.iter().copied().collect();
    assert_eq!(again, first, "the changes that go again");
    Ok(undone)
}

/// The changes that were undone, in order.
fn taken_back(told: &[Arc<Published>]) -> Vec<Id> {
    let undone = told.iter().filter(|one| one.kind == ApplicationKind::Undo);
    undone.map(|one| one.change).collect()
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

/// The change whose balancing change is gone, when the redo of this one needs a transaction of that. By the log:
/// the first and the last that was done to the transaction are a balancing change and the redo that took it out.
fn lost_balance(world: &World, change: Id) -> Option<Id> {
    let store = world.commands.store();
    let sql = "WITH touched AS (
                   SELECT r.record_id, r.version, a.change_id, a.kind FROM application_rows r
                   JOIN applications a ON a.version = r.version WHERE r.entity = 'transaction'
               )
               SELECT first.change_id FROM changes c
               JOIN application_rows needed ON needed.version = c.version
                   AND needed.entity = 'transaction' AND needed.after IS NOT NULL
               JOIN touched first ON first.record_id = needed.record_id AND first.version =
                   (SELECT min(version) FROM touched WHERE record_id = needed.record_id)
               JOIN touched last ON last.record_id = needed.record_id AND last.version =
                   (SELECT max(version) FROM touched WHERE record_id = needed.record_id)
               WHERE c.id = ?1 AND c.applied = 0 AND first.kind = 'undo' AND last.kind = 'redo'
                   AND first.change_id = last.change_id";
    let mut of = store.connection().prepare(sql).unwrap();
    let of = of.query_map([change], |row| row.get(0)).unwrap();
    of.map(Result::unwrap).next()
}

/// Whether a transaction was in a category at any time, by the log.
fn was_in(world: &World, transaction: Id, category: Id) -> bool {
    let store = world.commands.store();
    let sql =
        "SELECT 1 FROM application_rows r, json_tree(coalesce(r.after, r.before), '$.lines') line
               WHERE r.entity = 'transaction' AND r.record_id = ?1
                   AND line.fullkey LIKE '%category%' AND line.atom = ?2";
    let mut was_in = store.connection().prepare(sql).unwrap();
    was_in.exists([transaction, category]).unwrap()
}

/// Does what the refusal of a change says: reverses the newest of the changes in the way. False when that is
/// one the budget made again by itself, or when nothing can be done.
fn clear_the_way(world: &World, change: Id, problem: &Problem, tries: &mut u32) -> bool {
    assert_eq!(problem.code, Code::Refused, "{problem}");
    if let Some(of) = lost_balance(world, change) {
        let named: Vec<_> = problem.changes.iter().map(|one| one.change).collect();
        assert_eq!(named, [of], "{problem}");
        assert!(problem.message.contains("is gone"), "{problem}");
        return false;
    }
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
    let next = problem.next.as_deref().unwrap();
    if next.contains("with a balancing change") {
        assert!(!seen.undone, "{problem}");
        let balance = json!({"change": newest.change, "choice": "balance"});
        return world.call("undo", balance).is_ok();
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
        if !clear_the_way(world, change, &problem, tries) {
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
        let pick = |at: &At, fits: fn(&Seen) -> bool| {
            let some: Vec<_> = history(&world).into_iter().filter(fits).collect();
            (!some.is_empty()).then(|| some[at.of(some.len())].id)
        };
        match step {
            Step::Make(name, rolls) => {
                let input = Inputs::new(&world, rolls).of(name);
                if world.change(name, input).is_ok() {
                    diagram.take(OUTSIDE, "Applied", "make a change");
                }
            }
            Step::AddCategory => {
                let name = format!("New {}", history(&world).len());
                let add = json!({
                    "action": "add", "what": "category", "name": name, "group": "Daily"
                });
                // Its group may be undone.
                let _ = world.change("manage_setup", add);
            }
            Step::Move(one, to) => {
                let transactions = world.numbers("transactions");
                let budget = world.commands.budget();
                // All of them may be undone.
                if transactions.is_empty() {
                    continue;
                }
                let one = transactions[one.of(transactions.len())];
                // When one comes back to where it was made, some undos name nothing (#355).
                let categories = budget.categories();
                let categories = categories.iter().map(|category| category.id);
                let fresh: Vec<_> = categories.filter(|to| !was_in(&world, one, *to)).collect();
                if fresh.is_empty() {
                    continue;
                }
                let to = fresh[to.of(fresh.len())];
                // Not every transaction has a category.
                let _ = world.change(
                    "edit_transaction",
                    json!({"transaction": one, "category": to}),
                );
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
            Step::BalanceAndBack(at) => {
                let Some(change) = pick(at, |one| one.can_undo) else {
                    continue;
                };
                let before = world.figures();
                let balance = json!({"change": change, "choice": "balance"});
                // Only a change that moved money has one.
                if world.call("undo", balance).is_ok() {
                    world.done("redo", json!({"change": change}));
                    same(&before, &world.figures(), "a balance that is taken out");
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

fn diagram() -> Diagram {
    let phone = "a change made offline waits for a phone client";
    Diagram::read(
        "cs",
        &[
            (OUTSIDE, "Queued", "offline phone", phone),
            ("Queued", "Applied", "sent when back online", phone),
            ("Queued", "Discarded", "discard it", phone),
            ("Discarded", "Queued", "bring it back", phone),
        ],
    )
}

#[test]
fn a_change_can_always_be_taken_back_and_put_back() {
    let diagram = diagram();
    let steps = prop::collection::vec(step(), 1..20);
    diagram.walk(120, steps, |steps| walk(&diagram, steps));
}

#[test]
fn an_undo_of_several_takes_the_same_again() {
    let diagram = diagram();
    // The one that failed, made every time.
    let add = Step::Make("add_transaction", vec![0; 16]);
    let to_the_new_one = Step::Move(At(0), At(u64::MAX));
    let back = Step::BalanceAndBack(At(1 << 61));
    let undo = Step::Undo(At(3 << 60), Choice::UndoLater);
    walk(
        &diagram,
        &[Step::AddCategory, add, to_the_new_one, back, undo],
    );
    walk_until(120, moves(), |steps| walk(&diagram, steps), Vec::new);
}

/// Walks of the first test that failed, and are made every time.
#[test]
fn what_is_in_the_way_is_named() {
    let make = |name, rolls: [u8; 16]| Step::Make(name, rolls.to_vec());
    let walks = [vec![
        make(
            "record_loan_payment",
            [0, 72, 116, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ),
        make(
            "delete_transaction",
            [0, 189, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ),
        Step::Undo(At(1_317_624_576_693_539_402), Choice::Balance),
        make(
            "add_transaction",
            [0, 0, 0, 0, 0, 1, 0, 0, 0, 39, 0, 19, 0, 0, 0, 0],
        ),
        make(
            "edit_transaction",
            [
                0, 9, 55, 0, 12, 120, 142, 156, 127, 179, 205, 6, 170, 233, 1, 234,
            ],
        ),
        Step::Undo(At(15_387_786_164_262_885_170), Choice::UndoLater),
        Step::Redo(At(1_339_917_749_508_332_067)),
    ]];
    let diagram = diagram();
    for steps in walks {
        walk(&diagram, &steps);
    }
}

/// Something done to one transaction, or to a change of it. There are few values, so they come back often.
#[derive(Clone, Debug)]
enum OnOne {
    Edit(&'static str, &'static str),
    Delete,
    Restore,
    /// The choice is made without being asked.
    Undo(At, Option<&'static str>),
    Redo(At),
}

fn on_one() -> impl Strategy<Value = OnOne> {
    let edit = prop_oneof![
        3 => Just(("amount", "80")),
        3 => Just(("amount", "90")),
        1 => Just(("category", "Food")),
        1 => Just(("category", "Fun")),
        1 => Just(("title", "Bakery")),
        1 => Just(("title", "Lunch")),
    ];
    let choice = prop_oneof![
        3 => Just(None),
        2 => Just(Some("balance")),
        1 => Just(Some("undo_later")),
    ];
    prop_oneof![
        5 => edit.prop_map(|(field, value)| OnOne::Edit(field, value)),
        1 => Just(OnOne::Delete),
        1 => Just(OnOne::Restore),
        5 => (at(), choice).prop_map(|(at, choice)| OnOne::Undo(at, choice)),
        1 => at().prop_map(OnOne::Redo),
    ]
}

/// What is done to one transaction, and undone in any order and in every way. The world looks after each step
/// that no change stands on a transaction that is gone. In the end the transaction goes, and nothing of it is left.
fn walk_on_one(steps: &[OnOne]) {
    let world = World::started();
    let start = world.figures();
    let added = world.done(
        "add_transaction",
        json!({"amount": 80, "account": "Current", "title": "Bakery", "category": "Food"}),
    );
    let one = json!({"transaction": added["record"]});
    let added = added["change"].as_i64().unwrap();
    let changes = |undone: bool| -> Vec<Id> {
        let all = history(&world).into_iter();
        let of_it = all.filter(|other| other.id >= added && other.undone == undone);
        of_it.map(|other| other.id).collect()
    };
    for step in steps {
        // Much of it is refused, such as an edit that changes nothing.
        let _ = match step {
            OnOne::Edit(field, value) => {
                let mut input = one.clone();
                input[field] = json!(value);
                world.call("edit_transaction", input)
            }
            OnOne::Delete => world.call("delete_transaction", one.clone()),
            OnOne::Restore => world.call("restore_transaction", one.clone()),
            OnOne::Undo(at, choice) => {
                let standing = changes(false);
                if standing.is_empty() {
                    continue;
                }
                let change = standing[at.of(standing.len())];
                world.call("undo", json!({"change": change, "choice": choice}))
            }
            OnOne::Redo(at) => {
                let undone = changes(true);
                if undone.is_empty() {
                    continue;
                }
                world.call("redo", json!({"change": undone[at.of(undone.len())]}))
            }
        };
    }
    // Put back first: it may be undone with a balancing change.
    if changes(true).contains(&added) {
        world.done("redo", json!({ "change": added }));
    }
    let all = json!({"change": added, "choice": "undo_later"});
    world.done("undo", all);
    same(&start, &world.figures(), "undoing all of it");
}

#[test]
fn nothing_stands_on_a_transaction_that_is_gone() {
    let steps = prop::collection::vec(on_one(), 1..12);
    walk_until(120, steps, |steps| walk_on_one(steps), Vec::new);
}

/// The walk of #350: an edit is undone with a balancing change, and another one gives the old amount back.
#[test]
fn a_balance_on_an_edit_goes_with_the_transaction() {
    walk_on_one(&[
        OnOne::Edit("amount", "90"),
        OnOne::Undo(At(0), Some("balance")),
        OnOne::Edit("amount", "80"),
        OnOne::Undo(At(u64::MAX), None),
    ]);
}
