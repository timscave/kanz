//! What a person is told of the state. The sentences are those of `docs/plan.md`, "The words of
//! syncing".
#![deny(
    clippy::wildcard_enum_match_arm,
    clippy::match_wildcard_for_single_variants
)]

use std::path::Path;

use kanz_commands::sync::{MainView, Role, SyncReason, SyncState, SyncView, Synced};
use kanz_commands::{Commands, Holds};
use kanz_ops::Problem;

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
}

const NEW_FILE: &str = "Make a new file on the main server with `kanz devices add`, and connect again \
                        with it.";

/// What a person can do meanwhile. What they change is kept here once a copy has its queue:
/// <https://github.com/timscave/kanz/issues/117>.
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

/// The state, the reason, the sentence and what to do, on a copy.
fn of_a_copy(
    shown: &Shown,
    is_here: bool,
    folder: &Path,
) -> (SyncState, Option<SyncReason>, &'static str, Option<String>) {
    match shown.state {
        // The file was damaged since the follower looked, and it is about to look again.
        Some(State::Connected) if !is_here => {
            (SyncState::Syncing, None, "Getting the whole budget", None)
        }
        Some(State::Connected) => (SyncState::Connected, None, "Up to date", None),
        Some(State::Syncing) if shown.downloads => {
            (SyncState::Syncing, None, "Getting the whole budget", None)
        }
        Some(State::Syncing) => (SyncState::Syncing, None, "Getting the latest changes", None),
        // It has not looked yet.
        Some(State::Offline) | None => (SyncState::Offline, None, "Offline", None),
        Some(State::NeedsAttention(reason)) => {
            let (reason, text, next) = attention(reason, is_here, folder);
            (SyncState::NeedsAttention, Some(reason), text, Some(next))
        }
    }
}

/// The answer of `get_sync`. The token is not in it.
pub(crate) fn view(commands: &Commands, shown: &Shown) -> Result<SyncView, Problem> {
    let holds = commands.holds()?;
    Ok(match &holds.follows {
        None => of_a_main_server(&holds),
        Some(follows) => {
            let folder = commands.path().parent().unwrap_or(Path::new("."));
            let (state, reason, text, next) = of_a_copy(shown, holds.is_here, folder);
            let version = holds.last.as_ref().map(|last| last.version);
            SyncView {
                role: Role::Copy,
                state: Some(state),
                reason,
                text: text.to_owned(),
                next,
                main: Some(MainView {
                    address: follows.main.address.clone(),
                    kanz: shown.kanz.clone(),
                }),
                synced: Option::zip(version, holds.synced_at).map(|(version, at)| Synced {
                    version,
                    when: commands.moment(at),
                }),
                queued: 0,
                sending: None,
                conflicts: 0,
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
