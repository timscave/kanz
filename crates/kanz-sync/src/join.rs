//! Whether a machine may follow a main server, and what happens to the budget that is on it. The
//! refusals are those of `docs/plan.md`, "The words of syncing": after any of them nothing has changed
//! here.

use kanz_commands::{Contents, DATA_FORMAT, Hello, Holds, is_possible};
use kanz_ops::{Code, Problem};
use kanz_store::{FILE_VERSION, Waiting};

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
    holds.standing.count()
}

/// Whether this machine is the main server of a budget. Its count is then its own.
pub(crate) fn is_a_main_server(holds: &Holds) -> bool {
    holds.follows.is_none() && !holds.standing.was_replaced() && holds.last.is_some()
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
        name: None,
        joins: false,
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

/// How many there are of something, in words.
pub(crate) fn many(count: usize, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {one}s"),
    }
}

/// A copy that is about to leave its main server while changes wait.
pub(crate) fn still_queued(waiting: usize) -> Problem {
    let (are, them, one) = match waiting {
        1 => ("is", "it", "If it does not fit, it is set aside."),
        _ => ("are", "them", "One that does not fit is set aside."),
    };
    let message = format!("{} {are} still queued.", many(waiting, "change"));
    Problem::new(Code::NeedsChoice, message).next(format!(
        "To make {them} in the budget here and send {them} no more, disconnect with \
         `even_if_queued`. {one}"
    ))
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
        Trouble::Replaced => {
            Problem::new(Code::Replaced, "The main server has just changed.").next("Connect again.")
        }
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
    let is_its_budget = holds.standing.budget.as_deref() == Some(hello.budget.as_str());
    let is_the_same = has_one && is_its_budget;
    let waits = contents.waiting != Waiting::default();
    // What waits is about the budget that `queue.db` names, also where that one is lost.
    let of_another = !is_its_budget && (has_one || waits);
    let known = if is_the_same { count(holds) } else { 0 };
    if !is_possible(hello.replaced, known) {
        return Err(
            Problem::refused("What the main server says of its budget cannot be right.")
                .next("Update Kanz on both computers, then connect again."),
        );
    }
    // Two main servers of one budget: whoever makes this one a copy of the other one chose between them. A
    // person who made this one the main server after the other one is about to take back what they did.
    let is_a_choice = is_a_main_server(holds) && holds.standing.heard < hello.replaced;
    if is_the_same && count(holds) > hello.replaced && !is_a_choice {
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
    // What is lost cannot be kept, and it is no reason to ask. What waits for it is one.
    if !replace && (has_one && holds.is_here || of_another && waits) {
        return Err(which_one(holds, contents, is_the_same));
    }
    // Only now: a machine that stays with its own file never opens the other one.
    if hello.file > FILE_VERSION {
        return Err(older_here());
    }
    Ok(Way::Download { of_another })
}

/// What is asked before the budget of a main server takes the place of the one here, or of what is left
/// of it.
fn which_one(holds: &Holds, contents: &Contents, is_the_same: bool) -> Problem {
    let asks = |message, next| Problem::new(Code::NeedsChoice, message).next(next);
    let is_here = holds.last.is_some() && holds.is_here;
    let is_kept = "The one that is here is kept in `backups/`";
    let replace = format!(
        "To put the one of the main server in its place, connect with `replace`. {is_kept}"
    );
    let here = if is_the_same {
        // They come up as conflicts with https://github.com/timscave/kanz/issues/126, and nothing is asked
        // then.
        match holds.last_known() == holds.last {
            true => "The budget here has changes that the main server does not have.".to_owned(),
            // The file here is an older one, and may have none of them.
            false => "This computer had changes that the main server does not have.".to_owned(),
        }
    } else if is_here {
        let accounts = many(contents.accounts, "account");
        let changes = many(usize::try_from(contents.changes).unwrap_or(0), "change");
        let changed = contents.changed.as_ref();
        let when = changed.map_or(String::new(), |when| {
            format!(", last changed {}", when.text)
        });
        format!("This computer has another budget: {accounts} and {changes}{when}.")
    } else {
        "This computer has another budget, and the file of it is missing or damaged.".to_owned()
    };
    let Waiting { queued, conflicts } = contents.waiting;
    let are = |count| if count == 1 { "is" } else { "are" };
    let changes = many(queued as usize, "change");
    let waits = [
        format!("{changes} {} queued", are(queued)),
        format!(
            "{} {} not settled",
            many(conflicts as usize, "conflict"),
            are(conflicts)
        ),
    ];
    let which = match (queued, conflicts) {
        (0, 0) => return asks(here, format!("{replace}.")),
        (_, 0) => &waits[..1],
        (0, _) => &waits[1..],
        _ => &waits[..],
    };
    let message = format!("{here} {}. If you replace the budget,", which.join(" and "));
    let is_one = queued + conflicts == 1;
    let them = if is_one { "it" } else { "them" };
    if is_the_same {
        // The numbers in them mean nothing in the history that comes (R44).
        let become_conflicts = match is_one {
            true => "it is set aside and never sent. It stays",
            false => "they are set aside and never sent. They stay",
        };
        let message = format!(
            "{message} {become_conflicts} in the list of conflicts, so that you can make {them} again \
             yourself."
        );
        return asks(message, format!("{replace}, without {them}."));
    }
    let leave = match is_one {
        true => "it is never sent and leaves",
        false => "they are never sent and leave",
    };
    let message = format!("{message} {leave} the list.");
    let next = if is_here {
        let first = match queued {
            0 => String::new(),
            _ => format!(
                "To have the {} in this budget first, keep it and disconnect. ",
                changes.trim_start_matches("1 ")
            ),
        };
        format!("{first}To replace it, connect with `replace`. {is_kept}, without {them}.")
    } else {
        // There is no budget to make them in, so they can only go where they were made for.
        let first = match holds.follows {
            Some(_) => format!(
                "To keep {them}, let this computer get its budget from its own main server again first: \
                 sync now. "
            ),
            None => String::new(),
        };
        format!(
            "{first}To replace the budget, connect with `replace`. The list is kept in `backups/`."
        )
    };
    asks(message, next)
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
                heard: 2,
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
            waiting: Waiting {
                queued: 0,
                conflicts: 0,
            },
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

    /// The file of a budget is lost, and `queue.db` still has what waits for it.
    #[test]
    fn what_waits_for_a_budget_that_is_lost_is_a_reason_to_ask() {
        let follows = kanz_store::Follows {
            main: kanz_store::MainServer {
                address: "http://main:4765".into(),
                token: "a token".into(),
            },
            last: holds().last,
        };
        let lost = Holds {
            is_here: false,
            is_started: false,
            follows: Some(follows),
            ..holds()
        };
        let there = |budget: &str| Hello {
            budget: budget.into(),
            known: false,
            ..hello()
        };
        let compare = |budget: &str, holds: &Holds, queued, conflicts, replace| {
            let contents = Contents {
                waiting: Waiting { queued, conflicts },
                ..Contents::default()
            };
            compare(&there(budget), holds, &contents, replace)
        };
        let refused = |holds: &Holds, queued, conflicts| {
            let refused = compare("two", holds, queued, conflicts, false).unwrap_err();
            assert_eq!(refused.code, Code::NeedsChoice);
            (refused.message, refused.next.unwrap())
        };
        assert_eq!(
            refused(&lost, 1, 0),
            (
                "This computer has another budget, and the file of it is missing or damaged. 1 change \
                 is queued. If you replace the budget, it is never sent and leaves the list."
                    .to_owned(),
                "To keep it, let this computer get its budget from its own main server again first: \
                 sync now. To replace the budget, connect with `replace`. The list is kept in \
                 `backups/`."
                    .to_owned()
            )
        );
        let (message, next) = refused(&lost, 3, 2);
        assert!(message.contains("3 changes are queued and 2 conflicts are not settled. "));
        assert!(next.starts_with("To keep them, "));
        // Nothing gives a budget back to one that follows nobody.
        let alone = Holds {
            is_here: true,
            last: None,
            follows: None,
            ..lost.clone()
        };
        assert!(
            refused(&alone, 1, 0)
                .1
                .starts_with("To replace the budget,")
        );

        let download = |of_another| Ok(Way::Download { of_another });
        for holds in [&lost, &alone] {
            assert_eq!(compare("two", holds, 3, 2, true), download(true));
            // The same budget keeps what waits.
            assert_eq!(compare("one", holds, 3, 2, false), download(false));
        }
        assert_eq!(compare("two", &lost, 0, 0, false), download(true));
        assert_eq!(compare("two", &alone, 0, 0, false), download(false));
    }

    /// What waits is in no file that is kept, so whoever replaces the budget hears of it first.
    #[test]
    fn what_waits_is_counted_before_it_is_lost() {
        let there = Hello {
            budget: "two".into(),
            known: false,
            ..hello()
        };
        let refused = |queued, conflicts| {
            let contents = Contents {
                waiting: Waiting { queued, conflicts },
                ..contents()
            };
            let refused = compare(&there, &holds(), &contents, false).unwrap_err();
            let message = refused.message.split_once("668 changes. ").unwrap().1;
            (message.to_owned(), refused.next.unwrap())
        };
        let (message, next) = refused(3, 2);
        assert_eq!(
            message,
            "3 changes are queued and 2 conflicts are not settled. If you replace the budget, they \
             are never sent and leave the list."
        );
        assert_eq!(
            next,
            "To have the 3 changes in this budget first, keep it and disconnect. To replace it, \
             connect with `replace`. The one that is here is kept in `backups/`, without them."
        );
        let (message, next) = refused(1, 0);
        assert_eq!(
            message,
            "1 change is queued. If you replace the budget, it is never sent and leaves the list."
        );
        assert!(next.starts_with("To have the change in this budget first,"));
        assert!(next.ends_with("without it."));
        let (message, next) = refused(0, 1);
        assert!(message.starts_with("1 conflict is not settled. "));
        assert!(next.starts_with("To replace it, "));
        assert!(still_queued(1).message == "1 change is still queued.");
        assert!(still_queued(3).message == "3 changes are still queued.");
    }

    /// The same budget keeps what waits, but its numbers mean nothing in another history (R44).
    #[test]
    fn what_waits_is_counted_before_its_numbers_are_lost() {
        let there = Hello {
            known: false,
            ..hello()
        };
        let refused = |queued, conflicts| {
            let contents = Contents {
                waiting: Waiting { queued, conflicts },
                ..contents()
            };
            let refused = compare(&there, &holds(), &contents, false).unwrap_err();
            assert_eq!(refused.code, Code::NeedsChoice);
            (refused.message, refused.next.unwrap())
        };
        assert_eq!(
            refused(0, 0),
            (
                "The budget here has changes that the main server does not have.".to_owned(),
                "To put the one of the main server in its place, connect with `replace`. The one that \
                 is here is kept in `backups/`."
                    .to_owned()
            )
        );
        assert_eq!(
            refused(3, 2),
            (
                "The budget here has changes that the main server does not have. 3 changes are queued \
                 and 2 conflicts are not settled. If you replace the budget, they are set aside and \
                 never sent. They stay in the list of conflicts, so that you can make them again \
                 yourself."
                    .to_owned(),
                "To put the one of the main server in its place, connect with `replace`. The one that \
                 is here is kept in `backups/`, without them."
                    .to_owned()
            )
        );
        let (message, next) = refused(1, 0);
        assert!(message.ends_with(
            " 1 change is queued. If you replace the budget, it is set aside and never sent. It stays \
             in the list of conflicts, so that you can make it again yourself."
        ));
        assert!(next.ends_with("without it."));
    }
}
