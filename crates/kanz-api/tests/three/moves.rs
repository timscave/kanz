//! The table of `docs/architecture/sync.md`, "The states of a copy", and which of its rows the runs came
//! to.

use std::collections::BTreeMap;

use kanz_sync::states::{Kind, Place};

use crate::net::{Move, NONE};

const DESIGN: &str = include_str!("../../../../docs/architecture/sync.md");

/// What nothing brings about yet, and the issue that it comes with.
fn later(place: Option<Place>, kind: Kind) -> Option<&'static str> {
    match (kind, place) {
        (Kind::Empty, _) => Some("#119, with `offline.db`"),
        // Until then a new change is refused while the main server is away.
        (Kind::Write, Some(Place::Syncing | Place::Offline | Place::NeedsAttention)) => {
            Some("#119, with `offline.db`")
        }
        // Only a new change finds out there that the budget file is gone.
        (Kind::Gap, Some(Place::Offline | Place::NeedsAttention)) => {
            Some("#119, with `offline.db`")
        }
        (Kind::Mine | Kind::Theirs, _) => Some("#122, with the conflicts"),
        _ => None,
    }
}

/// What the table says of a state and an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    Happens,
    /// "Cannot happen".
    Never,
    Later(&'static str),
}

/// The rows of the table, in their order.
pub fn table() -> Vec<(Move, Says)> {
    let (_, table) = DESIGN
        .split_once("| State | Event | Next state | What is done |")
        .expect("the table is in sync.md");
    let place = |word: &str| {
        let known = Place::ALL.iter().map(|place| place.word());
        known.chain([NONE]).find(|known| *known == word)
    };
    let rows = table.lines().skip(2);
    rows.take_while(|line| line.starts_with('|'))
        .map(|line| {
            let mut cells = line.split('|').skip(1).map(str::trim);
            let mut word = || cells.next().unwrap().trim_matches('`');
            let (from, by, to) = (word(), word(), word());
            let kind = Kind::ALL.iter().find(|kind| kind.word() == by).unwrap();
            let state = Place::ALL.iter().find(|place| place.word() == from);
            let says = match later(state.copied(), *kind) {
                Some(issue) => Says::Later(issue),
                None if word().contains("Cannot happen") => Says::Never,
                None => Says::Happens,
            };
            let one = (place(from).unwrap(), kind.word(), place(to).unwrap());
            (one, says)
        })
        .collect()
}

/// How often each row was reached, those that have to wait, and those that the table does not have.
pub struct Count {
    pub text: String,
    /// The rows that can happen and did not.
    pub missing: Vec<Move>,
    /// What the table says cannot happen, and did.
    pub wrong: Vec<Move>,
}

pub fn count(reached: &BTreeMap<Move, u32>) -> Count {
    let mut count = Count {
        text: String::new(),
        missing: Vec::new(),
        wrong: Vec::new(),
    };
    for (one, says) in table() {
        let many = reached.get(&one).copied().unwrap_or(0);
        let more = match (says, many) {
            (Says::Happens, 0) => {
                count.missing.push(one);
                "  not reached"
            }
            (Says::Never, 0) => "  cannot happen",
            (Says::Later(issue), 0) => issue,
            (Says::Happens, _) => "",
            (Says::Never | Says::Later(_), _) => {
                count.wrong.push(one);
                "  the table says that this cannot happen yet"
            }
        };
        let (from, by, to) = one;
        count.text += &format!("{many:>8} {from} by {by}: {to} {more}\n");
    }
    // A machine that is no copy has no row.
    let rows: Vec<_> = table().into_iter().map(|(one, _)| one).collect();
    for (one, many) in reached {
        let (from, by, to) = one;
        if *from == NONE {
            count.text += &format!("{many:>8} {from} by {by}: {to}\n");
        } else if !rows.contains(one) {
            count.wrong.push(*one);
        }
    }
    count
}
