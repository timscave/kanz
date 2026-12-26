//! The shortest runs that found something, each a test of its own.

use crate::notes_the_panics;
use crate::steps::Step;
use crate::steps::Waits::ToTheEnd;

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

fn write(on: usize, what: u8, some: &[u8], based_on: Option<u8>) -> Step {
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
        write(1, 8, &[], None),
        write(1, 112, &[0, 177, 0, 176], None),
        write(2, 6, &[], None),
        write(2, 18, &[0, 0, 111, 47], Some(0)),
    ]);
}
