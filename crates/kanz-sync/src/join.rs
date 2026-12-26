//! Whether a machine may follow a main server, and what happens to the budget that is on it. The
//! refusals are those of `docs/plan.md`, "The words of syncing": after any of them nothing has changed
//! here.

use kanz_commands::{Contents, DATA_FORMAT, Hello, Holds, is_possible};
use kanz_ops::{Code, Problem};
use kanz_store::FILE_VERSION;

use crate::client::{Says, Trouble};
use crate::download::Failed;

/// How the budget of the main server comes here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// What is here is the beginning of it, so it stays and the log brings the rest.
    Stays,
    /// It is downloaded.
    Download {
        /// Whether the budget here is another one, so that what `queue.db` has for it goes with it.
        of_another: bool,
    },
}

/// The replacement count this machine knows, whoever told it.
pub(crate) fn count(holds: &Holds) -> i64 {
    holds.standing.replaced.max(holds.standing.seen)
}

/// What a machine says of the budget it has. One that was not started counts as none.
pub(crate) fn says(holds: &Holds) -> Says {
    let budget = holds
        .standing
        .budget
        .clone()
        .filter(|_| holds.last.is_some());
    Says {
        budget: budget.map(|budget| (budget, count(holds))),
    }
}

fn older_here() -> Problem {
    Problem::new(
        Code::OtherFormat,
        "Kanz is older here than on the main server.",
    )
    .next("Update Kanz on this computer, then connect again.")
}

pub(crate) fn full_here() -> Problem {
    Problem::new(Code::DiskFull, "The disk of this computer is full.")
        .next("Make room on it, then connect again.")
}

/// A main server that did not say hello.
pub(crate) fn no_hello(trouble: Trouble) -> Problem {
    match trouble {
        Trouble::Silent => Problem::refused("The main server does not answer.")
            .next("See that it is on and on the same private network, then connect again."),
        Trouble::Unauthorized => Problem::refused("The main server does not accept this file.")
            .next("Make a new one on the main server with `kanz devices add`."),
        Trouble::Full => Problem::new(Code::DiskFull, "The disk of the main server is full.")
            .next("Make room on the main server, then connect again."),
    }
}

/// A budget that did not come.
pub(crate) fn not_come(failed: Failed) -> Problem {
    match failed {
        Failed::Trouble(trouble) => no_hello(trouble),
        Failed::Damaged => Problem::refused("What came from the main server does not add up.")
            .next("Run `kanz check` on the main server, then connect again."),
        Failed::Full => full_here(),
        Failed::Here { problem, .. } => {
            let next = "Look that Kanz may write in its data folder and that the disk works, then \
                        connect again.";
            match problem.next {
                Some(_) => problem,
                None => problem.next(next),
            }
        }
    }
}

/// Compares this machine with the main server that said hello. `replace` is what the person said about
/// a budget that is here.
pub(crate) fn compare(
    hello: &Hello,
    holds: &Holds,
    contents: &Contents,
    replace: bool,
) -> Result<Way, Problem> {
    if hello.name == holds.standing.name {
        return Err(Problem::refused(
            "This file leads back to this computer, or to one that Kanz was copied to with its whole \
             folder.",
        )
        .next("Start one of the two with an empty data folder, and keep the old folder."));
    }
    if hello.format > DATA_FORMAT {
        return Err(older_here());
    }
    if hello.format < DATA_FORMAT {
        return Err(Problem::new(
            Code::OtherFormat,
            "Kanz is older on the main server than here.",
        )
        .next("Update Kanz on the main server, then connect again."));
    }
    let has_one = holds.last.is_some();
    let is_the_same = has_one && holds.standing.budget.as_deref() == Some(hello.budget.as_str());
    let known = if is_the_same { count(holds) } else { 0 };
    if !is_possible(hello.replaced, known) {
        return Err(
            Problem::refused("What the main server says of its budget cannot be right.")
                .next("Update Kanz on both computers, then connect again."),
        );
    }
    if is_the_same && count(holds) > hello.replaced {
        return Err(Problem::new(
            Code::Replaced,
            "Another computer has taken the place of that one as the main server.",
        )
        .next(
            "Make the file on the computer that is the main server now. If it is this one, connect \
             that computer to this one.",
        ));
    }
    if !hello.current {
        return Err(
            Problem::new(Code::Replaced, "That computer is not the main server.")
                .next("Make the file on the one that is."),
        );
    }
    if hello.version == 0 {
        return Err(
            Problem::refused("There is no budget on the main server yet.").next(
                "Start one there, or bring one with `kanz backups restore`, then connect again.",
            ),
        );
    }
    if is_the_same && hello.known && holds.is_here {
        return Ok(Way::Stays);
    }
    let is_kept = "The one that is here is kept in `backups/`.";
    // What is lost cannot be kept, and it is no reason to ask.
    if has_one && holds.is_here && !replace {
        let next = format!(
            "To put the one of the main server in its place, connect with `replace`. {is_kept}"
        );
        // Its changes come up as conflicts with https://github.com/timscave/kanz/issues/126, and
        // nothing is asked then.
        let message = if is_the_same {
            "The budget here has changes that the main server does not have.".to_owned()
        } else {
            let many = |count: i64, one: &str| match count {
                1 => format!("1 {one}"),
                count => format!("{count} {one}s"),
            };
            let accounts = many(
                i64::try_from(contents.accounts).unwrap_or(i64::MAX),
                "account",
            );
            let changes = many(contents.changes, "change");
            let changed = contents.changed.as_ref();
            let when = changed.map_or(String::new(), |when| {
                format!(", last changed {}", when.text)
            });
            format!("This computer has another budget: {accounts} and {changes}{when}.")
        };
        return Err(Problem::new(Code::NeedsChoice, message).next(next));
    }
    // Only now: a machine that stays with its own file never opens the other one.
    if hello.file > FILE_VERSION {
        return Err(older_here());
    }
    Ok(Way::Download {
        of_another: has_one && !is_the_same,
    })
}

#[cfg(test)]
mod tests {
    use kanz_store::{Last, Standing};

    use super::*;

    fn hello() -> Hello {
        serde_json::from_value(serde_json::json!({
            "budget": "one", "name": "main", "replaced": 2, "current": true, "known": true,
            "version": 852, "format": DATA_FORMAT, "file": FILE_VERSION, "kanz": "0.3.0",
            "at": 1_797_325_920, "today": "2026-12-15",
        }))
        .unwrap()
    }

    fn holds() -> Holds {
        Holds {
            standing: Standing {
                name: "laptop".into(),
                budget: Some("one".into()),
                history: "h".into(),
                replaced: 2,
                seen: 2,
                is_copy: false,
            },
            follows: None,
            is_here: true,
            is_started: true,
            last: Some(Last {
                version: 849,
                stamp: "9d41".into(),
            }),
            synced_at: None,
            joined: None,
        }
    }

    fn contents() -> Contents {
        Contents {
            accounts: 1,
            changes: 668,
            changed: None,
        }
    }

    fn said(hello: &Hello, holds: &Holds) -> String {
        compare(hello, holds, &contents(), false)
            .unwrap_err()
            .message
    }

    #[test]
    fn what_is_here_stays_or_goes() {
        let way = |hello: &Hello, holds: &Holds, replace| {
            compare(hello, holds, &contents(), replace).map_err(|problem| problem.code)
        };
        let (fits, here) = (hello(), holds());
        assert_eq!(way(&fits, &here, false), Ok(Way::Stays));
        let higher = Hello {
            replaced: 3,
            ..hello()
        };
        assert_eq!(way(&higher, &here, false), Ok(Way::Stays), "R42");
        // Its file is lost. It is still the same budget.
        let lost = Holds {
            is_here: false,
            is_started: false,
            ..holds()
        };
        let download = |of_another| Ok(Way::Download { of_another });
        assert_eq!(way(&fits, &lost, false), download(false));
        let mut none = holds();
        (none.last, none.is_started) = (None, false);
        assert_eq!(way(&fits, &none, false), download(false));
        let other = Hello {
            budget: "two".into(),
            known: false,
            ..hello()
        };
        assert_eq!(way(&other, &none, false), download(false));
        assert_eq!(way(&other, &here, false), Err(Code::NeedsChoice));
        assert_eq!(way(&other, &here, true), download(true));
        assert_eq!(way(&other, &lost, false), download(true));
        let further = Hello {
            known: false,
            ..hello()
        };
        assert_eq!(way(&further, &here, false), Err(Code::NeedsChoice));
        assert_eq!(way(&further, &here, true), download(false));
        // A newer file is no matter for a machine that keeps its own.
        let newer = Hello {
            file: FILE_VERSION + 1,
            ..hello()
        };
        assert_eq!(way(&newer, &here, false), Ok(Way::Stays));
        assert_eq!(way(&newer, &lost, false), Err(Code::OtherFormat));
    }

    /// When several are true, the first is named.
    #[test]
    fn each_refusal_comes_before_the_next_one() {
        let mut there = Hello {
            name: "laptop".into(),
            format: DATA_FORMAT + 1,
            replaced: 1,
            current: false,
            version: 0,
            known: false,
            ..hello()
        };
        let here = holds();
        assert!(said(&there, &here).starts_with("This file leads back to this computer"));
        there.name = "main".into();
        assert_eq!(
            said(&there, &here),
            "Kanz is older here than on the main server."
        );
        there.format = DATA_FORMAT - 1;
        assert_eq!(
            said(&there, &here),
            "Kanz is older on the main server than here."
        );
        there.format = DATA_FORMAT;
        assert!(said(&there, &here).starts_with("Another computer has taken the place"));
        there.replaced = 2;
        assert_eq!(said(&there, &here), "That computer is not the main server.");
        there.current = true;
        assert_eq!(
            said(&there, &here),
            "There is no budget on the main server yet."
        );
        there.version = 852;
        assert!(said(&there, &here).starts_with("The budget here has changes"));
        there.budget = "two".into();
        assert_eq!(
            said(&there, &here),
            "This computer has another budget: 1 account and 668 changes."
        );
        // The count is of a budget, and says nothing about another one.
        there.replaced = 0;
        assert!(said(&there, &here).starts_with("This computer has another budget"));
        // Nor how high that one can be: 1002 would do for the budget that is here.
        there.replaced = 1001;
        assert!(said(&there, &here).starts_with("What the main server says of its budget"));
    }
}
