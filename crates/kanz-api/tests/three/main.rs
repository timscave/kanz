//! A main server and two copies in one process, with a connection that breaks, and what has to be so
//! once all is well again: "Tests" in `docs/architecture/sync.md`. A run is made from a number and goes
//! the same way each time. One that fails is made as short as it can be, and printed.
//!
//! A second kind of run has one copy, and everything it does goes on in a random order.
//!
//! | Variable | What it does |
//! |---|---|
//! | `KANZ_RUNS=500` | So many runs in place of 200, or of 100 with one copy |
//! | `KANZ_LONG=1` | 10 000 runs |
//! | `KANZ_SEED=17` | Only this one, with all that happened in it |
//! | `KANZ_FIRST=5000` | Begins with this one |
//! | `KANZ_COUNT=1` | Goes through all runs, and only says which ones fail and by which rule |
//! | `KANZ_GOES=60` | How often a run is held against the first one with its number, in place of once |
//! | `KANZ_WITHOUT=Key` | Leaves a rule out, one of `broken::Without`, and so has to fail |

#![cfg(debug_assertions)]

mod already;
mod broken;
#[path = "../../../kanz-commands/tests/lifecycles/inputs.rs"]
#[allow(dead_code)]
mod inputs;
mod judge;
mod kept;
mod ledger;
mod machine;
mod moves;
mod net;
mod rows;
mod runs;
mod settles;
mod shown;
mod steps;
mod stories;
mod unknown;
mod world;

use judge::Why;
use runs::{All, How, LONG, apart, many, number};
use steps::{at_once, steps};

/// So much has to come of every hundred runs. Otherwise most of what is held in the end was about nothing.
fn comes_to(all: &All, least: &[(&str, u64)]) {
    for (what, least) in least {
        let reached = &all.reached;
        let said = reached.told.get(*what).or(reached.judged.get(*what));
        let many = said.or(reached.done.get(what)).copied().unwrap_or(0);
        let is_enough = u64::from(many) * 100 >= least * all.runs;
        assert!(
            all.runs < 100 || is_enough,
            "only {many} times in {} runs: {what}",
            all.runs
        );
    }
}

/// Holds the moves between the states against the table in `sync.md`, and says how often each was taken. That each
/// is taken at all is for `rows.rs`.
fn is_the_table(all: &All) {
    let count = moves::count(&all.reached.moves);
    print!("{}", count.text);
    assert!(count.wrong.is_empty(), "no such move: {:?}", count.wrong);
}

#[test]
fn three_servers_have_the_same_in_the_end() {
    let how = |_| How {
        without: broken::without(),
        ..How::default()
    };
    let Some(all) = many(200, &|seed| (steps(seed), how(seed))) else {
        return;
    };
    is_the_table(&all);
    comes_to(
        &all,
        &[
            ("a copy says: Saved", 80),
            ("a copy says: Queued", 40),
            ("a main server says: Saved", 70),
            ("somebody looks at an offline.db", 50),
            ("a change is made for what had a temporary number", 3),
            ("a change waits behind another one", 20),
            ("a change is not made, Waits", 5),
            ("a change waits for the one that made what it is about", 1),
            ("a person keeps mine", 3),
            ("a person keeps theirs", 10),
            ("a person keeps mine after all", 1),
            ("a copy is promoted", 3),
            ("a change is not made, OnlyHere", 5),
        ],
    );
    // Some are rare, so only many runs come to all of them.
    if all.runs >= LONG {
        let judged = [
            Why::NothingToDo,
            Why::Changed,
            Why::Refused,
            Why::Waits,
            Why::Unreadable,
        ];
        for why in judged {
            let what = format!("a change is not made, {why:?}");
            assert!(all.reached.judged.contains_key(&what), "never: {what}");
        }
        let replaced = "a main server says: refused, Replaced";
        assert!(all.reached.told.contains_key(replaced), "never: {replaced}");
    }
}

/// The requests of one copy, their retries, a file that takes the place of the one before and the
/// connection go on step by step, and what goes first is random.
#[test]
fn one_copy_goes_on_in_any_order() {
    let Some(all) = many(100, &|seed| (at_once(seed), How::in_any_order(seed))) else {
        return;
    };
    is_the_table(&all);
    comes_to(&all, &[("a copy says: Saved", 90)]);
    let mut never = net::MEETS.to_vec();
    never.retain(|one| !all.reached.meets.contains_key(one));
    assert!(all.runs < 100 || never.is_empty(), "never: {never:?}");
}

/// Without this a seed would say nothing.
#[test]
fn a_run_goes_the_same_way_each_time() {
    let runs = number("KANZ_RUNS").unwrap_or(10);
    let first = number("KANZ_FIRST").unwrap_or(0);
    let seeds = first..first + runs;
    let all = [
        apart(seeds.clone(), &|seed| (steps(seed), How::default())),
        apart(seeds, &|seed| (at_once(seed), How::in_any_order(seed))),
    ]
    .concat();
    assert!(
        all.is_empty(),
        "{} do not, of {runs} of each kind\n{}",
        all.len(),
        all.join("\n")
    );
}
