//! The budget as the page holds it: what the server confirmed, the writes that wait for their
//! answer, and the budget with those in it, which is the one shown.
//!
//! The answer to a write and the change in the event stream are two ways the same version comes,
//! and either may be first. While a write is sent and has no answer, what comes is kept and not
//! taken in: it may be that very write, and it would show twice.
//!
//! The server may change to another file in the meantime (R49 to R52). Versions of two files say
//! nothing about each other, so an answer is only taken in when it is of the file that was loaded
//! last. Between two histories the numbers of the records say nothing either, so a write stays with
//! the history it was made for and is never shown on another.

use std::collections::BTreeMap;

use kanz_core::{Budget, Change, Date, Entity, Id, Snapshot, made};
use kanz_ops::{Context, LaterChange, PROVISIONAL, Problem, history};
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
    /// Which opening of a file it is of, `Kanz-Opened`.
    pub opened: &'a str,
    /// The first part of it. With another one, a number may stand for another record.
    pub history: &'a str,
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
    /// Done by the server, at this version of the file that was loaded last.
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
    /// The history it was made for: its numbers are of that one.
    history: String,
    stage: Stage,
    /// The number its first new record gets.
    first: Id,
    /// The records it makes, as it was planned last.
    made: Vec<(Entity, usize, Id)>,
}

/// A budget as it came, and which opening of a file it is of.
struct Loaded {
    start: Start,
    opened: String,
}

struct Arrived {
    patch: Vec<Change>,
    /// Nothing when it came with an answer, which does not say.
    next: Option<Next>,
}

/// Predicted records are far below zero, where no other number of an input is.
const PREDICTED: Id = PROVISIONAL;
/// The most records one write makes of a kind, times the kinds there are.
const APART: Id = 100_000;
const HIGHEST_PREDICTED: Id = -1_000_000_000_000;

pub struct Page {
    confirmed: Budget,
    /// Which opening of a file the confirmed budget is of.
    opened: String,
    known: Known,
    today: Date,
    next: Next,
    waiting: Vec<Waiting>,
    /// The confirmed budget with the waiting writes in it. Nothing when none could be planned.
    shown: Option<Budget>,
    planned: Vec<Change>,
    arrived: BTreeMap<u64, Arrived>,
    /// A budget loaded while a write had no answer.
    fresh: Option<Loaded>,
    /// The numbers the server gave to predicted records.
    real: Names,
    writes: Id,
    turn: u64,
    lost: bool,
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

    /// Another file of the same history was loaded: it has the records of all that was done before.
    fn move_to_another_file(&mut self) {
        self.0.values_mut().for_each(|(_, since)| *since = 0);
    }
}

impl Page {
    pub fn new(start: Start, opened: String) -> Self {
        let mut page = Self {
            confirmed: Budget::default(),
            opened: opened.clone(),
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
        page.load(start, opened);
        page
    }

    pub fn status(&self) -> Status<'_> {
        Status {
            version: self.confirmed.version,
            opened: &self.opened,
            history: history(&self.opened),
            follow: self.latest().1,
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

    /// The file that was loaded last, and the version it had.
    fn latest(&self) -> (&str, u64) {
        match &self.fresh {
            Some(Loaded { start, opened }) => (opened, start.version),
            None => (&self.opened, self.confirmed.version),
        }
    }

    pub fn load(&mut self, start: Start, opened: String) {
        self.lost = false;
        // The stream comes back with everything after it.
        self.arrived.clear();
        if opened != self.latest().0 {
            // Another file has every write that was done on the one before (R51).
            self.waiting
                .retain(|one| !matches!(one.stage, Stage::Done(_)));
        }
        self.fresh = Some(Loaded { start, opened });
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

    /// Shows a write. What it would do comes back when it can be told here. `made_for` is the
    /// opening that its form was of, and the one that is shown when there is none.
    pub fn write(
        &mut self,
        key: String,
        call: Call,
        made_for: Option<&str>,
    ) -> Option<WriteResult> {
        self.writes += 1;
        let mut one = Waiting {
            key,
            call,
            history: history(made_for.unwrap_or(&self.opened)).to_owned(),
            stage: Stage::Queued,
            first: PREDICTED + self.writes * APART,
            made: Vec::new(),
        };
        let is_here = one.history == history(&self.opened);
        let planned = is_here
            .then(|| self.plan(&one.call, one.first).ok())
            .flatten();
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
        if one.history != history(&self.opened) {
            return Err(kanz_ops::replaced());
        }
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

    /// The server did a write. `opened` is the file that the answer is of. When that is another one than
    /// was loaded last, the write is over, and the version and the patch say nothing here: the snapshot
    /// has the change, or the stream brings it (R51).
    pub fn answered(&mut self, key: &str, opened: &str, version: u64, patch: Option<Vec<Change>>) {
        let (latest, loaded) = self.latest();
        let is_here = opened == latest;
        let same_numbers = history(opened) == history(latest);
        if let Some(at) = self.waiting.iter().position(|one| one.key == key) {
            let one = &mut self.waiting[at];
            one.stage = Stage::Done(version);
            let since = if is_here { version } else { 0 };
            let real = made(patch.as_deref().unwrap_or_default());
            for entity in Entity::ALL {
                let of = |all: &[(Entity, usize, Id)]| -> Vec<Id> {
                    let some = all.iter().filter(|(one, ..)| one == entity);
                    some.map(|&(.., id)| id).collect()
                };
                let (predicted, real) = (of(&one.made), of(&real));
                // The server may have made fewer. Which is which is then not told.
                if same_numbers && predicted.len() == real.len() {
                    let real = real.into_iter().map(|id| (id, since));
                    self.real.0.extend(predicted.into_iter().zip(real));
                }
            }
            if !is_here {
                self.waiting.remove(at);
            }
        }
        if let Some(patch) = patch
            && is_here
            && version > loaded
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
            made_before: false,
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
        // One of another history is never this change, and may wait for long.
        let here = history(self.latest().0);
        let unanswered = |one: &Waiting| one.stage == Stage::Sent && one.history == here;
        if self.waiting.iter().any(unanswered) {
            return;
        }
        if let Some(Loaded { start, opened }) = self.fresh.take() {
            if history(&opened) != history(&self.opened) {
                self.real = Names::default();
            } else if opened != self.opened {
                self.real.move_to_another_file();
            }
            self.opened = opened;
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
            if one.history != history(&self.opened) {
                continue;
            }
            if let Ok(planned) = self.plan(&one.call, one.first) {
                self.take(one, planned);
            }
        }
        self.waiting = waiting;
    }
}
