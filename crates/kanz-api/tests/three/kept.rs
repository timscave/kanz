//! The shortest runs that found something, each a test of its own.

use crate::notes_the_panics;
use crate::steps::Waits::ToTheEnd;
use crate::steps::{MAIN, OTHER, Step};

/// Goes through some steps and says what went wrong, with all that happened.
fn holds(steps: Vec<Step>) {
    notes_the_panics();
    let one = std::thread::Builder::new().name("three".to_owned());
    let ran = one.spawn(move || crate::run(&steps, None)).unwrap().join();
    let ran = ran.unwrap();
    if let Some(failure) = ran.failure {
        let trace = ran.trace.join("\n");
        panic!("{trace}\n{}: {}", failure.rule, failure.what);
    }
}

pub fn write(on: usize, what: &'static str, some: &[u8], based_on: Option<u8>) -> Step {
    Step::Write {
        on,
        what,
        rolls: std::array::from_fn(|at| some.get(at).copied().unwrap_or(0)),
        waits: ToTheEnd,
        based_on,
    }
}

#[test]
fn an_undo_takes_nothing_with_it_that_its_maker_had_not_seen() {
    holds(vec![
        write(1, "fund_targets", &[], None),
        write(1, "set_note", &[0, 177, 0, 176], None),
        write(2, "assign", &[], None),
        write(2, "undo", &[0, 0, 111, 47], Some(0)),
    ]);
}

/// The last backup takes the place of the budget.
pub fn restore(who: usize) -> Step {
    Step::Restore {
        who,
        which: 0,
        is_spoilt: false,
    }
}

/// A person says that what is there may be replaced.
fn connect(on: usize, to: usize) -> Step {
    Step::Connect {
        on,
        to,
        replace: true,
        beside: false,
    }
}

/// How often a budget was replaced says nothing of another one, and stops no main server of it (R40).
#[test]
fn a_machine_forgets_the_count_of_the_budget_that_it_leaves() {
    holds(vec![restore(MAIN), Step::Wait(2500), connect(2, OTHER)]);
    holds(vec![restore(OTHER), connect(2, OTHER), connect(2, MAIN)]);
}
