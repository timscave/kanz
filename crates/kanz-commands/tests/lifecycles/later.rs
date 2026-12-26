//! Changes that are made on a copy while its main server is away, and sent to it later: with the
//! real numbers in the place of the temporary ones (R21), and on the day they were made (R19, R32).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kanz_commands::{
    ALL, NoRealNumber, Numbered, Operation, Published, SqlLedger, operation, renumber,
    temporary_numbers,
};
use kanz_core::{Change, Date, Id};
use kanz_ops::{Code, Context};
use kanz_store::REAL_NUMBERS_END;
use proptest::prelude::*;
use proptest::sample::Index;
use serde_json::{Value, json};

use crate::diagram::walk_until;
use crate::everything::busy;
use crate::inputs::{Inputs, Rolls};
use crate::world::{DEVICE, World, rolls};

#[derive(Clone, Debug)]
enum Step {
    Write(Index, Rolls),
    Undo(Rolls),
    Wait(u8),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        12 => (any::<Index>(), rolls()).prop_map(|(at, rolls)| Step::Write(at, rolls)),
        3 => rolls().prop_map(Step::Undo),
        3 => (1..40_u8).prop_map(Step::Wait),
    ]
}

/// A change that waits to be sent, as the queue keeps it.
struct Waiting {
    operation: &'static Operation,
    /// With the temporary numbers it had.
    input: Value,
    made_on: Date,
    made_at: i64,
    answer: Value,
    /// The interest there was on the copy, up to that month.
    interest: Vec<(String, i64)>,
}

/// The records a change made, in order.
fn made(answer: &Value) -> Vec<Id> {
    let patch: Vec<Change> = serde_json::from_value(answer["patch"].clone()).unwrap();
    made_by(&patch)
}

fn made_by(patch: &[Change]) -> Vec<Id> {
    let is_new = |one: &&Change| match one {
        Change::Account(one) => one.before.is_none(),
        Change::Group(one) => one.before.is_none(),
        Change::Category(one) => one.before.is_none(),
        Change::Transaction(one) => one.before.is_none(),
        _ => false,
    };
    patch.iter().filter(is_new).map(Change::id).collect()
}

/// Notes that what has a temporary number here has a real one there.
fn pair(real: &mut BTreeMap<Id, Id>, here: Id, there: Id) {
    if Numbered::temporary(here).is_none() {
        assert_eq!(here, there, "both had it before");
        return;
    }
    assert!(there <= REAL_NUMBERS_END, "{there} is no real number");
    let before = real.insert(here, there);
    assert!(before.is_none_or(|before| before == there), "{here} is two");
}

/// No whole number in an input is a temporary one, wherever it stands.
fn all_real(input: &Value) -> bool {
    match input {
        Value::Number(number) => number.as_i64().is_none_or(|one| one <= REAL_NUMBERS_END),
        Value::Array(all) => all.iter().all(all_real),
        Value::Object(fields) => fields.values().all(all_real),
        _ => true,
    }
}

/// The same with the real numbers, wherever they stand.
fn with_real(value: &mut Value, real: &BTreeMap<Id, Id>) {
    match value {
        Value::Number(number) => {
            if let Some(real) = number.as_i64().and_then(|one| real.get(&one)) {
                *value = json!(real);
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|one| with_real(one, real)),
        Value::Object(fields) => fields.values_mut().for_each(|one| with_real(one, real)),
        _ => {}
    }
}

/// Makes the changes on a copy.
fn make(copy: &World, steps: &[Step], done: &RefCell<BTreeSet<&'static str>>) -> Vec<Waiting> {
    let writes: Vec<_> = ALL.iter().filter(|one| one.writes()).collect();
    let mut waiting = Vec::new();
    for step in steps {
        let (operation, rolls) = match step {
            Step::Write(at, rolls) => (*at.get(&writes), rolls),
            Step::Undo(rolls) => (operation("undo").unwrap(), rolls),
            Step::Wait(days) => {
                copy.wait(*days);
                continue;
            }
        };
        let name = operation.name();
        let mut input = Inputs::new(copy, rolls).of(name);
        let interest = interest(copy);
        if !temporary_numbers(operation, &input).is_disjoint(&interest) {
            // Refused on a copy, since the main server has its own (R33). It would be found here.
            let refused = renumber(operation, &input, &BTreeMap::new()).unwrap_err();
            assert!(!refused.0.is_disjoint(&interest));
            continue;
        }
        let mut asked = input.clone();
        asked["patch"] = json!(true);
        let Ok(answer) = copy.call(name, asked) else {
            continue;
        };
        if matches!(name, "undo" | "redo") {
            // The exact input says which one (R18).
            input["change"] = answer["change"].clone();
        }
        done.borrow_mut().insert(name);
        waiting.push(Waiting {
            operation,
            input,
            made_on: copy.today(),
            made_at: copy.commands.clock().now().at,
            answer,
            interest: interest_up_to(copy, copy.today()),
        });
        if interest_is_due(copy) {
            // A loan that is back, for example. The budget adds it on the next day.
            copy.wait(1);
        }
    }
    waiting
}

fn interest_is_due(world: &World) -> bool {
    let budget = world.commands.budget();
    let store = world.commands.store();
    let ledger = SqlLedger(store.connection());
    let context = Context {
        budget: &budget,
        ledger: &ledger,
        today: world.today(),
        made_before: false,
        next_id: store.next_id(),
    };
    let mut loans = budget.loans();
    loans.any(|loan| kanz_ops::writes::interest(loan, &context).is_some())
}

/// The numbers of the interest that the budget added itself, and of the changes that did.
fn interest(world: &World) -> BTreeSet<Id> {
    let store = world.commands.store();
    let sql = "SELECT a.record_id, c.id FROM changes c JOIN applications a ON a.change_id = c.id
               WHERE c.automatic AND a.kind = 'do'";
    let mut found = store.connection().prepare(sql).unwrap();
    let rows = found
        .query_map([], |row| Ok([row.get(0)?, row.get(1)?]))
        .unwrap();
    rows.flat_map(Result::unwrap).collect()
}

/// The day and the amount of the interest up to the month of a day.
fn interest_up_to(world: &World, day: Date) -> Vec<(String, i64)> {
    let store = world.commands.store();
    let sql = "SELECT date, amount FROM transactions
               WHERE kind = 'interest' AND deleted IS NULL AND date <= ?1 ORDER BY 1, 2";
    let mut found = store.connection().prepare(sql).unwrap();
    let last = day.month().last_day().to_string();
    let rows = found
        .query_map([last], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    rows.map(Result::unwrap).collect()
}

/// What each says it did, one change after the other, with the real numbers in the place of the
/// temporary ones.
fn same_story(copy: &[Arc<Published>], main: &[Arc<Published>]) {
    let story = |all: &[Arc<Published>]| -> Vec<_> {
        all.iter().map(|one| (one.kind, one.did.clone())).collect()
    };
    assert_eq!(story(copy), story(main));
    let mut real = BTreeMap::new();
    for (here, there) in copy.iter().zip(main) {
        pair(&mut real, here.change, there.change);
        let made = (made_by(&here.patch), made_by(&there.patch));
        assert_eq!(made.0.len(), made.1.len(), "{}", here.did);
        for (here, there) in made.0.into_iter().zip(made.1) {
            pair(&mut real, here, there);
        }
        let mut patch = serde_json::to_value(&here.patch).unwrap();
        with_real(&mut patch, &real);
        assert_eq!(patch, serde_json::to_value(&there.patch).unwrap());
    }
}

/// Sends what waits, in its order. The clock of the main server is `ahead` days before the one of the
/// copy when each was made: some when it comes later, none or less when time zones are apart.
fn send(main: &World, waiting: &[Waiting], ahead: i32) {
    let mut real = BTreeMap::new();
    for one in waiting {
        let name = one.operation.name();
        let known: BTreeSet<Id> = real.keys().copied().collect();
        let needed = temporary_numbers(one.operation, &one.input);
        assert!(needed.is_subset(&known), "{name}: {needed:?} in {known:?}");
        if let Some(lost) = needed.first() {
            // Without the real number it is found before anything is sent.
            let mut without = real.clone();
            without.remove(lost);
            let refused = renumber(one.operation, &one.input, &without);
            assert_eq!(refused, Err(NoRealNumber(BTreeSet::from([*lost]))));
        }
        let mut input = renumber(one.operation, &one.input, &real).unwrap();
        assert!(all_real(&input), "{name} {input}");
        input["made_at"] = json!(one.made_at);
        input["made_on"] = json!(one.made_on);
        input["patch"] = json!(true);
        main.go_to(one.made_on.plus_days(ahead).unwrap());
        // A payment that comes later leaves the interest of the months since as it is (R32), so the
        // balance of those months can be another one here.
        let other_interest = || interest_up_to(main, one.made_on) != one.interest;
        let answer = match main.call_as(DEVICE, name, input) {
            Ok(answer) => answer,
            Err(problem) if ahead > 0 => {
                // The interest came before it here, so it may not fit any more.
                assert_ne!(problem.code, Code::Internal, "{name}: {problem}");
                if problem.code == Code::Differs {
                    assert!(other_interest(), "{problem}");
                }
                return;
            }
            Err(problem) => panic!("{name}: {problem}"),
        };
        let (here, there) = (made(&one.answer), made(&answer));
        if ahead > 0 && here.len() != there.len() {
            assert!(other_interest(), "{name}: {here:?} and {there:?}");
            return;
        }
        assert_eq!(here.len(), there.len(), "{name}");
        for (here, there) in here.into_iter().zip(there) {
            pair(&mut real, here, there);
        }
        let change = |answer: &Value| answer["change"].as_i64().unwrap();
        pair(&mut real, change(&one.answer), change(&answer));
    }
}

fn walk(done: &RefCell<BTreeSet<&'static str>>, ahead: i32, steps: &[Step]) {
    let (copy, main) = (busy(), busy());
    copy.told();
    main.told();
    copy.away();
    let waiting = make(&copy, steps, done);
    send(&main, &waiting, ahead);
    if ahead <= 0 {
        // The interest since the last change.
        main.go_to(copy.today());
        same_story(&copy.told(), &main.told());
    }
    main.opens_the_same();
}

/// The main server is as far as a time zone can be apart, on the same day, or gets them later.
#[test]
fn changes_made_on_a_copy_are_the_same_on_the_main_server() {
    let done = RefCell::new(BTreeSet::new());
    // The budget is there already.
    let expected = |one: &&Operation| one.writes() && one.name() != "start_budget";
    let missing = || {
        ALL.iter()
            .filter(expected)
            .map(|one| one.name())
            .filter(|name| !done.borrow().contains(name))
            .map(str::to_owned)
            .collect()
    };
    let steps = (
        prop::sample::select(vec![-2, -1, 0, 0, 1, 3, 40]),
        prop::collection::vec(step(), 1..24),
    );
    walk_until(
        60,
        steps,
        |(ahead, steps)| walk(&done, *ahead, steps),
        missing,
    );
}
