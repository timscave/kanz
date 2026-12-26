//! What a person is told of the state. The sentences are those of `docs/plan.md`, "The words of
//! syncing".
#![deny(
    clippy::wildcard_enum_match_arm,
    clippy::match_wildcard_for_single_variants
)]

use std::path::Path;

use kanz_commands::sync::{MainView, Role, Sending, SyncReason, SyncState, SyncView, Synced};
use kanz_commands::{Commands, Holds, Lost, problem};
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
    /// What a person has to know of the main server that this one took the place of.
    pub(crate) old: Option<OldIs>,
}

/// What the main server is that this one took the place of, where a person has to do something about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OldIs {
    /// Whatever is at this address is a main server of the same budget too.
    OneToo(String),
    /// It does not take the token of this machine any more, so nobody can tell it.
    Refuses(String),
}

/// What there is of the budget on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Here {
    /// What became of `kanz.db`, when it cannot be read.
    lost: Option<Lost>,
    /// Whether a budget is served. That is so also with a lost one, for as long as an `offline.db` is.
    is_shown: bool,
}

const NEW_FILE: &str = "Make a new file on the main server with `kanz devices add`, and connect again \
                        with it.";

/// What a person can do meanwhile, as far as anybody can promise it. A change that has no room on this disk is
/// not kept.
const fn meanwhile(reason: Reason, is_shown: bool) -> &'static str {
    match (is_shown, reason) {
        (false, _) => " No change can be made here until the budget is here.",
        (true, Reason::DiskFull(Side::Here)) => " No change can be made here until then.",
        // Nobody knows which file it cannot write. Whoever makes a change hears whether it was kept.
        (true, Reason::Unable) => "",
        (
            true,
            Reason::Revoked
            | Reason::OtherBudget
            | Reason::OtherFormat(_)
            | Reason::Replaced
            | Reason::DiskFull(Side::There)
            | Reason::Damaged,
        ) => " What you change meanwhile is kept here.",
    }
}

/// The sentence of a reason, and what to do.
fn attention(reason: Reason, is_shown: bool, folder: &Path) -> (SyncReason, &'static str, String) {
    let meanwhile = meanwhile(reason, is_shown);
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
                 and that the disk works. Then sync now.{meanwhile}",
                folder.display()
            );
            let text = "This computer cannot write the budget";
            return (SyncReason::Unable, text, next);
        }
    };
    (reason, text, format!("{next}{meanwhile}"))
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
    here: &Here,
    queued: u32,
    folder: &Path,
) -> (SyncState, Option<SyncReason>, String, Option<String>) {
    let lost = here.lost.as_ref();
    match shown.state {
        // The file was damaged since the follower looked, and it is about to look again.
        Some(State::Connected) if lost.is_some() => {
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
            let (text, next) = match lost {
                None => (text, None),
                Some(lost) => (lost.in_the_state(&text), Some(lost.says())),
            };
            (SyncState::Offline, None, text, next)
        }
        Some(State::NeedsAttention(reason)) => {
            let (reason, text, mut next) = attention(reason, here.is_shown, folder);
            if let Some(lost) = lost {
                next = format!("{next} {}", lost.says());
            }
            let state = SyncState::NeedsAttention;
            (state, Some(reason), text.to_owned(), Some(next))
        }
    }
}

/// The data folder.
fn folder_of(commands: &Commands) -> &Path {
    commands.path().parent().unwrap_or(Path::new("."))
}

/// The answer of `get_sync`. The token is not in it. `is_offline` is whether an `offline.db` is served.
pub(crate) fn view(
    commands: &Commands,
    shown: &Shown,
    is_offline: bool,
) -> Result<SyncView, Problem> {
    let holds = commands.holds()?;
    let here = Here {
        lost: commands.lost()?,
        is_shown: holds.is_here || is_offline,
    };
    let waiting = commands.machine().how_many_wait();
    let Waiting { queued, conflicts } = waiting.map_err(problem)?;
    Ok(match &holds.follows {
        None => SyncView {
            queued,
            conflicts,
            ..of_a_main_server(&holds, shown.old.as_ref())
        },
        Some(follows) => {
            let (state, reason, text, next) = of_a_copy(shown, &here, queued, folder_of(commands));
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

fn of_a_main_server(holds: &Holds, old: Option<&OldIs>) -> SyncView {
    let (reason, text, next) = if holds.standing.was_replaced() {
        let next = "You can look at the budget here, and change nothing. Make a file with `kanz \
                    devices add` on the new main server, and connect with it. This computer becomes a \
                    copy then, and what only it has comes up under Conflicts.";
        let text = "This computer is not the main server any more";
        (Some(SyncReason::Replaced), text, Some(next.to_owned()))
    } else {
        match old {
            Some(OldIs::OneToo(address)) => {
                let next = format!(
                    "The one at {address} says so. What is changed on one of the two is not on the other. To \
                     keep this one, stop Kanz here and run `kanz promote --yes`: the other one stops then. To \
                     keep the other one, make a file there with `kanz devices add`, and connect this one with \
                     it. This computer becomes a copy then, and what only it has comes up under Conflicts."
                );
                let text = "Another computer is a main server of this budget too";
                (Some(SyncReason::TwoMainServers), text, Some(next))
            }
            Some(OldIs::Refuses(address)) => {
                let next = format!(
                    "The one at {address} answers, and does not take this computer any more. It may go on as a \
                     main server, and what is changed there is not here. Make a file here with `kanz devices \
                     add` and connect that one with it, or turn it off."
                );
                let text = "The old main server cannot be told that this computer took its place";
                (Some(SyncReason::OldMainServerRefuses), text, Some(next))
            }
            None => (None, "This computer is the main server", None),
        }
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
            let here = Here {
                lost: None,
                is_shown: true,
            };
            of_a_copy(&shown, &here, queued, Path::new("/data")).2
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

    /// It goes on as before when an `offline.db` is served, and nobody is asked for anything.
    #[test]
    fn a_lost_budget_is_told_with_the_state() {
        let gone = Lost {
            is_gone: true,
            queued: 2,
            kept: Some("/data/offline.db".into()),
        };
        let says = |state, is_shown| {
            let shown = Shown {
                state: Some(state),
                ..Shown::default()
            };
            let here = Here {
                lost: Some(gone.clone()),
                is_shown,
            };
            let (state, _, text, next) = of_a_copy(&shown, &here, 2, Path::new("/data"));
            (state, text, next.unwrap_or_default())
        };
        let lost = gone.says();
        let text = "Offline, 2 changes queued, and the budget file here is gone";
        for is_shown in [true, false] {
            let expected = (SyncState::Offline, text.to_owned(), lost.clone());
            assert_eq!(says(State::Offline, is_shown), expected);
        }
        let revoked = |is_shown| says(State::NeedsAttention(Reason::Revoked), is_shown).2;
        let kept = "What you change meanwhile is kept here.";
        assert_eq!(revoked(true), format!("{NEW_FILE} {kept} {lost}"));
        let kept = "No change can be made here until the budget is here.";
        assert_eq!(revoked(false), format!("{NEW_FILE} {kept} {lost}"));
        // A new one is about to come.
        let text = "Getting the whole budget".to_owned();
        let expected = (SyncState::Syncing, text, String::new());
        assert_eq!(says(State::Connected, false), expected);
    }

    #[test]
    fn it_says_whether_a_change_is_kept_meanwhile() {
        let says = |reason, is_shown| attention(reason, is_shown, Path::new("/data")).2;
        for reason in [Reason::Revoked, Reason::DiskFull(Side::There)] {
            let text = says(reason, true);
            assert!(
                text.ends_with(". What you change meanwhile is kept here."),
                "{text}"
            );
        }
        let unable = says(Reason::Unable, true);
        assert!(
            unable.contains("/data") && unable.ends_with("Then sync now."),
            "{unable}"
        );
        let full = "Make room on it. No change can be made here until then.";
        assert_eq!(says(Reason::DiskFull(Side::Here), true), full);
        let lost = says(Reason::Replaced, false);
        assert!(
            lost.ends_with(" No change can be made here until the budget is here."),
            "{lost}"
        );
    }
}
