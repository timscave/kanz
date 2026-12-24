//! The budget as the page holds it: what the server confirmed, the writes that wait for their
//! answer, and the budget with those in it, which is the one shown.
//!
//! The answer to a write and the change in the event stream are two ways the same version comes,
//! and either may be first. While a write is sent and has no answer, what comes is kept and not
//! taken in: it may be that very write, and it would show twice.

use std::collections::BTreeMap;

use kanz_core::{Budget, Change, Date, Entity, Id, Snapshot};
use kanz_ops::{Context, LaterChange, Problem};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::at_hand::{AtHand, Known};
use crate::plan::{No, Planned, WriteResult, plan};
use crate::{Answer, Call};

/// What the server gives to start from.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Start {
    pub version: u64,
    pub today: Date,
    pub snapshot: Snapshot,
    // Not `Next` flattened: a snapshot is long, and that would read it twice.
    pub undo: Option<LaterChange>,
    pub redo: Option<LaterChange>,
}

/// A change as the event stream has it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Published {
    pub version: u64,
    pub change: Id,
    pub kind: Kind,
    pub did: String,
    pub patch: Vec<Change>,
    pub undo: Option<LaterChange>,
    pub redo: Option<LaterChange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Do,
    Undo,
    Redo,
}

/// Where the page stands, after everything that may move it.
#[derive(Debug, Serialize)]
pub struct Status<'a> {
    /// The version the server confirmed.
    pub version: u64,
    /// The version to follow the event stream from.
    pub follow: u64,
    /// Another number each time what is shown may have changed.
    pub turn: u64,
    pub today: Date,
    pub undo: Option<&'a LaterChange>,
    pub redo: Option<&'a LaterChange>,
    /// Whether those two are of this version: an answer does not say, and the stream is not here
    /// yet.
    pub next_is_known: bool,
    /// A change did not fit: the page has to load the budget again.
    pub lost: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Queued,
    /// Sent, maybe more than once, with no answer yet.
    Sent,
    /// Done by the server, at this version.
    Done(u64),
}

/// What Undo and Redo would do now.
#[derive(Default)]
struct Next {
    /// The version it is of.
    at: u64,
    undo: Option<LaterChange>,
    redo: Option<LaterChange>,
}

struct Waiting {
    key: String,
    call: Call,
    stage: Stage,
    /// The number its first new record gets.
    first: Id,
    /// The records it makes, as it was planned last.
    made: Vec<(Entity, Id)>,
}

struct Arrived {
    patch: Vec<Change>,
    /// Nothing when it came with an answer, which does not say.
    next: Option<Next>,
}

/// Predicted records are far below zero, where no amount and no other number is.
const PREDICTED: Id = -4_000_000_000_000;
/// The most records one write makes.
const APART: Id = 100_000;
const HIGHEST_PREDICTED: Id = -1_000_000_000_000;

pub struct Page {
    confirmed: Budget,
    known: Known,
    today: Date,
    next: Next,
    waiting: Vec<Waiting>,
    /// The confirmed budget with the waiting writes in it. Nothing when none could be planned.
    shown: Option<Budget>,
    planned: Vec<Change>,
    arrived: BTreeMap<u64, Arrived>,
    /// A budget loaded while a write had no answer.
    fresh: Option<Start>,
    /// The numbers the server gave to predicted records.
    real: Names,
    writes: Id,
    turn: u64,
    lost: bool,
}

/// The records that take a number of their own.
fn made(changes: &[Change]) -> Vec<(Entity, Id)> {
    let own = |change: &Change| match change {
        Change::Account(delta) => delta.before.is_none(),
        Change::Group(delta) => delta.before.is_none(),
        Change::Category(delta) => delta.before.is_none(),
        Change::Payee(delta) => delta.before.is_none(),
        Change::Transaction(delta) => delta.before.is_none(),
        _ => false,
    };
    changes
        .iter()
        .filter(|change| own(change))
        .map(|change| (change.entity(), change.id()))
        .collect()
}

/// Predicted numbers, each with the real one and the version it came with.
#[derive(Default)]
struct Names(BTreeMap<Id, (Id, u64)>);

impl Names {
    /// Puts the real numbers known at a version in place of the predicted ones. False when one has
    /// none.
    fn put(&self, value: &mut Value, version: u64) -> bool {
        match value {
            Value::Number(number) => match number.as_i64() {
                Some(id) if id < HIGHEST_PREDICTED => match self.0.get(&id) {
                    Some(&(real, since)) if since <= version => {
                        *value = real.into();
                        true
                    }
                    _ => false,
                },
                _ => true,
            },
            Value::Array(all) => self.put_each(all.iter_mut(), version),
            Value::Object(fields) => self.put_each(fields.values_mut(), version),
            _ => true,
        }
    }

    /// Every one of them, even after one that has none.
    fn put_each<'a>(&self, all: impl Iterator<Item = &'a mut Value>, version: u64) -> bool {
        let mut found = true;
        for one in all {
            found &= self.put(one, version);
        }
        found
    }
}

impl Page {
    pub fn new(start: Start) -> Self {
        let mut page = Self {
            confirmed: Budget::default(),
            known: Known::default(),
            today: start.today,
            next: Next::default(),
            waiting: Vec::new(),
            shown: None,
            planned: Vec::new(),
            arrived: BTreeMap::new(),
            fresh: None,
            real: Names::default(),
            writes: 0,
            turn: 0,
            lost: false,
        };
        page.load(start);
        page
    }

    pub fn status(&self) -> Status<'_> {
        Status {
            version: self.confirmed.version,
            follow: self
                .fresh
                .as_ref()
                .map_or(self.confirmed.version, |start| start.version),
            turn: self.turn,
            today: self.today,
            undo: self.next.undo.as_ref(),
            redo: self.next.redo.as_ref(),
            next_is_known: self.next.at == self.confirmed.version,
            lost: self.lost,
        }
    }

    /// The budget as it is shown.
    pub fn budget(&self) -> &Budget {
        self.shown.as_ref().unwrap_or(&self.confirmed)
    }

    pub fn today(&self) -> Date {
        self.today
    }

    pub fn load(&mut self, start: Start) {
        self.lost = false;
        // The stream comes back with everything after it.
        self.arrived.clear();
        self.fresh = Some(start);
        self.settle();
    }

    pub fn event(&mut self, published: Published) {
        if published.version > self.confirmed.version || self.fresh.is_some() {
            let arrived = Arrived {
                patch: published.patch,
                next: Some(Next {
                    at: published.version,
                    undo: published.undo,
                    redo: published.redo,
                }),
            };
            self.arrived.insert(published.version, arrived);
            self.settle();
        } else if published.version == self.confirmed.version {
            // Its patch came with the answer, and this comes with it.
            self.next = Next {
                at: published.version,
                undo: published.undo,
                redo: published.redo,
            };
        }
    }

    pub fn day(&mut self, today: Date) {
        self.today = today;
        self.show();
    }

    /// Shows a write. What it would do comes back when it can be told here.
    pub fn write(&mut self, key: String, call: Call) -> Option<WriteResult> {
        self.writes += 1;
        let mut one = Waiting {
            key,
            call,
            stage: Stage::Queued,
            first: PREDICTED + self.writes * APART,
            made: Vec::new(),
        };
        let planned = self.plan(&one.call, one.first).ok();
        self.turn += 1;
        let result = planned.map(|planned| self.take(&mut one, planned));
        self.waiting.push(one);
        result
    }

    /// The input of a waiting write as the server knows its records. From here on it may be done.
    pub fn send(&mut self, key: &str) -> Result<Value, Problem> {
        let gone = || Problem::refused("This was not saved, because what it is about was not.");
        let one = self
            .waiting
            .iter_mut()
            .find(|one| one.key == key)
            .ok_or_else(gone)?;
        let mut input = one.call.input.clone();
        // The server is ahead of what is confirmed here.
        if !self.real.put(&mut input, u64::MAX) {
            return Err(gone());
        }
        one.stage = Stage::Sent;
        Ok(input)
    }

    /// An input for the server, with the real numbers of predicted records.
    pub fn real(&self, mut input: Value) -> Result<Value, Problem> {
        if self.real.put(&mut input, u64::MAX) {
            return Ok(input);
        }
        Err(Problem::refused("What this is about is not saved yet."))
    }

    pub fn answered(&mut self, key: &str, version: u64, patch: Option<Vec<Change>>) {
        if let Some(one) = self.waiting.iter_mut().find(|one| one.key == key) {
            one.stage = Stage::Done(version);
            let real = made(patch.as_deref().unwrap_or_default());
            for entity in Entity::ALL {
                let of = |all: &[(Entity, Id)]| -> Vec<Id> {
                    let some = all.iter().filter(|(one, _)| one == entity);
                    some.map(|&(_, id)| id).collect()
                };
                let (predicted, real) = (of(&one.made), of(&real));
                // A payee may have been there by then. Which is which is then not told.
                if predicted.len() == real.len() {
                    let real = real.into_iter().map(|id| (id, version));
                    self.real.0.extend(predicted.into_iter().zip(real));
                }
            }
        }
        if let Some(patch) = patch
            && version > self.confirmed.version
        {
            let arrived = Arrived { patch, next: None };
            self.arrived.entry(version).or_insert(arrived);
        }
        self.settle();
    }

    pub fn refused(&mut self, key: &str) {
        self.waiting.retain(|one| one.key != key);
        self.settle();
    }

    pub fn read(&self, mut call: Call) -> Answer {
        let Some(read) = kanz_ops::read(&call.name) else {
            return Answer::Unknown;
        };
        self.real.put(&mut call.input, self.confirmed.version);
        let ledger = AtHand::some(&self.known, &self.planned);
        let context = Context {
            budget: self.budget(),
            ledger: &ledger,
            today: self.today,
            next_id: 0,
        };
        (read.answer)(call.input, &context).into()
    }

    /// What a write would do to what is shown.
    pub fn preview(&self, call: &Call) -> Answer {
        match self.plan(call, PREDICTED) {
            Ok(planned) => crate::value(&planned.result),
            Err(No::Problem(problem)) => Answer::Problem(problem),
            Err(No::NotAtHand) => Answer::Unknown,
        }
    }

    fn plan(&self, call: &Call, first: Id) -> Result<Planned, No> {
        let mut call = call.clone();
        self.real.put(&mut call.input, self.confirmed.version);
        let ledger = AtHand::some(&self.known, &self.planned);
        plan(call, self.budget(), &ledger, self.today, first)
    }

    fn take(&mut self, one: &mut Waiting, planned: Planned) -> WriteResult {
        one.made = made(&planned.changes);
        self.planned.extend(planned.changes);
        self.shown = Some(planned.budget);
        planned.result
    }

    /// Takes in what came, as far as it can.
    fn settle(&mut self) {
        if self.waiting.iter().any(|one| one.stage == Stage::Sent) {
            return;
        }
        if let Some(start) = self.fresh.take() {
            self.confirmed = Budget::from(start.snapshot);
            self.confirmed.version = start.version;
            self.known = Known::of(&self.confirmed);
            self.today = start.today;
            self.next = Next {
                at: start.version,
                undo: start.undo,
                redo: start.redo,
            };
        }
        while let Some(arrived) = self.arrived.remove(&(self.confirmed.version + 1)) {
            // The server proved it before it told.
            if self.confirmed.replay(&arrived.patch).is_err() {
                self.lost = true;
                break;
            }
            self.confirmed.version += 1;
            self.known.learn(&arrived.patch);
            if let Some(next) = arrived.next {
                self.next = next;
            }
        }
        let version = self.confirmed.version;
        self.arrived.retain(|&at, _| at > version);
        self.waiting
            .retain(|one| !matches!(one.stage, Stage::Done(at) if at <= version));
        self.show();
    }

    /// Plans the waiting writes again, in their order, on what is confirmed.
    fn show(&mut self) {
        self.turn += 1;
        self.shown = None;
        self.planned.clear();
        let mut waiting = std::mem::take(&mut self.waiting);
        for one in &mut waiting {
            if let Ok(planned) = self.plan(&one.call, one.first) {
                self.take(one, planned);
            }
        }
        self.waiting = waiting;
    }
}
