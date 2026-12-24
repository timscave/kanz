//! The store's refusals, in words.

use kanz_ops::{Code, LaterChange, Problem};
use kanz_store::{ChangeHead, StoreError};

fn later(changes: Vec<ChangeHead>) -> Vec<LaterChange> {
    changes
        .into_iter()
        .map(|head| LaterChange {
            change: head.id,
            did: head.did,
        })
        .collect()
}

pub fn problem(error: StoreError) -> Problem {
    match error {
        StoreError::Stale(since) => Problem {
            changes: later(since),
            ..Problem::new(Code::Stale, "It changed in the meantime.")
                .next("Look at what changed, then make the change again.")
        },
        StoreError::Depends(since) if since.is_empty() => {
            Problem::refused("It cannot be taken back: the budget no longer has what it replaced.")
        }
        StoreError::Depends(since) => Problem {
            changes: later(since),
            ..Problem::new(Code::NeedsChoice, "Later changes depend on this one.").next(
                "Undo those too, add a balancing change, or keep it: set choice to undo_later or \
                 balance.",
            )
        },
        StoreError::NoBalance => Problem::refused("A balancing change cannot take this one back.")
            .next("Undo the later changes too, or keep it."),
        StoreError::UnknownChange(id) => {
            Problem::new(Code::NotFound, format!("There is no change {id}."))
                .next("list_changes has the changes with their numbers.")
        }
        StoreError::AlreadyUndone(head) => {
            Problem::refused(format!("It is undone already: {}.", head.did))
        }
        StoreError::NotUndone(head) => {
            Problem::refused(format!("There is nothing to redo: {} stands.", head.did))
        }
        other => Problem::new(Code::Internal, format!("Kanz could not do it: {other}.")),
    }
}
