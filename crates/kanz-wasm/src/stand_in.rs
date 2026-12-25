//! A stand-in for the server, for the mock mode and the tests of the page: the same operations on
//! a budget in memory, with a change log just large enough for Undo. It keeps nothing.

use std::collections::BTreeMap;

use kanz_core::{Assignment, Budget, Change, Date, Id, Money, Record, Transaction};
use kanz_ops::{Code, LaterChange, Problem, is_a_version};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::at_hand::{AtHand, Known};
use crate::page::Kind;
use crate::plan::{NextStep, No, WriteResult, plan};
use crate::{Answer, Call, Published, Start, value};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Starts a server on a budget, its transactions and its latest changes.
    Open {
        start: Box<Start>,
        transactions: Vec<Transaction>,
        #[serde(default)]
        changes: Vec<Published>,
    },
    /// `GET /v1/snapshot`
    Start,
    /// What `GET /v1/events` has after a version.
    Missed { after: u64 },
    /// A write, with the fields every write takes.
    Write(Call),
}

/// A change that can be undone and redone.
struct Done {
    id: Id,
    did: String,
    patch: Vec<Change>,
    applied: bool,
    /// The last time it was applied or undone.
    version: u64,
}

pub struct StandIn {
    budget: Budget,
    known: Known,
    today: Date,
    next_id: Id,
    done: Vec<Done>,
    published: Vec<Published>,
    /// The answers to the writes that had a key.
    answers: BTreeMap<String, Value>,
}

pub fn answer(server: &mut Option<StandIn>, ask: Ask) -> Answer {
    let ask = match ask {
        Ask::Open {
            start,
            transactions,
            changes,
        } => {
            *server = Some(StandIn::new(*start, transactions, changes));
            return Answer::Ok(Value::Null);
        }
        other => other,
    };
    let Some(server) = server else {
        return Answer::Problem(Problem::new(Code::Internal, "No stand-in was started."));
    };
    match ask {
        Ask::Open { .. } => Answer::Unknown,
        Ask::Start => value(&server.start()),
        Ask::Missed { after } => {
            let missed: Vec<_> = server
                .published
                .iter()
                .filter(|one| one.version > after)
                .collect();
            value(&missed)
        }
        Ask::Write(call) => server.write(call).into(),
    }
}

/// The highest number a record has.
fn highest(budget: &Budget, transactions: &[Transaction]) -> Id {
    let ids = budget
        .accounts()
        .iter()
        .map(|one| one.id())
        .chain(budget.groups().iter().map(|one| one.id()))
        .chain(budget.categories().iter().map(|one| one.id()))
        .chain(transactions.iter().map(|one| one.id))
        .max();
    ids.unwrap_or(0)
}

fn later(done: &Done) -> LaterChange {
    LaterChange {
        change: done.id,
        did: done.did.clone(),
    }
}

impl StandIn {
    fn new(start: Start, transactions: Vec<Transaction>, changes: Vec<Published>) -> Self {
        let mut budget = Budget::from(start.snapshot);
        budget.version = start.version;
        let mut done: Vec<Done> = Vec::new();
        for one in changes {
            match done.iter_mut().find(|earlier| earlier.id == one.change) {
                Some(earlier) => {
                    earlier.applied = one.kind != Kind::Undo;
                    earlier.version = one.version;
                }
                None if one.kind == Kind::Do => done.push(Done {
                    id: one.change,
                    did: one.did,
                    patch: one.patch,
                    applied: true,
                    version: one.version,
                }),
                None => {}
            }
        }
        Self {
            next_id: highest(&budget, &transactions) + 1,
            known: transactions.into_iter().collect(),
            budget,
            today: start.today,
            done,
            published: Vec::new(),
            answers: BTreeMap::new(),
        }
    }

    fn undo(&self) -> Option<LaterChange> {
        let applied = self.done.iter().filter(|one| one.applied);
        applied.max_by_key(|one| one.id).map(later)
    }

    fn redo(&self) -> Option<LaterChange> {
        let undone = self.done.iter().filter(|one| !one.applied);
        undone.max_by_key(|one| one.version).map(later)
    }

    fn start(&self) -> Start {
        Start {
            version: self.budget.version,
            today: self.today,
            snapshot: self.budget.snapshot(),
            undo: self.undo(),
            redo: self.redo(),
        }
    }

    fn write(&mut self, mut call: Call) -> Result<Value, Problem> {
        let mut own = Map::new();
        if let Some(fields) = call.input.as_object_mut() {
            for field in ["dry_run", "idempotency_key", "reason", "based_on", "patch"] {
                own.extend(fields.remove(field).map(|value| (field.to_owned(), value)));
            }
        }
        let dry = own.get("dry_run") == Some(&Value::Bool(true));
        let key = own.get("idempotency_key").and_then(Value::as_str);
        if let Some(answer) = key.and_then(|key| self.answers.get(key)) {
            return Ok(answer.clone());
        }
        let based_on = own.get("based_on").and_then(Value::as_u64);
        is_a_version(based_on, self.budget.version)?;
        let mut result = match call.name.as_str() {
            "undo" | "redo" => self.back(&call, based_on, dry)?,
            _ => self.plan(call, based_on, dry)?,
        };
        if own.get("patch") != Some(&Value::Bool(true)) {
            result.patch = None;
        }
        let answer = json!(result);
        if let Some(key) = key.filter(|_| !dry) {
            self.answers.insert(key.to_owned(), answer.clone());
        }
        Ok(answer)
    }

    fn plan(
        &mut self,
        call: Call,
        based_on: Option<u64>,
        dry: bool,
    ) -> Result<WriteResult, Problem> {
        let ledger = AtHand::all(&self.known);
        let planned =
            plan(call, &self.budget, &ledger, self.today, self.next_id).map_err(|no| match no {
                No::Problem(problem) => problem,
                No::NotAtHand => Problem::refused("The sample cannot show this."),
            })?;
        let mut result = planned.result;
        result.patch = Some(planned.changes.clone());
        if dry {
            return Ok(result);
        }
        if let Some(seen) = based_on {
            self.changed_since(seen, &planned.changes, None)?;
        }
        let version = self.budget.version + 1;
        let change = self.done.iter().map(|one| one.id).max().unwrap_or(0) + 1;
        self.done.push(Done {
            id: change,
            did: result.did.clone(),
            patch: planned.changes.clone(),
            applied: true,
            version,
        });
        self.budget = planned.budget;
        self.publish(change, Kind::Do, result.did.clone(), planned.changes);
        result.dry_run = false;
        result.change = Some(change);
        result.version = version;
        result.undo = Some(NextStep {
            operation: "undo",
            change,
        });
        Ok(result)
    }

    /// Refuses what touches a record that changed after `seen`. What was done with the change `named` is
    /// left out: it is the one that is undone or redone.
    fn changed_since(
        &self,
        seen: u64,
        changes: &[Change],
        named: Option<Id>,
    ) -> Result<(), Problem> {
        let touches = |one: &&Published| {
            one.version > seen
                && Some(one.change) != named
                && one.patch.iter().any(|earlier| {
                    changes
                        .iter()
                        .any(|now| (now.entity(), now.id()) == (earlier.entity(), earlier.id()))
                })
        };
        let since: Vec<_> = self.published.iter().filter(touches).collect();
        if since.is_empty() {
            return Ok(());
        }
        let mut problem = Problem::new(Code::Stale, "It changed since you opened it.")
            .next("Look at it again, then change it.");
        problem.changes = since
            .into_iter()
            .map(|one| LaterChange {
                change: one.change,
                did: one.did.clone(),
            })
            .collect();
        Err(problem)
    }

    /// Undoes or redoes a change.
    fn back(
        &mut self,
        call: &Call,
        based_on: Option<u64>,
        dry: bool,
    ) -> Result<WriteResult, Problem> {
        let undo = call.name == "undo";
        let next = if undo { self.undo() } else { self.redo() };
        let named = call.input["change"].as_i64();
        let id = named
            .or(next.map(|one| one.change))
            .ok_or_else(|| Problem::refused(format!("There is nothing to {}.", call.name)))?;
        let at = self.done.iter().position(|one| one.id == id);
        let at = at.ok_or_else(|| Problem::new(Code::NotFound, "The sample has not kept it."))?;
        let one = &self.done[at];
        if one.applied != undo {
            return Err(Problem::refused(format!("It is {}ne already.", call.name)));
        }
        if let Some(seen) = based_on.filter(|_| !dry) {
            self.changed_since(seen, &one.patch, named)?;
        }
        if undo && !dry && call.input["choice"] == "undo_later" {
            let touched = |later: &&Done| {
                let same = |a: &Change, b: &Change| (a.entity(), a.id()) == (b.entity(), b.id());
                let mut patch = later.patch.iter();
                later.applied && patch.any(|a| one.patch.iter().any(|b| same(a, b)))
            };
            let later = self.done[at + 1..].iter().rev().filter(touched);
            for change in later.map(|later| later.id).collect::<Vec<_>>() {
                let input = json!({"change": change});
                let name = "undo".to_owned();
                self.back(&Call { name, input }, None, false)?;
            }
        }
        let one = &self.done[at];
        let steps: Vec<Change> = if undo {
            one.patch
                .iter()
                .rev()
                .cloned()
                .map(Change::inverse)
                .collect()
        } else {
            one.patch.clone()
        };
        let mut after = self.budget.clone();
        let mut patch = Vec::new();
        for step in steps {
            let step = match step {
                Change::Assignment(delta) => {
                    let amount = |one: &Option<Assignment>| {
                        one.as_ref().map_or(Money::ZERO, |one| one.amount)
                    };
                    let by = amount(&delta.after) - amount(&delta.before);
                    let Some(one) = delta.after.or(delta.before) else {
                        continue;
                    };
                    let now = after.kept(one.category, one.month);
                    let now = now.map_or(Money::ZERO, |cell| cell.assigned);
                    let Some(step) = after.assignment(one.category, one.month, now + by) else {
                        continue;
                    };
                    step
                }
                other => other,
            };
            if !self.known.fits(&step) || after.replay(std::slice::from_ref(&step)).is_err() {
                return Err(
                    Problem::new(Code::NeedsChoice, "Later changes depend on this one.")
                        .next("Undo those first."),
                );
            }
            patch.push(step);
        }
        let month = self.today.month();
        let effect = kanz_ops::effect(&self.budget, &after, month, Vec::new());
        let mut result = WriteResult {
            did: format!("{}: {}", if undo { "Undone" } else { "Redone" }, one.did),
            leaves: effect.leaves(),
            effect,
            undo: None,
            change: None,
            version: self.budget.version,
            dry_run: true,
            record: None,
            patch: Some(patch.clone()),
        };
        if dry {
            return Ok(result);
        }
        self.budget = after;
        self.done[at].applied = !undo;
        self.done[at].version = self.budget.version + 1;
        let kind = if undo { Kind::Undo } else { Kind::Redo };
        self.publish(id, kind, result.did.clone(), patch);
        result.dry_run = false;
        result.change = Some(id);
        result.version = self.budget.version;
        result.undo = Some(NextStep {
            operation: if undo { "redo" } else { "undo" },
            change: id,
        });
        Ok(result)
    }

    fn publish(&mut self, change: Id, kind: Kind, did: String, patch: Vec<Change>) {
        self.budget.version += 1;
        self.known.learn(&patch);
        let made = patch
            .iter()
            .filter(|one| !matches!(one, Change::Assignment(_) | Change::Note(_)));
        let highest = made.map(Change::id).max().unwrap_or(0);
        self.next_id = self.next_id.max(highest + 1);
        self.published.push(Published {
            version: self.budget.version,
            change,
            kind,
            did,
            patch,
            undo: self.undo(),
            redo: self.redo(),
        });
    }
}
