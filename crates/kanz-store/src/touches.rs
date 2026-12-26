//! What a change touches, and whether it adds to that or replaces it (R23 and R24 in
//! `docs/architecture/sync.md`). Two changes depend on each other, or are in each other's way, by this.

use std::collections::{BTreeMap, BTreeSet};

use kanz_core::{Assignment, Change, Entity, Id, Month};
use serde_json::{Value, json};

use crate::numbers::{Given, Numbered, REAL_NUMBERS_END};

/// Something that a change touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Subject {
    /// A record, by its number in the log.
    Record(Entity, Id),
    /// An assigned amount, by its category and its month.
    Assigned(Id, Month),
    /// The transactions of an account. What is worked out from all of them rests on this, and each
    /// change of one of them touches it, also when that one is new.
    TransactionsOf(Id),
}

/// The word for the transactions of an account in `queue.db`.
const TRANSACTIONS: &str = "transactions";

impl Subject {
    /// The record in the log. Nothing for what stands for many.
    pub fn record(self) -> Option<(Entity, Id)> {
        match self {
            Self::Record(entity, id) => Some((entity, id)),
            Self::Assigned(category, month) => {
                Some((Entity::Assignment, Assignment::id(category, month)))
            }
            Self::TransactionsOf(_) => None,
        }
    }

    /// The same with other numbers. Nothing for one that `number` has none for.
    pub fn numbered(self, number: impl Fn(Id) -> Option<Id>) -> Option<Self> {
        Some(match self {
            Self::Record(entity, id) => Self::Record(entity, number(id)?),
            Self::Assigned(category, month) => Self::Assigned(number(category)?, month),
            Self::TransactionsOf(account) => Self::TransactionsOf(number(account)?),
        })
    }

    /// The number that it is found by.
    pub fn number(self) -> Id {
        match self {
            Self::Record(_, id) | Self::Assigned(id, _) | Self::TransactionsOf(id) => id,
        }
    }
}

/// What a change does to something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// It is new. On `kanz.db` its number is a guess of this machine: the main server may give that one to
    /// something else.
    Makes,
    /// What others did to it is no reason to ask anybody.
    Adds,
    Replaces,
}

impl Does {
    const ALL: [Self; 3] = [Self::Makes, Self::Adds, Self::Replaces];

    fn word(self) -> &'static str {
        match self {
            Self::Makes => "makes",
            Self::Adds => "adds",
            Self::Replaces => "replaces",
        }
    }
}

/// Something that a change touches, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Touch {
    pub on: Subject,
    pub does: Does,
}

impl Touch {
    pub fn of(change: &Change, does: Does) -> Self {
        let on = match change {
            Change::Assignment(delta) => (delta.after.as_ref().or(delta.before.as_ref()))
                .map(|one| Subject::Assigned(one.category, one.month)),
            _ => None,
        };
        Self {
            on: on.unwrap_or_else(|| Subject::Record(change.entity(), change.id())),
            does,
        }
    }

    pub fn replaces(self) -> bool {
        self.does == Does::Replaces
    }

    fn write(self) -> Value {
        let does = self.does.word();
        match self.on {
            Subject::Record(entity, id) => json!([entity, id, does]),
            Subject::Assigned(category, month) => {
                json!([Entity::Assignment, category, month, does])
            }
            Subject::TransactionsOf(account) => json!([TRANSACTIONS, account, does]),
        }
    }

    fn read(value: &Value) -> Option<Self> {
        fn part<T: serde::de::DeserializeOwned>(value: &Value) -> Option<T> {
            serde_json::from_value(value.clone()).ok()
        }
        let (on, does) = match value.as_array()?.as_slice() {
            [kind, account, does] if kind == TRANSACTIONS => {
                (Subject::TransactionsOf(account.as_i64()?), does)
            }
            [entity, id, does] => (Subject::Record(part(entity)?, id.as_i64()?), does),
            [_, category, month, does] => {
                (Subject::Assigned(category.as_i64()?, part(month)?), does)
            }
            _ => return None,
        };
        let does = does.as_str()?;
        let does = Does::ALL.into_iter().find(|one| one.word() == does)?;
        Some(Self { on, does })
    }
}

/// The numbers among these touches that this machine guessed. What a change does to something with one of
/// them, it does to something that it makes itself.
pub fn guessed(touches: &[Touch]) -> BTreeSet<Id> {
    let guessed =
        |touch: &&Touch| touch.does == Does::Makes && touch.on.number() <= REAL_NUMBERS_END;
    (touches.iter().filter(guessed))
        .map(|touch| touch.on.number())
        .collect()
}

/// What a change touches, with the temporary numbers of what it makes in the place of those that this machine
/// guessed. A change that was planned on `kanz.db` has none until an `offline.db` is made.
pub(crate) fn as_given(touches: &[Touch], given: &Given) -> Vec<Touch> {
    let (mut places, mut known) = (BTreeMap::new(), BTreeMap::new());
    for touch in touches {
        if let Subject::Record(entity, id) = touch.on
            && touch.does == Does::Makes
        {
            let place = places.entry(entity).or_insert(0);
            let temporary = given.get(Numbered::Record(entity), *place);
            known.extend(temporary.map(|temporary| (id, temporary)));
            *place += 1;
        }
    }
    let number = |id| Some(known.get(&id).copied().unwrap_or(id));
    let with = |touch: &Touch| {
        let on = touch.on.numbered(number)?;
        Some(Touch { on, ..*touch })
    };
    touches.iter().filter_map(with).collect()
}

/// What a change touches, with the numbers of a file. `known` has them for the temporary ones. What is not
/// there is left out: nobody else can have touched it.
pub fn in_the_numbers_of(touches: &[Touch], known: impl Fn(Id) -> Option<Id>) -> Vec<Touch> {
    let guessed = guessed(touches);
    let number = |id| match id > REAL_NUMBERS_END {
        true => known(id),
        false => Some(id).filter(|id| !guessed.contains(id)),
    };
    let there = |touch: &Touch| {
        let on = touch.on.numbered(number)?;
        Some(Touch { on, ..*touch })
    };
    touches.iter().filter_map(there).collect()
}

pub(crate) fn write_touches(touches: &[Touch]) -> String {
    Value::Array(touches.iter().map(|one| one.write()).collect()).to_string()
}

pub(crate) fn read_touches(text: &str) -> Option<Vec<Touch>> {
    let all: Vec<Value> = serde_json::from_str(text).ok()?;
    // Another version of Kanz had records that this one has none of, as 0.1.0 had payees. Nobody can
    // have changed one here.
    let is_known = |one: &&Value| match one.get(0) {
        Some(Value::String(kind)) if kind == TRANSACTIONS => true,
        Some(kind @ Value::String(_)) => serde_json::from_value::<Entity>(kind.clone()).is_ok(),
        _ => true,
    };
    all.iter().filter(is_known).map(Touch::read).collect()
}

/// Whether one of two changes rests on something that the other one touches (R29).
pub(crate) fn depend(one: &[Touch], other: &[Touch]) -> bool {
    let rests = |all: &[Touch]| -> BTreeSet<Subject> {
        let replaced = all.iter().filter(|touch| touch.replaces());
        replaced.map(|touch| touch.on).collect()
    };
    let is_in = |all: &[Touch], rests: &BTreeSet<Subject>| {
        !rests.is_empty() && all.iter().any(|touch| rests.contains(&touch.on))
    };
    is_in(other, &rests(one)) || is_in(one, &rests(other))
}
