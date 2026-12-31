//! A walk over every operation of the registry, whatever the order and whether or not it makes
//! sense, with undo and redo in it.

use std::cell::RefCell;
use std::collections::BTreeSet;

use kanz_commands::ALL;
use kanz_ops::Code;
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::diagram::walk_until;
use crate::inputs::{Inputs, Rolls};
use crate::world::{Touch, World, rolls};

#[derive(Clone, Debug)]
enum Step {
    /// Any write, by its name, so that a walk that failed can be written down as it was printed.
    Write(&'static str, Rolls),
    Setup(Rolls),
    Undo(Rolls),
    Wait(u8),
    /// Somebody touches the file, and what happens after it.
    Touch(Touch, u8),
}

fn step() -> impl Strategy<Value = Step> {
    let writes = ALL.iter().filter(|one| one.writes());
    let name = prop::sample::select(writes.map(|one| one.name()).collect::<Vec<_>>());
    prop_oneof![
        12 => (name, rolls()).prop_map(|(name, rolls)| Step::Write(name, rolls)),
        3 => rolls().prop_map(Step::Setup),
        3 => rolls().prop_map(Step::Undo),
        1 => (1..40_u8).prop_map(Step::Wait),
    ]
}

fn touch() -> impl Strategy<Value = Step> {
    let how = [Touch::Now, Touch::Back, Touch::Copied, Touch::CopiedBack];
    (prop::sample::select(how.to_vec()), any::<u8>()).prop_map(|(how, then)| Step::Touch(how, then))
}

/// A budget with something for every operation: loans, a goal, an overspent category.
pub fn busy() -> World {
    let world = World::started();
    for (name, input) in [
        (
            "manage_setup",
            json!({
                "action": "add", "what": "account", "name": "Car loan", "balance": 5000,
                "loan": {
                    "kind": "interest", "rate": 6, "payment": 900, "payment_day": 15,
                    "category": "Debt"
                }
            }),
        ),
        (
            "manage_setup",
            json!({
                "action": "add", "what": "account", "name": "Lent to a friend", "balance": 800,
                "loan": {"kind": "lent"}
            }),
        ),
        (
            "set_goal",
            json!({"category": "Camera", "amount": 1200, "by": world.today().month().plus(5)}),
        ),
        (
            "add_transaction",
            json!({"amount": 80, "account": "Cash", "title": "Bakery", "category": "Fun"}),
        ),
        ("assign", json!({"category": "Food", "amount": 400})),
    ] {
        world.done(name, input);
    }
    world
}

fn walk(done: &RefCell<BTreeSet<&'static str>>, mut world: World, steps: &[Step]) {
    for step in steps {
        let (name, rolls) = match step {
            Step::Write(name, rolls) => (*name, rolls),
            Step::Setup(rolls) => ("manage_setup", rolls),
            Step::Undo(rolls) => ("undo", rolls),
            Step::Wait(days) => {
                world.wait(*days);
                continue;
            }
            Step::Touch(how, then) => {
                world = world.touched(*how, *then);
                continue;
            }
        };
        let inputs = Inputs::new(&world, rolls);
        let input = inputs.of(name);
        if write(&world, &inputs, name, input) {
            done.borrow_mut().insert(name);
        }
    }
    read_everything(&world, &mut done.borrow_mut());
    world.opens_the_same();
}

/// Whether the write was done and not refused.
fn write(world: &World, inputs: &Inputs<'_>, name: &str, mut input: Value) -> bool {
    let dry = inputs.rarely(3).then(|| {
        let mut input = input.clone();
        input["dry_run"] = json!(true);
        let version = world.commands.budget().version;
        let dry = world.call(name, input);
        assert_eq!(world.commands.budget().version, version, "a dry run");
        dry
    });
    // What is taken back and put back is exact, whatever it was. An undo of several is several
    // changes, so it has no one way back.
    let answer = if inputs.rarely(3) && input["choice"] != "undo_later" {
        if let Err(problem) = world.change(name, input.clone()) {
            Err(problem)
        } else {
            return true;
        }
    } else {
        let twice = inputs.rarely(4);
        if twice {
            input["idempotency_key"] = json!(format!("{}", world.commands.budget().version));
        }
        let answer = world.call(name, input.clone());
        if twice && answer.is_ok() {
            let version = world.commands.budget().version;
            assert_eq!(world.call(name, input), answer, "sent again");
            assert_eq!(world.commands.budget().version, version, "done once");
        }
        answer
    };
    match (dry, &answer) {
        (Some(Ok(dry)), Ok(answer)) => {
            assert_eq!(
                (&dry["did"], &dry["effect"]),
                (&answer["did"], &answer["effect"]),
                "a dry run tells what is done"
            );
        }
        (Some(Err(dry)), Err(problem)) => assert_eq!(&dry, problem),
        (Some(dry), _) => panic!("{name}: {answer:?}, and the dry run {dry:?}"),
        (None, _) => {}
    }
    if let Ok(answer) = &answer {
        world.done("get_change", json!({"change": answer["change"]}));
    }
    answer.is_ok()
}

/// Every read answers, whatever became of the budget.
fn read_everything(world: &World, done: &mut BTreeSet<&'static str>) {
    let budget = world.commands.budget();
    let account = budget.accounts().first().map(|one| one.id);
    let category = budget.categories().first().map(|one| one.id);
    let loan = budget.loans().next().map(|one| one.account);
    for one in ALL.iter().filter(|one| !one.writes()) {
        let input = match one.name() {
            "get_category" => json!({"category": category}),
            "get_loan" => json!({"loan": loan, "extra": 50}),
            "get_change" => json!({"change": 1}),
            "search" => json!({"text": "o"}),
            "explain" => json!({"account": account}),
            _ => json!({}),
        };
        let there = match one.name() {
            "get_category" => category.is_some(),
            "get_loan" => loan.is_some(),
            "get_change" => budget.version > 0,
            _ => true,
        };
        if !there {
            continue;
        }
        match world.call(one.name(), input) {
            Ok(_) => {
                done.insert(one.name());
            }
            Err(problem) => assert_eq!(problem.code, Code::NotSetUp, "{problem}"),
        }
    }
}

#[test]
fn any_operations_in_any_order_leave_a_sound_budget() {
    let done = RefCell::new(BTreeSet::new());
    let missing = || {
        ALL.iter()
            .map(|one| one.name())
            .filter(|name| !done.borrow().contains(name))
            .map(str::to_owned)
            .collect()
    };
    let steps = (
        prop::bool::weighted(0.1),
        prop::collection::vec(step(), 1..24),
    );
    walk_until(
        200,
        steps,
        |(fresh, steps)| {
            let world = if *fresh { World::empty() } else { busy() };
            walk(&done, world, steps);
        },
        missing,
    );
}

/// Somebody touches the file at any moment, or copies the very same over it. That is no other budget,
/// whatever was done before.
#[test]
fn a_file_that_is_only_touched_loses_nothing() {
    let steps = (
        prop::bool::weighted(0.2),
        prop::collection::vec(prop_oneof![4 => step(), 1 => touch()], 1..24),
        touch(),
    );
    let done = RefCell::default();
    let walk = |(fresh, steps, last): &(bool, Vec<Step>, Step)| {
        let world = if *fresh { World::empty() } else { busy() };
        let steps: Vec<_> = steps.iter().chain([last]).cloned().collect();
        walk(&done, world, &steps);
    };
    walk_until(24, steps, walk, Vec::new);
}

/// Walks of the test above that failed, and are made every time. In both the car loan is taken back and put back
/// in a month that began since, so its interest of that month is due when Kanz starts again.
#[test]
fn a_loan_that_is_put_back_before_a_touch_loses_nothing() {
    let write = |name, rolls: [u8; 16]| Step::Write(name, rolls.to_vec());
    let undo = |rolls: [u8; 16]| Step::Undo(rolls.to_vec());
    let walks = [
        vec![
            write(
                "pin_category",
                [
                    0, 13, 16, 55, 55, 180, 205, 48, 17, 174, 163, 84, 198, 107, 208, 123,
                ],
            ),
            undo([
                110, 125, 108, 18, 75, 213, 159, 15, 103, 135, 158, 12, 227, 60, 112, 215,
            ]),
            write(
                "undo",
                [
                    138, 195, 44, 233, 56, 123, 11, 74, 26, 126, 207, 182, 168, 88, 41, 188,
                ],
            ),
            Step::Wait(37),
            write(
                "redo",
                [
                    255, 197, 47, 242, 243, 194, 126, 134, 231, 238, 94, 68, 130, 166, 139, 150,
                ],
            ),
            Step::Touch(Touch::Back, 252),
            Step::Touch(Touch::Copied, 17),
        ],
        vec![
            Step::Wait(27),
            undo([
                0, 0, 18, 59, 104, 0, 0, 0, 1, 99, 200, 111, 188, 231, 141, 51,
            ]),
            write(
                "redo",
                [
                    244, 90, 157, 140, 201, 7, 208, 128, 249, 190, 0, 230, 72, 224, 150, 36,
                ],
            ),
            Step::Touch(Touch::CopiedBack, 251),
            Step::Touch(Touch::Back, 110),
        ],
    ];
    for steps in walks {
        walk(&RefCell::default(), busy(), &steps);
    }
}

/// The log of an old budget says all of it too, whatever was done since.
#[test]
fn a_budget_of_an_earlier_version_goes_on() {
    const BEFORE: [&str; 2] = [
        include_str!("../../../kanz-store/tests/files/budget-0.1.0.sql"),
        include_str!("../../../kanz-store/tests/files/budget-0.2.0.sql"),
    ];
    let done = RefCell::default();
    let steps = (
        prop::sample::select(&BEFORE[..]),
        prop::collection::vec(step(), 1..24),
    );
    let walk = |(before, steps): &(&str, Vec<Step>)| walk(&done, World::of_before(before), steps);
    walk_until(40, steps, walk, Vec::new);
}
