//! Short runs that come to every row of the table in `sync.md` that can happen. Some rows are so rare that
//! thousands of random runs miss them.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::kept::{beside, restore, write};
use crate::ledger::Failure;
use crate::moves;
use crate::runs::{How, alone};
use crate::settles::{Keeps, Looked};
use crate::steps::{Block, Damage, Fate, Kind, Loss, MAIN, OTHER, Step, Way};

fn way(way: Way) -> Step {
    Step::Way { on: 1, way }
}

fn fault(kind: Kind, fate: Fate) -> Step {
    Step::Fault { on: 1, kind, fate }
}

fn blocks(what: Option<Block>) -> Step {
    Step::Block { on: 1, what }
}

fn connect(to: usize, beside: bool) -> Step {
    Step::Connect {
        on: 1,
        to,
        replace: true,
        beside,
    }
}

const LEAVE: Step = Step::Disconnect {
    on: 1,
    even_if_queued: true,
    beside: false,
};

/// It starts again.
const AGAIN: Step = Step::Kill { who: 1, back: 0 };

const REVOKED: Step = Step::Revoke { on: 1 };

const NOW: Step = Step::SyncNow { on: 1 };

const LOST: Step = Step::LoseBudget {
    on: 1,
    how: Loss::Spoilt { live: true },
};

fn settles(keeps: Keeps) -> Step {
    Step::Settle {
        on: 1,
        which: 0,
        keeps,
        looked: Looked::Now,
        beside: false,
    }
}

/// One change of the copy.
fn pins() -> Step {
    write(1, "pin_category", &[], None)
}

/// The same amount is changed on both, so that of the copy is set aside.
fn a_conflict() -> Vec<Step> {
    vec![
        way(Way::Down),
        write(1, "assign", &[3, 0, 0, 0, 1], None),
        write(MAIN, "assign", &[0, 0, 3, 0, 1], None),
        way(Way::Open),
        Step::Wait(6000),
    ]
}

/// Its log comes so slowly that it is `syncing` for some seconds.
fn slowly() -> Vec<Step> {
    vec![fault(Kind::Log, Fate::Slow(1500)), AGAIN, Step::Wait(20)]
}

fn away() -> Vec<Step> {
    vec![way(Way::Down), Step::Cut { on: 1 }, Step::Wait(5000)]
}

fn revoked() -> Vec<Step> {
    vec![REVOKED, Step::Cut { on: 1 }, Step::Wait(5000)]
}

/// The queue is about to be sent, but its log comes slowly.
fn about_to_send() -> Vec<Step> {
    [
        away(),
        vec![
            pins(),
            fault(Kind::Log, Fate::Slow(1500)),
            way(Way::Open),
            AGAIN,
            Step::Wait(20),
        ],
    ]
    .concat()
}

/// The queue is on its way, and that takes a while.
fn sends(one: Step) -> Vec<Step> {
    let slowly = fault(Kind::Change, Fate::Slow(700));
    [
        away(),
        vec![one, slowly, way(Way::Open), AGAIN, Step::Wait(15)],
    ]
    .concat()
}

/// A backup comes back on the main server that lacks a change the copy has.
fn replaced(while_it: fn() -> Vec<Step>) -> Vec<Step> {
    let made = vec![write(MAIN, "assign", &[], None), Step::Wait(500)];
    [made, while_it(), vec![restore(MAIN)]].concat()
}

/// What each is about, and its steps.
fn all() -> Vec<(&'static str, Vec<Step>)> {
    let and = |some: Vec<Step>, more: Vec<Step>| [some, more].concat();
    let keeps =
        |state: fn() -> Vec<Step>, keeps| [a_conflict(), state(), vec![settles(keeps)]].concat();
    vec![
        (
            "on its way, and nobody answers",
            vec![way(Way::Silent), pins(), Step::Wait(30_000), way(Way::Open)],
        ),
        ("kept, connected", keeps(Vec::new, Keeps::Mine)),
        ("left, connected", keeps(Vec::new, Keeps::Theirs)),
        ("kept, syncing", keeps(slowly, Keeps::Mine)),
        ("left, syncing", keeps(slowly, Keeps::Theirs)),
        ("kept, offline", keeps(away, Keeps::Mine)),
        ("left, offline", keeps(away, Keeps::Theirs)),
        ("kept, revoked", keeps(revoked, Keeps::Mine)),
        ("left, revoked", keeps(revoked, Keeps::Theirs)),
        ("asked, connected", vec![NOW]),
        ("asked, syncing", and(slowly(), vec![NOW])),
        (
            "asked, revoked",
            and(revoked(), vec![NOW, connect(MAIN, false)]),
        ),
        ("another one, connected", vec![connect(OTHER, false)]),
        (
            "another one, syncing",
            and(slowly(), vec![connect(OTHER, false)]),
        ),
        (
            "another one, offline",
            and(away(), vec![way(Way::Open), connect(OTHER, false)]),
        ),
        ("leaves, connected", vec![LEAVE]),
        ("leaves, syncing", and(slowly(), vec![LEAVE])),
        ("leaves, offline", and(away(), vec![LEAVE])),
        ("leaves, revoked", and(revoked(), vec![LEAVE])),
        (
            "replaced, and on its way",
            vec![
                write(MAIN, "assign", &[], None),
                restore(MAIN),
                pins(),
                Step::Wait(60_000),
            ],
        ),
        (
            "the disk of the main server",
            vec![
                fault(Kind::Hello, Fate::Says(507)),
                fault(Kind::Hello, Fate::Says(507)),
                Step::Cut { on: 1 },
                Step::Wait(40_000),
            ],
        ),
        (
            "the same for the log",
            vec![fault(Kind::Log, Fate::Says(507)), AGAIN, Step::Wait(12_000)],
        ),
        (
            "an error for a change",
            vec![fault(Kind::Change, Fate::Says(500)), pins()],
        ),
        (
            "the same, syncing",
            and(
                away(),
                vec![
                    pins(),
                    fault(Kind::Change, Fate::Says(500)),
                    way(Way::Open),
                    Step::Wait(6000),
                ],
            ),
        ),
        (
            "refused, syncing",
            and(
                away(),
                vec![
                    pins(),
                    fault(Kind::Change, Fate::Says(409)),
                    way(Way::Open),
                    Step::Wait(6000),
                ],
            ),
        ),
        (
            "refused, connected",
            vec![
                Step::Clock {
                    who: MAIN,
                    days: -3,
                },
                write(1, "manage_setup", &[], None),
            ],
        ),
        (
            "somebody was first",
            vec![
                write(MAIN, "fund_targets", &[], None),
                write(1, "reconcile", &[], None),
            ],
        ),
        ("lost, connected", vec![LOST, NOW, Step::Wait(3000)]),
        (
            "lost, offline",
            vec![
                way(Way::Down),
                Step::Cut { on: 1 },
                beside(pins()),
                LOST,
                Step::Wait(30_000),
            ],
        ),
        (
            "lost, revoked",
            vec![
                REVOKED,
                Step::Cut { on: 1 },
                beside(pins()),
                LOST,
                Step::Wait(30_000),
            ],
        ),
        (
            "lost, with an offline.db",
            vec![way(Way::Down), beside(pins()), LOST, way(Way::Open)],
        ),
        (
            "damaged there",
            vec![
                Step::Damage {
                    who: MAIN,
                    what: Some(Damage::Next),
                },
                pins(),
                Step::Wait(3000),
            ],
        ),
        (
            "damaged there, syncing",
            vec![
                write(MAIN, "delete_transaction", &[], None),
                Step::Damage {
                    who: MAIN,
                    what: Some(Damage::Last),
                },
                connect(MAIN, false),
            ],
        ),
        (
            "it cannot write, connected",
            vec![blocks(Some(Block::Writing)), pins(), Step::Wait(40_000)],
        ),
        (
            "it cannot write, syncing",
            and(
                slowly(),
                vec![
                    blocks(Some(Block::Writing)),
                    write(MAIN, "assign", &[], None),
                    Step::Wait(12_000),
                ],
            ),
        ),
        (
            "no offline.db",
            and(
                vec![blocks(Some(Block::Offline))],
                and(
                    away(),
                    vec![
                        beside(pins()),
                        Step::Wait(12_000),
                        blocks(None),
                        write(1, "assign", &[], None),
                        Step::Wait(500),
                    ],
                ),
            ),
        ),
        (
            "it hears late",
            vec![
                fault(Kind::Hello, Fate::Slow(1500)),
                REVOKED,
                Step::Days {
                    days: 1,
                    slept: true,
                },
            ],
        ),
        (
            "a change, syncing",
            and(about_to_send(), vec![write(1, "assign", &[], None)]),
        ),
        (
            "revoked, syncing",
            and(sends(pins()), vec![REVOKED, Step::Wait(20_000)]),
        ),
        (
            "replaced, syncing",
            and(replaced(|| sends(pins())), vec![Step::Wait(20_000)]),
        ),
        (
            "replaced, offline",
            and(replaced(away), vec![way(Way::Open), NOW, Step::Wait(3000)]),
        ),
        (
            "replaced, and away",
            and(
                replaced(Vec::new),
                vec![
                    Step::Wait(3000),
                    way(Way::Down),
                    Step::Cut { on: 1 },
                    NOW,
                    Step::Wait(60_000),
                ],
            ),
        ),
        (
            "its disk, offline",
            and(
                away(),
                vec![
                    fault(Kind::Hello, Fate::Says(507)),
                    way(Way::Open),
                    NOW,
                    Step::Wait(3000),
                ],
            ),
        ),
        (
            "it cannot write twice",
            vec![
                blocks(Some(Block::Writing)),
                write(MAIN, "assign", &[], None),
                Step::Wait(12_000),
                pins(),
            ],
        ),
        (
            "the log skips one",
            vec![
                Step::Kill { who: 1, back: 3 },
                fault(Kind::Log, Fate::Skips),
                write(MAIN, "fund_targets", &[], None),
                write(MAIN, "record_loan_payment", &[], None),
                Step::Wait(3000),
            ],
        ),
        (
            "somebody is first, syncing",
            and(
                sends(write(1, "reconcile", &[], None)),
                vec![write(MAIN, "fund_targets", &[], None), Step::Wait(6000)],
            ),
        ),
    ]
}

#[test]
fn every_row_that_can_happen_is_reached() {
    let runs = all();
    let next = AtomicUsize::new(0);
    let done = Mutex::new(BTreeMap::new());
    let goes = || {
        while let Some((name, steps)) = runs.get(next.fetch_add(1, Ordering::Relaxed)) {
            let ran = alone(steps.clone(), How::default());
            done.lock().unwrap().insert(*name, ran);
        }
    };
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism()
            .map_or(2, usize::from)
            .min(8)
        {
            scope.spawn(goes);
        }
    });
    let mut reached = BTreeMap::new();
    for (name, ran) in done.into_inner().unwrap() {
        if let Some(Failure { rule, what }) = ran.failure {
            panic!("{}\n{name}: {rule}: {what}", ran.trace.join("\n"));
        }
        for (row, many) in ran.reached.moves {
            *reached.entry(row).or_insert(0) += many;
        }
    }
    let count = moves::count(&reached);
    println!("{}", count.text);
    assert!(count.wrong.is_empty(), "no such move: {:?}", count.wrong);
    assert!(count.missing.is_empty(), "never: {:?}", count.missing);
}
