//! Each rule of `docs/architecture/sync.md` that can be left out is left out once, to see that a run
//! notices. The runs were found with `KANZ_WITHOUT`, and made as short as they can be.

use std::path::Path;

use kanz_store::Rule;

use crate::kept::{restore, write};
use crate::runs::{How, alone};
use crate::settles::{Keeps, Looked};
use crate::steps::{Fate, Kind, MAIN, Step, Waits, Way};

/// A rule that a run goes without. Most are left out from here, by the connection or in `queue.db`. For
/// two of them the product has a switch, in a debug build only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Without {
    /// R12: a change is on the disk before it is sent, and before anybody is told that it waits. Without
    /// it, a machine that is killed knows nothing of what waited.
    Queueing,
    /// R13: a change is sent with its key.
    Key,
    /// R10: a version that is not the next one is refused.
    NextVersion,
    /// R24: a change rests on what it replaced when it was made, too.
    WhenItWasMade,
    /// R43: a main server makes what was sent, and not only what is queued.
    WhatWasSent,
    /// R44: a history that is replaced takes its numbers with it.
    LostNumbers,
    /// R16: what waits is sent in its order. Here the last one goes first.
    Order,
    /// R25: only what was in front of whoever made a change is no reason to ask. Here nothing that the same
    /// machine did is one.
    InFront,
    /// R21: a temporary number becomes the one of what its change made. Here it becomes the one before that.
    RightNumbers,
    /// R14: a change that the budget has is over, also when that budget is about to go. Without it, one whose
    /// row could not be written waits on, and is made again.
    MadeIsOver,
}

const ALL: [Without; 10] = [
    Without::Queueing,
    Without::Key,
    Without::NextVersion,
    Without::WhenItWasMade,
    Without::WhatWasSent,
    Without::LostNumbers,
    Without::Order,
    Without::InFront,
    Without::RightNumbers,
    Without::MadeIsOver,
];

impl Without {
    pub fn of_the_product(self) -> Option<Rule> {
        match self {
            Self::NextVersion => Some(Rule::NextVersion),
            Self::MadeIsOver => Some(Rule::MadeIsOver),
            _ => None,
        }
    }

    /// Has `queue.db` of a machine break the rule by itself.
    pub fn breaks(self, queue: &Path) {
        let trigger = match self {
            // Nobody knows what it was made for.
            Self::WhenItWasMade => {
                "AFTER INSERT ON queue
                 BEGIN UPDATE queue SET touches = '[]' WHERE id = new.id; END"
            }
            // Whoever leaves the main server does not find it.
            Self::WhatWasSent => {
                "AFTER UPDATE OF main_address ON machine WHEN new.main_address IS NULL
                 BEGIN DELETE FROM queue WHERE state = 'sent'; END"
            }
            Self::Order => {
                "AFTER INSERT ON queue
                 BEGIN UPDATE queue SET position = 1000000000 - new.id WHERE id = new.id; END"
            }
            // As if every other one had been there before it.
            Self::InFront => {
                "AFTER INSERT ON queue
                 BEGIN UPDATE queue SET seen = 4000000000000000000 WHERE id = new.id; END"
            }
            // What a change asks stays as it is.
            Self::LostNumbers => {
                "BEFORE UPDATE OF input ON queue WHEN old.input IS NOT NULL AND new.input <> old.input
                 BEGIN SELECT RAISE(IGNORE); END"
            }
            Self::RightNumbers => {
                "AFTER UPDATE OF real ON numbers WHEN new.real IS NOT NULL AND new.kind = 'transaction'
                 BEGIN UPDATE numbers SET real = new.real - 1 WHERE temporary = new.temporary; END"
            }
            _ => return,
        };
        let sql = rusqlite::Connection::open(queue).unwrap();
        sql.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS breaks_a_rule; CREATE TRIGGER breaks_a_rule {trigger};"
        ))
        .unwrap();
    }
}

/// The one that `KANZ_WITHOUT` names.
pub fn without() -> Option<Without> {
    let name = std::env::var("KANZ_WITHOUT").ok()?;
    let one = ALL.iter().find(|one| format!("{one:?}") == name).copied();
    Some(one.unwrap_or_else(|| panic!("no rule {name}, only {ALL:?}")))
}

/// Goes through some steps with and without a rule. The rule is what makes them end well.
fn is_noticed(without: Without, steps: Vec<Step>, by: &str) {
    let with = alone(steps.clone(), How::default());
    let broken = How {
        without: Some(without),
        ..How::default()
    };
    let without = alone(steps, broken);
    if let Some(failure) = with.failure {
        let trace = with.trace.join("\n");
        panic!("{trace}\n{}: {}", failure.rule, failure.what);
    }
    let rule = without.failure.as_ref().map(|failure| failure.rule);
    let trace = without.trace.join("\n");
    assert_eq!(rule, Some(by), "{trace}\n{:?}", without.failure);
}

const NOTHING: &[u8] = &[];

/// It was sent, and its maker was told that it waits. Then the machine was killed.
#[test]
fn sending_before_queueing() {
    let steps = vec![
        Step::Way {
            on: 2,
            way: Way::Down,
        },
        write(2, "add_transaction", NOTHING, None),
        Step::Kill { who: 2, back: 0 },
    ];
    is_noticed(Without::Queueing, steps, "queued is not lost");
}

/// The main server made it, and the copy that nobody told of it makes it again. When that one comes back it has a
/// change that nobody else has, and whoever keeps it is never told that it is there.
#[test]
fn dropping_the_key() {
    let steps = vec![
        write(2, "record_loan_payment", NOTHING, None),
        Step::Wait(12_000),
        Step::Disconnect {
            on: 2,
            even_if_queued: true,
            beside: false,
        },
    ];
    is_noticed(Without::Key, steps, "it ends");
}

#[test]
fn skipping_a_version() {
    let steps = vec![
        Step::Fault {
            on: 1,
            kind: Kind::Log,
            fate: Fate::Skips,
        },
        Step::Cut { on: 1 },
        Step::Wait(2500),
        write(2, "record_loan_payment", NOTHING, None),
        write(2, "manage_setup", NOTHING, None),
    ];
    is_noticed(Without::NextVersion, steps, "it ends");
}

/// Two transactions get a category on a copy, which is held up like this, and one of them is split at the
/// main server meanwhile (R24).
fn one_of_two_is_split(held_up: Vec<Step>, waits: Waits) -> Vec<Step> {
    let mut steps = vec![
        write(MAIN, "add_transaction", NOTHING, None),
        write(MAIN, "add_transaction", NOTHING, None),
        Step::Wait(700),
    ];
    steps.extend(held_up);
    let mut change = write(2, "set_category", &[0, 0, 0, 1], None);
    if let Step::Write { waits: until, .. } = &mut change {
        *until = waits;
    }
    let split = [0, 0, 0, 0, 0, 0, 0, 0, 7];
    steps.extend([change, write(MAIN, "edit_transaction", &split, None)]);
    steps
}

/// The connection goes while it is on its way.
#[test]
fn comparing_only_what_a_change_would_replace_now() {
    let down = Step::Way {
        on: 2,
        way: Way::Down,
    };
    let steps = one_of_two_is_split(vec![down], Waits::ToTheEnd);
    is_noticed(Without::WhenItWasMade, steps, "nothing is left out");
}

/// The copy is alone for a while already, so it is made on an `offline.db`.
#[test]
fn comparing_only_now_what_was_made_alone() {
    let down = Step::Way {
        on: 2,
        way: Way::Down,
    };
    let steps = one_of_two_is_split(vec![down, Step::Wait(5000)], Waits::ToTheEnd);
    is_noticed(Without::WhenItWasMade, steps, "nothing is left out");
}

/// The copy stays connected, and nobody waits any more when it is sent again.
#[test]
fn comparing_only_now_what_was_cut_on_its_way() {
    let cut = Step::Fault {
        on: 2,
        kind: Kind::Change,
        fate: Fate::CutBefore,
    };
    let steps = one_of_two_is_split(vec![cut], Waits::Until(30));
    is_noticed(Without::WhenItWasMade, steps, "nothing is left out");
}

/// A backup took the transaction away that was to be deleted, and another one got its number.
#[test]
fn letting_the_numbers_of_a_replaced_history_stand() {
    let steps = vec![
        write(MAIN, "add_transaction", NOTHING, None),
        Step::Wait(700),
        Step::Way {
            on: 1,
            way: Way::Silent,
        },
        write(1, "delete_transaction", NOTHING, None),
        restore(MAIN),
        write(MAIN, "add_transaction", NOTHING, None),
    ];
    is_noticed(
        Without::LostNumbers,
        steps,
        "it is the record that was meant",
    );
}

/// Two changes wait, and the second one goes first.
#[test]
fn sending_the_queue_the_wrong_way_round() {
    let steps = vec![
        Step::Way {
            on: 1,
            way: Way::Down,
        },
        write(1, "add_transaction", NOTHING, None),
        write(1, "add_transaction", NOTHING, None),
        Step::Way {
            on: 1,
            way: Way::Open,
        },
        Step::Wait(6000),
    ];
    is_noticed(Without::Order, steps, "they are sent in their order");
}

/// The amount of a transaction is changed on both, and two get a category here in between. That waits for the
/// first change, and the other transaction is changed here without it. Then a person keeps the first change, and
/// what waited goes along with it. Nobody who made that had seen the last change.
#[test]
fn leaving_out_all_that_the_same_machine_did() {
    let edits = |on, which, amount| {
        let rolls = [0, which, 1, 0, amount];
        write(on, "edit_transaction", &rolls, None)
    };
    let way = |way| Step::Way { on: 1, way };
    let steps = vec![
        write(MAIN, "add_transaction", NOTHING, None),
        write(MAIN, "add_transaction", NOTHING, None),
        Step::Wait(700),
        way(Way::Down),
        edits(1, 0, 1),
        write(1, "set_category", &[0, 0, 0, 1], None),
        edits(MAIN, 0, 3),
        way(Way::Open),
        Step::Wait(6000),
        edits(1, 1, 4),
        Step::Settle {
            on: 1,
            which: 0,
            keeps: Keeps::Mine,
            looked: Looked::Now,
            beside: false,
        },
        Step::Wait(6000),
    ];
    is_noticed(Without::InFront, steps, "nothing unseen is replaced");
}

/// What was on its way to a main server that this machine has left. `kanz promote` makes it too, once that one is
/// lost.
#[test]
fn making_only_what_is_queued_when_a_copy_goes_on_alone() {
    let steps = vec![
        Step::Way {
            on: 1,
            way: Way::Silent,
        },
        write(1, "add_transaction", NOTHING, None),
        Step::Disconnect {
            on: 1,
            even_if_queued: true,
            beside: false,
        },
    ];
    is_noticed(Without::WhatWasSent, steps, "queued is not lost");
}

/// A copy becomes the main server and makes what waited there. The disk fails before `queue.db` says so, and the
/// person goes back to the last backup. What that took away stays away.
#[test]
fn letting_a_change_wait_that_the_replaced_budget_has() {
    let steps = vec![
        Step::BackUp { who: 1 },
        Step::Way {
            on: 1,
            way: Way::Down,
        },
        write(1, "add_transaction", NOTHING, None),
        Step::Promote {
            on: 1,
            goes_back: true,
        },
    ];
    is_noticed(Without::MadeIsOver, steps, "a restored backup stays");
}

/// An old main server added a transaction and deleted it, and so did the one that took its place. Both have the
/// same number. The first one is kept, and its deletion goes along with it. That one may not end as if it were
/// done already, since the other one is deleted.
#[test]
fn taking_a_number_for_the_one_of_another_history() {
    let steps = vec![
        Step::Promote {
            on: 2,
            goes_back: false,
        },
        write(MAIN, "add_transaction", NOTHING, None),
        write(MAIN, "delete_transaction", NOTHING, None),
        write(2, "add_transaction", NOTHING, None),
        write(2, "delete_transaction", NOTHING, None),
        Step::Connect {
            on: MAIN,
            to: 2,
            replace: false,
            beside: false,
        },
        Step::Settle {
            on: MAIN,
            which: 1,
            keeps: Keeps::Mine,
            looked: Looked::Now,
            beside: false,
        },
        Step::Wait(6000),
    ];
    is_noticed(
        Without::RightNumbers,
        steps,
        "what is not made is not to be made",
    );
}
