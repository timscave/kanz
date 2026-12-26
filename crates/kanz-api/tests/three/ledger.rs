//! What each person asked for and what they were told, and whether the budget has it at the end.

use std::collections::{BTreeMap, BTreeSet};

use kanz_core::{Entity, Id};
use kanz_ops::Code;
use kanz_store::{ApplicationKind, Logged, Touch};
use serde_json::Value;

use crate::machine::Answer;
use crate::net::NAMES;

/// Something that may never be so. Its name stands in "Tests" of `docs/architecture/sync.md`.
#[derive(Clone, Debug)]
pub struct Failure {
    pub rule: &'static str,
    pub what: String,
}

impl Failure {
    pub fn of(rule: &'static str, what: impl Into<String>) -> Self {
        let what = what.into();
        Self { rule, what }
    }
}

/// What the caller of a write was told.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Saved,
    Queued,
    /// The budget was already as the change would leave it.
    NothingToDo,
    Refused(Code, String),
    /// Nobody was told anything: the machine was killed, or whoever asked gave up.
    Nothing,
}

impl Told {
    /// Whether it says what became of the change. A machine that cannot answer just now says nothing of
    /// a change that was asked for before.
    fn says_it(&self) -> bool {
        let of_the_machine = |code: &Code| {
            matches!(
                code,
                Code::Internal | Code::DiskFull | Code::NoBudget | Code::Busy
            )
        };
        !matches!(self, Self::Refused(code, _) if of_the_machine(code))
    }

    pub fn by(answer: Option<&Answer>) -> Self {
        let Some(answer) = answer else {
            return Self::Nothing;
        };
        if answer.status == 200 {
            return match answer.body["queued"] == true {
                true => Self::Queued,
                false => Self::Saved,
            };
        }
        let code = serde_json::from_value(answer.body["code"].clone());
        match code.unwrap_or(Code::Internal) {
            Code::NothingToDo => Self::NothingToDo,
            code => Self::Refused(code, answer.body["message"].to_string()),
        }
    }
}

/// A change that somebody asked for.
pub struct Asked {
    /// Its key, as the one who asked gave it.
    pub key: String,
    pub who: usize,
    pub name: &'static str,
    pub method: axum::http::Method,
    pub path: String,
    pub body: Value,
    /// Which budget its maker had in front of them.
    pub opened: Option<String>,
    /// In the order that they came.
    pub told: Vec<Told>,
}

/// A row of a queue at the end.
pub struct Row {
    pub state: String,
    pub based_on: u64,
}

/// What a machine has at the end.
pub struct Has {
    /// What its keys begin with.
    pub name: String,
    pub queue: BTreeMap<String, Row>,
}

#[derive(Default)]
pub struct Ledger {
    pub asked: Vec<Asked>,
    /// The keys of what a person left behind, by joining with another budget here.
    pub left: BTreeSet<String>,
}

/// A record, as it is told apart from every other one.
fn record(row: &kanz_store::LoggedRow) -> (Entity, Id, String) {
    let change = row.change().unwrap();
    let touch = Touch::of(&change, false);
    // The category and the month of an assigned amount are not said by themselves.
    let which = match row.entity {
        Entity::Assignment => {
            let side = row.after.as_ref().or(row.before.as_ref()).unwrap();
            let side: Value = serde_json::from_str(side.get()).unwrap();
            format!("{} {}", side["category"], side["month"])
        }
        _ => String::new(),
    };
    (row.entity, touch.record, which)
}

/// The records that an application replaced (R23).
fn replaced(one: &Logged) -> BTreeSet<(Entity, Id, String)> {
    let input: Value = one.input.as_ref().map_or(Value::Null, |input| {
        serde_json::from_str(input.get()).unwrap()
    });
    let sets = one.change.operation == "assign"
        && (!input["amount"].is_null() || !input["like"].is_null());
    let of_an_undo = one.kind != ApplicationKind::Do;
    let is_replaced = |row: &&kanz_store::LoggedRow| match row.entity {
        Entity::Assignment => sets || of_an_undo,
        _ => row.before.is_some(),
    };
    one.rows.iter().filter(is_replaced).map(record).collect()
}

/// All that one write did. An undo that takes the later changes with it is several applications, and
/// the last one has the key.
fn whole<'a>(log: &'a [Logged], made: &Logged) -> &'a [Logged] {
    let end = log.partition_point(|one| one.version <= made.version);
    let is_part = |one: &&Logged| {
        one.key.is_none() && one.kind != ApplicationKind::Do && !one.change.automatic
    };
    let more = log[..end - 1].iter().rev().take_while(is_part).count();
    &log[end - 1 - more..end]
}

impl Ledger {
    /// Holds what everyone was told against the budget that all of them have.
    pub fn holds(&self, log: &[Logged], machines: &[Has]) -> Result<(), Failure> {
        let by_key: BTreeMap<_, _> = log
            .iter()
            .filter_map(|one| Some((one.key.clone()?, one)))
            .collect();
        for asked in &self.asked {
            let made = |one: &&Logged| {
                one.kind == ApplicationKind::Do && one.change.reason.as_ref() == Some(&asked.key)
            };
            let times = log.iter().filter(made).count();
            if times > 1 {
                let what = format!("{} is in History {times} times", self.says(asked));
                return Err(Failure::of("once", what));
            }
            let machine = &machines[asked.who];
            let key = format!("{}/{}", machine.name, asked.key);
            let row = machine.queue.get(&key);
            self.is_as_told(asked, &key, by_key.get(&key).copied(), row)?;
            if let Some(one) = by_key.get(&key) {
                self.replaced_nothing_unseen(asked, one, row, log)?;
            }
        }
        Ok(())
    }

    fn says(&self, asked: &Asked) -> String {
        format!(
            "{} of {} ({}, {}), told {:?},",
            asked.key, NAMES[asked.who], asked.name, asked.body, asked.told
        )
    }

    fn is_as_told(
        &self,
        asked: &Asked,
        key: &str,
        made: Option<&Logged>,
        row: Option<&Row>,
    ) -> Result<(), Failure> {
        let was = |told: &Told| asked.told.contains(told);
        let was_left = self.left.contains(key);
        if made.is_some() {
            let last = asked.told.iter().rfind(|told| told.says_it());
            let was_refused = matches!(last, Some(Told::Refused(..) | Told::NothingToDo));
            // Nobody ever said more than that it cannot be done now.
            if was_refused || (last.is_none() && !asked.told.is_empty()) {
                let what = format!("{} was made", self.says(asked));
                return Err(Failure::of("refused is not made", what));
            }
            return Ok(());
        }
        if was_left {
            return Ok(());
        }
        if was(&Told::Saved) {
            let what = format!("{} is not there", self.says(asked));
            return Err(Failure::of("saved is there", what));
        }
        if was(&Told::Queued) {
            let state = row.map(|row| row.state.as_str());
            if !matches!(state, Some("saved" | "conflict" | "dropped")) {
                let what = format!("{} is nowhere. Its row: {state:?}", self.says(asked));
                return Err(Failure::of("queued is not lost", what));
            }
        }
        Ok(())
    }

    /// What its maker had not seen, whoever did it.
    fn replaced_nothing_unseen(
        &self,
        asked: &Asked,
        made: &Logged,
        row: Option<&Row>,
        log: &[Logged],
    ) -> Result<(), Failure> {
        // One who waited is held to what they said. For one who did not, the machine has to know what
        // the budget was that they saw.
        let said = asked.body["based_on"].as_u64();
        let waited = asked.told.first() == Some(&Told::Saved);
        let seen = match (said, waited, row) {
            (Some(said), _, _) => said,
            (None, false, Some(row)) => row.based_on,
            _ => return Ok(()),
        };
        let whole = whole(log, made);
        let first = whole.first().map_or(made.version, |first| first.version);
        let replaces: BTreeSet<_> = whole.iter().flat_map(replaced).collect();
        let own: Option<Id> = asked.body["change"].as_i64();
        for between in log {
            let is_between = between.version > seen && between.version < first;
            if !is_between || between.change.automatic || Some(between.change.id) == own {
                continue;
            }
            let touched: BTreeSet<_> = between.rows.iter().map(record).collect();
            if let Some(which) = touched.intersection(&replaces).next() {
                let what = format!(
                    "{} saw version {seen}. As version {} it replaced {which:?}, which version {} \
                     (\"{}\") had changed",
                    self.says(asked),
                    made.version,
                    between.version,
                    between.change.did,
                );
                return Err(Failure::of("nothing unseen is replaced", what));
            }
        }
        Ok(())
    }
}
