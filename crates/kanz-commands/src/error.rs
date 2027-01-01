//! The store's refusals, in words.

use kanz_ops::{Code, LaterChange, Problem};
use kanz_store::{ChangeHead, NeededBy, StoreError};

fn later(changes: Vec<ChangeHead>) -> Vec<LaterChange> {
    changes
        .into_iter()
        .map(|head| LaterChange {
            change: head.id,
            did: head.did,
        })
        .collect()
}

/// A change of a copy that is not in the queue is not made anywhere.
pub(crate) fn not_queued(error: StoreError) -> Problem {
    not_changed(problem(error))
}

/// The same for what a change needs before it can be queued.
pub(crate) fn not_changed(problem: Problem) -> Problem {
    if problem.code != Code::DiskFull {
        return problem;
    }
    Problem::new(
        Code::DiskFull,
        "The disk of this computer is full, so nothing was changed.",
    )
    .next("Make room on it, then try again.")
}

/// There is no room on the disk of this machine.
pub(crate) fn full() -> Problem {
    Problem::new(
        Code::DiskFull,
        "The disk of the computer that has the budget is full.",
    )
    .next("Nothing was saved. Make room there, then try again.")
}

/// An undo or a redo needs a balancing transaction that is gone. When that is for a later change, that one is
/// named first.
fn lost_balance(of: ChangeHead, needed_by: NeededBy) -> Problem {
    let gone = format!(
        "The balancing transaction that it changed is gone. It was for this change: {}.",
        of.did
    );
    let (message, next) = match &needed_by {
        NeededBy::Undo => (
            gone,
            "It cannot be undone any more. Make a new change if something has to be another way.",
        ),
        NeededBy::UndoOfLater(later) => (
            format!(
                "This later change would have to go too: {}. {gone}",
                later.did
            ),
            "So neither can be undone this way. Make a new change if something has to be another way.",
        ),
        NeededBy::Redo => (gone, "Make the change again if you still need it."),
        NeededBy::RedoOfBalanced => (
            gone,
            "Its own balancing transaction stays. Delete that one if you do not need it.",
        ),
    };
    let named = match needed_by {
        NeededBy::UndoOfLater(later) => vec![*later, of],
        _ => vec![of],
    };
    Problem {
        changes: later(named),
        ..Problem::refused(message).next(next)
    }
}

pub fn problem(error: StoreError) -> Problem {
    match error {
        full_disk if full_disk.is_full() => full(),
        StoreError::Stale(since) => Problem {
            changes: later(since),
            ..Problem::new(Code::Stale, "It changed in the meantime.")
                .next("Look at what changed, then make the change again.")
        },
        StoreError::Depends(since) => Problem {
            changes: later(since),
            ..Problem::new(Code::NeedsChoice, "Later changes depend on this one.").next(
                "Undo those too, add a balancing change, or keep it: set choice to undo_later or \
                 balance.",
            )
        },
        StoreError::InTheWay {
            since,
            was_balanced,
        } => {
            let refused = Problem::refused("What was done since is in the way.");
            let first = since.first().and_then(|newest| {
                let what = match (newest.applied, newest.automatic) {
                    (false, _) => "Redo this one first",
                    (true, false) if was_balanced => {
                        "Undo this one first, with a balancing change"
                    }
                    (true, false) => "Undo this one first",
                    // The budget did it again by itself.
                    (true, true) => return None,
                };
                Some(format!("{what}: {}.", newest.did))
            });
            let refused = first.map_or(refused.clone(), |first| refused.first(&first));
            Problem {
                changes: later(since),
                ..refused
            }
        }
        StoreError::LostBalance { of, needed_by } => lost_balance(*of, needed_by),
        StoreError::NoBalance => Problem::refused("A balancing change cannot take this one back.")
            .next("Undo the later changes too, or keep it."),
        StoreError::UnknownChange(id) => {
            Problem::new(Code::NotFound, format!("There is no change {id}."))
                .next("list_changes has the changes with their numbers.")
        }
        StoreError::AlreadyUndone(head) => {
            Problem::nothing_to_do(format!("It is undone already: {}.", head.did))
        }
        StoreError::NotUndone(head) => {
            Problem::nothing_to_do(format!("There is nothing to redo: {} stands.", head.did))
        }
        StoreError::AppsUnread => Problem::new(
            Code::Internal,
            "What the budget file has of the connected apps cannot be read. Going on would lose them.",
        )
        .next("Nothing was changed. Try again."),
        StoreError::NotTheSame => Problem::new(
            Code::NoBudget,
            "Another file came to the place of kanz.db while the budget here was about to be replaced. \
             Nothing was taken from that file, and nothing was replaced.",
        )
        .next(
            "Look at which budget is here now, then try again. What was here before may be in the \
             backups folder.",
        ),
        StoreError::HistoryUnread(error) => Problem::new(
            Code::Internal,
            format!(
                "The History on this computer cannot be read, and it may have changes that no other computer \
                 has. So nothing was replaced: {error}."
            ),
        )
        .next(
            "Stop Kanz. Move `kanz.db`, and each file beside it whose name begins with `kanz.db`, out of \
             the data folder, and keep them. Then start Kanz and connect again. What only this computer had \
             does not come into the list of conflicts then. It is only in the file that you moved.",
        ),
        StoreError::Decided(error) => Problem::new(
            Code::Internal,
            format!(
                "Another file is to take the place of the budget here. That is decided, and it could \
                 not be finished now: {error}."
            ),
        )
        .next(
            "Look that the disk has room and that Kanz may write in its data directory. Kanz goes on \
             with it by itself, as soon as it can.",
        ),
        other => Problem::new(Code::Internal, format!("Kanz could not do it: {other}.")),
    }
}
