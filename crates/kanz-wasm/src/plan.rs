//! A write worked out on the budget in memory, the way the server does it.

use std::collections::BTreeMap;

use kanz_core::{Budget, Change, Date, Entity, Id};
use kanz_ops::writes::fits;
use kanz_ops::{Context, Effect, Plan, Problem, effect};
use serde::Serialize;
use serde_json::Value;

use crate::Call;
use crate::at_hand::AtHand;

/// What a write answers with: the same as the server's.
#[derive(Clone, Debug, Serialize)]
pub struct WriteResult {
    pub did: String,
    pub leaves: Option<String>,
    pub effect: Effect,
    pub undo: Option<NextStep>,
    pub change: Option<Id>,
    pub version: u64,
    pub dry_run: bool,
    pub record: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<Vec<Change>>,
}

/// The operation that takes a change back, or puts it back.
#[derive(Clone, Debug, Serialize)]
pub struct NextStep {
    pub operation: &'static str,
    pub change: Id,
}

pub struct Planned {
    pub changes: Vec<Change>,
    pub result: WriteResult,
    /// The budget with the changes in it.
    pub budget: Budget,
}

pub enum No {
    /// It takes a transaction that is not at hand, or the change log.
    NotAtHand,
    Problem(Problem),
}

impl From<Problem> for No {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

pub fn plan(
    call: Call,
    budget: &Budget,
    ledger: &AtHand<'_>,
    today: Date,
    next_id: Id,
) -> Result<Planned, No> {
    let write = kanz_ops::write(&call.name).ok_or(No::NotAtHand)?;
    let context = Context {
        budget,
        ledger,
        today,
        // The page says no day: this one is the server's too.
        made_before: false,
        next_id,
    };
    let planned = (write.plan)(call.input, &context).map(|planned| planned.plan);
    if ledger.missed() {
        return Err(No::NotAtHand);
    }
    let mut plan = planned?;
    plan.changes.retain(|change| !change.changes_nothing());
    if plan.changes.is_empty() {
        return Err(Problem::nothing_to_do("Nothing changes.").into());
    }
    if next_id < 0 {
        number_by_kind(&mut plan, next_id).map_err(|_| No::NotAtHand)?;
    }
    let mut after = budget.clone();
    // What does not fit is for the server to explain.
    after.apply(&plan.changes).map_err(|_| No::NotAtHand)?;
    fits(budget, &after, &plan.changes)?;
    let effect = effect(budget, &after, plan.month, plan.notes);
    Ok(Planned {
        changes: plan.changes,
        budget: after,
        result: WriteResult {
            did: plan.did,
            leaves: effect.leaves(),
            effect,
            undo: None,
            change: None,
            version: budget.version,
            dry_run: true,
            record: plan.record,
            patch: None,
        },
    })
}

/// The records that take a number of their own.
pub fn made(changes: &[Change]) -> Vec<(Entity, Id)> {
    let own = |change: &Change| match change {
        Change::Account(delta) => delta.before.is_none(),
        Change::Group(delta) => delta.before.is_none(),
        Change::Category(delta) => delta.before.is_none(),
        Change::Transaction(delta) => delta.before.is_none(),
        _ => false,
    };
    changes
        .iter()
        .filter(|change| own(change))
        .map(|change| (change.entity(), change.id()))
        .collect()
}

/// The most new records one write has of a kind.
const OF_A_KIND: Id = 10_000;

/// Numbers the new records of each kind apart from the others. A write is planned again when
/// something else changed, and may make fewer records by then: the others keep their numbers, which a
/// form or a later write may have.
fn number_by_kind(plan: &mut Plan, first: Id) -> serde_json::Result<()> {
    let mut counts = BTreeMap::new();
    let mut names = BTreeMap::new();
    for (entity, id) in made(&plan.changes) {
        let kind = Entity::ALL.iter().position(|one| *one == entity);
        let kind = Id::try_from(kind.unwrap_or_default()).unwrap_or_default();
        let count = counts.entry(kind).or_insert(0);
        names.insert(id, first + kind * OF_A_KIND + *count);
        *count += 1;
    }
    if names.is_empty() {
        return Ok(());
    }
    let mut changes = serde_json::to_value(&plan.changes)?;
    rename(&mut changes, &names);
    plan.changes = serde_json::from_value(changes)?;
    plan.record = plan.record.map(|id| *names.get(&id).unwrap_or(&id));
    Ok(())
}

/// No amount is as far below zero as these numbers, so each is a record wherever it stands.
fn rename(value: &mut Value, names: &BTreeMap<Id, Id>) {
    match value {
        Value::Number(number) => {
            if let Some(name) = number.as_i64().and_then(|id| names.get(&id)) {
                *value = (*name).into();
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|one| rename(one, names)),
        Value::Object(fields) => fields.values_mut().for_each(|one| rename(one, names)),
        _ => {}
    }
}
