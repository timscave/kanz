//! What a person is told of the state. The sentences are those of `docs/plan.md`, "The words of
//! syncing".
#![deny(
    clippy::wildcard_enum_match_arm,
    clippy::match_wildcard_for_single_variants
)]

use std::path::Path;

use kanz_commands::sync::{MainView, Role, Sending, SyncReason, SyncState, SyncView, Synced};
use kanz_commands::{Commands, Holds, problem};
use kanz_ops::Problem;
use kanz_store::Waiting;

use crate::join::many;
use crate::states::{Reason, Side, State};

/// What only the one who follows knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    /// Nothing on a main server.
    pub(crate) state: Option<State>,
    /// Whether the whole budget is on its way.
    pub(crate) downloads: bool,
    /// The version of Kanz on the main server.
    pub(crate) kanz: Option<String>,
    /// Which of the changes that waited is on its way.
    pub(crate) sending: Option<Sending>,
}

const NEW_FILE: &str = "Make a new file on the main server with `kanz devices add`, and connect again \
                        with it.";

/// What a person can do meanwhile. What they change is kept here once a copy can work alone:
/// <https://github.com/timscave/kanz/issues/119>.
const fn meanwhile(is_here: bool) -> &'static str {
    if is_here {
        "You can look at the budget here meanwhile, and change nothing."
    } else {
        "No change can be made here until the budget is here."
    }
}

/// The sentence of a reason, and what to do.
fn attention(reason: Reason, is_here: bool, folder: &Path) -> (SyncReason, &'static str, String) {
    let meanwhile = meanwhile(is_here);
    let (reason, text, next) = match reason {
        Reason::Revoked => (
            SyncReason::Revoked,
            "This computer has lost its access",
            NEW_FILE,
        ),
        Reason::OtherBudget => (
            SyncReason::OtherBudget,
            "The main server has another budget",
            "Make a file there with `kanz devices add`, connect again with it, and choose which \
             budget to keep.",
        ),
        Reason::OtherFormat(Side::Here) => (
            SyncReason::OtherFormat,
            "Kanz is older here than on the main server",
            "Update Kanz on this computer.",
        ),
        Reason::OtherFormat(Side::There) => (
            SyncReason::OtherFormat,
            "Kanz is older on the main server than here",
            "Update Kanz on the main server.",
        ),
        Reason::Replaced => (
            SyncReason::Replaced,
            "The main server has changed",
            "Another computer took its place, or its budget was put back to an earlier day. Make a \
             file with `kanz devices add` on the computer that is the main server now, and connect \
             again with it.",
        ),
        Reason::DiskFull(Side::Here) => (
            SyncReason::DiskFull,
            "The disk of this computer is full",
            "Make room on it.",
        ),
        Reason::DiskFull(Side::There) => (
            SyncReason::DiskFull,
            "The disk of the main server is full",
            "Make room on the main server.",
        ),
        Reason::Damaged => (
            SyncReason::Damaged,
            "What came from the main server does not add up",
            "Run `kanz check` on the main server. Once the budget adds up there, sync now.",
        ),
        Reason::Unable => {
            let next = format!(
                "Look that the folder {} and all that is in it are yours, that you may write there, \
                 and that the disk works. Then sync now. {meanwhile}",
                folder.display()
            );
            let text = "This computer cannot write the budget";
            return (SyncReason::Unable, text, next);
        }
    };
    (reason, text, format!("{next} {meanwhile}"))
}

/// With the changes that wait, when there are some.
fn with_the_queue(text: &str, queued: u32) -> String {
    match queued {
        0 => text.to_owned(),
        queued => format!("{text}, {} queued", many(queued as usize, "change")),
    }
}

/// The state, the reason, the sentence and what to do, on a copy.
fn of_a_copy(
    shown: &Shown,
    is_here: bool,
    queued: u32,
    folder: &Path,
) -> (SyncState, Option<SyncReason>, String, Option<String>) {
    match shown.state {
        // The file was damaged since the follower looked, and it is about to look again.
        Some(State::Connected) if !is_here => {
            let text = "Getting the whole budget".to_owned();
            (SyncState::Syncing, None, text, None)
        }
        Some(State::Connected) => (SyncState::Connected, None, "Up to date".to_owned(), None),
        Some(State::Syncing) => {
            let text = match &shown.sending {
                _ if shown.downloads => "Getting the whole budget".to_owned(),
                Some(Sending { of: 1, .. }) => "Sending 1 change".to_owned(),
                Some(Sending { number, of }) => format!("Sending {number} of {of} changes"),
                None if queued > 0 => with_the_queue("Syncing", queued),
                None => "Getting the latest changes".to_owned(),
            };
            (SyncState::Syncing, None, text, None)
        }
        // It has not looked yet.
        Some(State::Offline) | None => {
            let text = with_the_queue("Offline", queued);
            (SyncState::Offline, None, text, None)
        }
        Some(State::NeedsAttention(reason)) => {
            let (reason, text, next) = attention(reason, is_here, folder);
            let state = SyncState::NeedsAttention;
            (state, Some(reason), text.to_owned(), Some(next))
        }
    }
}

/// Why nothing can be changed on a copy just now. Until it can work alone, that is as long as it has no
/// connection: <https://github.com/timscave/kanz/issues/119>.
pub(crate) fn not_now(state: Option<State>, folder: &Path) -> Problem {
    let (why, next) = match state {
        Some(State::NeedsAttention(reason)) => {
            let (_, text, next) = attention(reason, true, folder);
            (text, next)
        }
        Some(State::Connected | State::Syncing | State::Offline) | None => (
            "The main server does not answer",
            "Try again once it does. `kanz sync status` says how it is.".to_owned(),
        ),
    };
    Problem::refused(format!("{why}, so nothing was changed.")).next(next)
}

/// The data folder.
pub(crate) fn folder_of(commands: &Commands) -> &Path {
    commands.path().parent().unwrap_or(Path::new("."))
}

/// The answer of `get_sync`. The token is not in it.
pub(crate) fn view(commands: &Commands, shown: &Shown) -> Result<SyncView, Problem> {
    let holds = commands.holds()?;
    let waiting = commands.machine().how_many_wait();
    let Waiting { queued, conflicts } = waiting.map_err(problem)?;
    Ok(match &holds.follows {
        None => SyncView {
            queued,
            conflicts,
            ..of_a_main_server(&holds)
        },
        Some(follows) => {
            let (state, reason, text, next) =
                of_a_copy(shown, holds.is_here, queued, folder_of(commands));
            let version = holds.last.as_ref().map(|last| last.version);
            SyncView {
                role: Role::Copy,
                state: Some(state),
                reason,
                text,
                next,
                main: Some(MainView {
                    address: follows.main.address.clone(),
                    kanz: shown.kanz.clone(),
                }),
                synced: Option::zip(version, holds.synced_at).map(|(version, at)| Synced {
                    version,
                    when: commands.moment(at),
                }),
                queued,
                sending: shown.sending.clone(),
                conflicts,
            }
        }
    })
}

fn of_a_main_server(holds: &Holds) -> SyncView {
    let (reason, text, next) = if holds.standing.was_replaced() {
        let next = "You can look at the budget here, and change nothing. Make a file with `kanz \
                    devices add` on the new main server, and connect with it.";
        let text = "This computer is not the main server any more";
        (Some(SyncReason::Replaced), text, Some(next.to_owned()))
    } else {
        (None, "This computer is the main server", None)
    };
    SyncView {
        role: Role::Main,
        state: None,
        reason,
        text: text.to_owned(),
        next,
        main: None,
        synced: None,
        queued: 0,
        sending: None,
        conflicts: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_waits_and_what_is_sent() {
        let says = |state, sending, queued| {
            let shown = Shown {
                state: Some(state),
                sending,
                ..Shown::default()
            };
            of_a_copy(&shown, true, queued, Path::new("/data")).2
        };
        let sending = |number, of| Some(Sending { number, of });
        for (state, sending, queued, text) in [
            (State::Connected, None, 0, "Up to date"),
            // The change of somebody who waits for it is not told.
            (State::Connected, None, 1, "Up to date"),
            (State::Syncing, None, 0, "Getting the latest changes"),
            (State::Syncing, None, 3, "Syncing, 3 changes queued"),
            (State::Syncing, sending(1, 1), 1, "Sending 1 change"),
            (State::Syncing, sending(2, 3), 2, "Sending 2 of 3 changes"),
            (State::Offline, None, 0, "Offline"),
            (State::Offline, None, 1, "Offline, 1 change queued"),
        ] {
            assert_eq!(says(state, sending, queued), text);
        }
    }

    #[test]
    fn a_change_that_cannot_be_made_now_is_refused_with_the_reason() {
        let folder = Path::new("/data");
        let refused = not_now(Some(State::Offline), folder);
        let says = "The main server does not answer, so nothing was changed.";
        assert_eq!(refused.message, says);
        let refused = not_now(Some(State::NeedsAttention(Reason::Unable)), folder);
        let says = "This computer cannot write the budget, so nothing was changed.";
        assert_eq!(refused.message, says);
        assert!(refused.next.unwrap().contains("/data"));
    }
}
