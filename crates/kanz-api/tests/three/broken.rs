//! Each rule of `docs/architecture/sync.md` that can be left out is left out once, to see that a run
//! notices. The runs were found with `KANZ_WITHOUT`, and made as short as they can be.

use std::path::Path;

use kanz_store::Rule;

use crate::kept::{restore, write};
use crate::runs::{How, alone};
use crate::steps::{Fate, Kind, MAIN, Step, Way};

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
    /// R4: a machine that joins compares again what it has, when nothing can be written any more.
    ComparedAgain,
    /// R24: a change rests on what it replaced when it was made, too.
    WhenItWasMade,
    /// R43: a main server makes what was sent, and not only what is queued.
    WhatWasSent,
    /// R44: a history that is replaced takes its numbers with it.
    LostNumbers,
}

const ALL: [Without; 7] = [
    Without::Queueing,
    Without::Key,
    Without::NextVersion,
    Without::ComparedAgain,
    Without::WhenItWasMade,
    Without::WhatWasSent,
    Without::LostNumbers,
];

impl Without {
    pub fn of_the_product(self) -> Option<Rule> {
        match self {
            Self::NextVersion => Some(Rule::NextVersion),
            Self::ComparedAgain => Some(Rule::ComparedAgain),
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
            // It stays as it is.
            Self::LostNumbers => {
                "BEFORE UPDATE ON queue WHEN new.why = 'unreadable'
                 BEGIN SELECT RAISE(IGNORE); END"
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

/// The main server made it, and the copy that nobody told of it makes it again.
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
    is_noticed(Without::Key, steps, "once");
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

/// It was saved while the machine said hello to the main server, and went with the budget from before.
#[test]
fn serving_while_a_machine_joins() {
    let steps = vec![
        Step::Disconnect {
            on: 2,
            even_if_queued: true,
            beside: false,
        },
        Step::Connect {
            on: 2,
            to: MAIN,
            replace: false,
            beside: true,
        },
        write(2, "delete_transaction", NOTHING, None),
    ];
    is_noticed(Without::ComparedAgain, steps, "saved is there");
}

/// Two transactions get a category on a copy, and one of them was split at the main server meanwhile.
#[test]
fn comparing_only_what_a_change_would_replace_now() {
    let steps = vec![
        write(MAIN, "add_transaction", NOTHING, None),
        write(MAIN, "add_transaction", NOTHING, None),
        Step::Wait(700),
        Step::Way {
            on: 2,
            way: Way::Down,
        },
        write(2, "set_category", &[0, 0, 0, 1], None),
        write(MAIN, "edit_transaction", &[0, 0, 0, 0, 0, 0, 0, 0, 7], None),
    ];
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

/// What was on its way to a main server that this machine has left. With `kanz promote` this comes when
/// that one is lost: #125.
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
