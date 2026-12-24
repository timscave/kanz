//! A lifecycle as the reference draws it, and which of its transitions the walks took.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::Debug;

use proptest::strategy::Strategy;
use proptest::test_runner::{Config, TestError, TestRunner};

use crate::world;

const REFERENCE: &str = include_str!("../../../../docs/reference/flows.js");

/// Where a lifecycle starts, and where some end.
pub const OUTSIDE: &str = "[*]";

pub struct Transition {
    pub from: &'static str,
    pub to: &'static str,
    /// "you or agent · delete".
    pub label: &'static str,
}

pub struct Diagram {
    transitions: Vec<Transition>,
    /// The ones that do not exist in this release, by their place in the list.
    left_out: BTreeSet<usize>,
    taken: RefCell<BTreeSet<usize>>,
}

impl Diagram {
    /// Reads a machine out of the reference, so that a transition drawn there and not walked here
    /// fails the test. `left_out` names the ones this release does not have, each with the reason.
    pub fn read(id: &str, left_out: &[(&str, &str, &str, &str)]) -> Self {
        let (_, machine) = REFERENCE
            .split_once(&format!("{{id:'{id}'"))
            .expect("the machine is in the reference");
        let (_, list) = machine.split_once("tr:[").expect("it has transitions");
        let (list, _) = list.split_once("guar:").expect("and what it guarantees");
        // Five texts each: from, to, label, who and flags. No text has a quote in it.
        let texts: Vec<_> = list.split('\'').skip(1).step_by(2).collect();
        let transitions: Vec<_> = texts
            .as_chunks::<5>()
            .0
            .iter()
            .map(|one| Transition {
                from: one[0],
                to: one[1],
                label: one[2],
            })
            .collect();
        assert!(!transitions.is_empty() && texts.len().is_multiple_of(5));
        let mut diagram = Self {
            transitions,
            left_out: BTreeSet::new(),
            taken: RefCell::default(),
        };
        diagram.left_out = left_out
            .iter()
            .map(|(from, to, label, _why)| diagram.find(from, to, label))
            .collect();
        diagram
    }

    /// The one transition between two states whose label has these words.
    fn find(&self, from: &str, to: &str, words: &str) -> usize {
        let fits = |one: &Transition| one.from == from && one.to == to && one.label.contains(words);
        let found: Vec<_> = (0..self.transitions.len())
            .filter(|&at| fits(&self.transitions[at]))
            .collect();
        match found.as_slice() {
            &[only] => only,
            _ => panic!("{from} to {to}, \"{words}\": {} transitions", found.len()),
        }
    }

    /// Notes that a walk took a transition. One the reference does not draw fails.
    pub fn take(&self, from: &str, to: &str, words: &str) {
        let at = self.find(from, to, words);
        assert!(
            !self.left_out.contains(&at),
            "{from} to {to}, \"{words}\", is left out"
        );
        self.taken.borrow_mut().insert(at);
    }

    fn missing(&self) -> Vec<String> {
        let taken = self.taken.borrow();
        let missing = |at: &usize| !taken.contains(at) && !self.left_out.contains(at);
        (0..self.transitions.len())
            .filter(missing)
            .map(|at| {
                let Transition { from, to, label } = &self.transitions[at];
                format!("{from} to {to}: {label}")
            })
            .collect()
    }

    /// Walks at random until every transition was taken.
    pub fn walk<S: Strategy>(&self, walks: u32, steps: S, walk: impl Fn(&S::Value))
    where
        S::Value: Clone + Debug,
    {
        walk_until(walks, steps, walk, || self.missing());
    }
}

/// How many times the walks are made again while something was never done.
const ROUNDS: usize = 20;

/// Makes `walks` random walks, and as many again while `missing` names something that never
/// happened. A walk that fails is made as short as it can be, and told step by step.
pub fn walk_until<S: Strategy>(
    walks: u32,
    steps: S,
    walk: impl Fn(&S::Value),
    missing: impl Fn() -> Vec<String>,
) where
    S::Value: Clone + Debug,
{
    let mut config = Config {
        failure_persistence: None,
        ..Config::default()
    };
    if std::env::var_os("PROPTEST_CASES").is_none() {
        config.cases = walks;
    }
    for _ in 0..ROUNDS {
        let failed = TestRunner::new(config.clone()).run(&steps, |steps| {
            walk(&steps);
            Ok(())
        });
        match failed {
            Ok(()) => {}
            Err(TestError::Fail(why, steps)) => {
                eprintln!("\nThe shortest walk that fails: {steps:?}");
                world::tell();
                walk(&steps);
                panic!("It failed once and not again: {why}");
            }
            Err(error) => panic!("{error}"),
        }
        if missing().is_empty() {
            return;
        }
    }
    panic!("Never done: {:#?}", missing());
}
