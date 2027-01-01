//! Taking a change back, and putting it back.
//!
//! Undo is per field: it gives back what the change replaced, and leaves what later changes did to
//! other fields of the same record. Amounts assigned go back by their difference, so an assignment
//! made since stays. When a later change replaced the same field, or uses what this one made, the
//! caller chooses: undo those too, add a balancing change, or keep it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kanz_core::{
    Assignment, Budget, Change, Counts, Date, Delta, Entity, Id, Line, Loan, Money, Record,
    Transaction, TransactionKind, Transfer, Unfit,
};
use rusqlite::Connection;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::log::{self, Act, ApplicationKind};
use crate::numbers::Kept;
use crate::together::Together;
use crate::{
    Applied, ChangeHead, NeededBy, Pending, Result, Store, StoreError, records, write_all,
};

/// How to undo a change that later ones depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// This change alone; refused when others depend on it.
    Alone,
    /// The ones that depend on it too.
    WithLater,
    /// Leave it and what came after, and add transactions that take back the money it moved. The
    /// date is the day they are given.
    Balance(Date),
}

/// Why a record cannot go back.
enum Conflict {
    /// A later change replaced what this one did.
    Replaced,
    Fault(StoreError),
}

impl<E: Into<StoreError>> From<E> for Conflict {
    fn from(error: E) -> Self {
        Self::Fault(error.into())
    }
}

/// What an undo or a redo would do.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub budget: Budget,
    /// The changes it takes back or puts back, in order. The one that was named is the last.
    pub heads: Vec<ChangeHead>,
    pub changes: Vec<Change>,
    /// How many versions it takes: one for each change that it takes back or puts back, and for each
    /// balance that it lifts.
    pub versions: u64,
}

type Records = Vec<(Entity, Id)>;

/// Why a whole change cannot be taken back or put back.
struct Blocked {
    /// The records that stand in the way.
    records: Records,
    /// They do so with the money that they leave in an account, and not by being there or not.
    by_money: bool,
}

/// How a change stands at a version.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    Applied,
    /// Undone with a balancing change, at this version: what it did to its records is still there, and its
    /// money went back in transactions that were made then.
    Balanced(u64),
    /// Undone, or not made yet.
    Undone,
}

/// The budget and the transactions as they will be, while several changes are taken back in one go.
struct Working<'a> {
    store: &'a Store,
    budget: Budget,
    transactions: Pending,
    /// For a redo: whether a field that has its old value again is in the way. An undo asks the log, with
    /// [`Store::is_stood_on`].
    changed_back_blocks: bool,
}

/// What is taken back so far, of a change and those that depend on it.
struct Taken<'a> {
    working: Working<'a>,
    /// The change that was named, which goes last.
    named: Id,
    /// Every change that was looked at: each goes once.
    seen: BTreeSet<Id>,
    steps: Vec<Step>,
    /// The change that could not go, when it may in another order.
    stuck: Option<Id>,
    /// How many changes may go.
    most: usize,
}

impl Taken<'_> {
    /// Those of these records that the steps so far changed.
    fn brought_back(&self, records: &[(Entity, Id)]) -> Records {
        let changes = self.steps.iter().flat_map(|step| &step.changes);
        let changed: BTreeSet<_> = changes.map(|one| (one.entity(), one.id())).collect();
        let records = records.iter().copied();
        records.filter(|one| changed.contains(one)).collect()
    }
}

/// What one change needs to be undone or redone.
struct Step {
    change: Id,
    kind: ApplicationKind,
    changes: Vec<Change>,
}

fn fields<T: Serialize>(record: &T) -> Result<Map<String, Value>> {
    match serde_json::to_value(record)? {
        Value::Object(fields) => Ok(fields),
        other => Err(StoreError::Unreadable(other.to_string())),
    }
}

/// The fields of its record that a change replaced, or nothing when it made the record or took it away: then
/// it is all of them.
fn replaced(change: &Change) -> Result<Option<BTreeSet<String>>> {
    let change = fields(change)?;
    let side = |side: &str| change.get(side).and_then(Value::as_object);
    let (Some(before), Some(after)) = (side("before"), side("after")) else {
        return Ok(None);
    };
    let names = before.keys().chain(after.keys());
    let replaced = names.filter(|name| before.get(*name) != after.get(*name));
    Ok(Some(replaced.cloned().collect()))
}

/// The change that brings a record back from `delta.after` to `delta.before`, given how it is now.
/// A field that has its old value again is left, or with `changed_back_blocks` is in the way.
///
/// It only compares what is there. A record that looks as the change left it can have later changes on it
/// that cancel each other out, and [`Store::is_stood_on`] finds those.
fn back<T: Record + Serialize + DeserializeOwned>(
    delta: Delta<T>,
    now: Option<T>,
    changed_back_blocks: bool,
) -> Result<Option<Change>, Conflict> {
    if now == delta.after {
        return Ok(Some(T::change(Delta {
            before: now,
            after: delta.before,
        })));
    }
    let (Some(before), Some(after), Some(now)) = (delta.before, delta.after, now) else {
        return Err(Conflict::Replaced);
    };
    let (old, new) = (fields(&before)?, fields(&after)?);
    let mut merged = fields(&now)?;
    let mut changed = false;
    // Each once: a field that is set here would look like one that was changed back since.
    let names: BTreeSet<_> = old.keys().chain(new.keys()).collect();
    for name in names {
        let has_old = merged.get(name) == old.get(name);
        if old.get(name) == new.get(name) || (has_old && !changed_back_blocks) {
            continue;
        }
        if merged.get(name) != new.get(name) {
            return Err(Conflict::Replaced);
        }
        changed = true;
        merged.insert(name.clone(), old.get(name).cloned().unwrap_or(Value::Null));
    }
    if !changed {
        return Ok(None);
    }
    let after: T = serde_json::from_value(Value::Object(merged))?;
    Ok(Some(T::change(Delta {
        before: Some(now),
        after: Some(after),
    })))
}

impl Working<'_> {
    fn new(store: &Store) -> Working<'_> {
        Working {
            store,
            budget: Budget::clone(&store.budget),
            transactions: Pending::new(),
            changed_back_blocks: false,
        }
    }

    fn transaction(&self, id: Id) -> Result<Option<Transaction>> {
        match self.transactions.get(&id) {
            Some(transaction) => Ok(transaction.clone()),
            None => records::transaction(&self.store.connection, id),
        }
    }

    fn apply(&mut self, changes: &[Change]) -> Result<(), kanz_core::Broken> {
        for change in changes {
            if let Change::Transaction(delta) = change {
                self.transactions.insert(change.id(), delta.after.clone());
            }
        }
        // Not proved row by row: one side of a transfer does not add up until the other follows.
        // The whole step is, when it is written.
        self.budget.replay(changes).map(|_| ())
    }

    /// What takes one row of a change back, as things are now.
    fn back_one(&self, row: Change) -> Result<Option<Change>, Conflict> {
        let id = row.id();
        let budget = &self.budget;
        let blocks = self.changed_back_blocks;
        match row {
            Change::Settings(delta) => back(delta, budget.settings().cloned(), blocks),
            Change::Account(delta) => back(delta, budget.account(id).cloned(), blocks),
            Change::Group(delta) => back(delta, budget.group(id).cloned(), blocks),
            Change::Category(delta) => back(delta, budget.category(id).cloned(), blocks),
            Change::Loan(delta) => back(delta, budget.loan(id).cloned(), blocks),
            Change::Target(delta) => back(delta, budget.target(id).cloned(), blocks),
            Change::Note(delta) => {
                let month = delta
                    .after
                    .as_ref()
                    .or(delta.before.as_ref())
                    .map(|note| note.month);
                back(
                    delta,
                    month.and_then(|month| budget.note(month)).cloned(),
                    blocks,
                )
            }
            Change::Assignment(delta) => {
                let Some(one) = delta.after.as_ref().or(delta.before.as_ref()) else {
                    return Ok(None);
                };
                if budget.category(one.category).is_none() {
                    return Err(Conflict::Replaced);
                }
                let amount = |side: &Option<Assignment>| {
                    side.as_ref()
                        .map_or(Money::ZERO, |assignment| assignment.amount)
                };
                let now = budget
                    .kept(one.category, one.month)
                    .map_or(Money::ZERO, |c| c.assigned);
                let goal = now - (amount(&delta.after) - amount(&delta.before));
                Ok(budget.assignment(one.category, one.month, goal))
            }
            Change::Transaction(delta) => {
                let now = self.transaction(id)?;
                back(delta, now, blocks)
            }
        }
    }

    /// What takes a whole change back, or the rows that stand in the way: then nothing is. A row that
    /// `is_stood_on` is in the way, however its record looks.
    fn back_all(
        &mut self,
        rows: Vec<Change>,
        is_stood_on: impl Fn(&Change) -> Result<bool>,
    ) -> Result<Result<Vec<Change>, Blocked>> {
        let before = (self.budget.clone(), self.transactions.clone());
        let mut changes = Vec::new();
        let mut blocked = Vec::new();
        let mut by_money = false;
        for row in rows.into_iter().rev() {
            let key = (row.entity(), row.id());
            let back = match is_stood_on(&row)? {
                true => Err(Conflict::Replaced),
                false => self.back_one(row.clone()),
            };
            match back {
                Ok(None) => {}
                Err(Conflict::Fault(error)) => return Err(error),
                Err(Conflict::Replaced) => {
                    blocked.push(key);
                    blocked.extend(self.missing(&row));
                }
                Ok(Some(change)) if blocked.is_empty() => {
                    match self.apply(std::slice::from_ref(&change)) {
                        Ok(()) => changes.push(change),
                        Err(_) => {
                            blocked.push(key);
                            blocked.extend(self.users(key.0, key.1)?);
                            blocked.extend(self.missing(&row));
                        }
                    }
                }
                // Something is in the way already: only look for what else is.
                Ok(Some(_)) => {}
            }
        }
        if blocked.is_empty()
            && let Some((account, unfit)) = self.budget.unfit(&before.0, &changes)
        {
            // Closed since, or the money that is too much came or went since.
            let was_closed = before.0.account(account).is_some_and(|one| one.closed);
            by_money = unfit != Unfit::Closed || !was_closed;
            blocked = if !by_money {
                vec![(Entity::Account, account)]
            } else {
                // One that was moved to another account since is no longer in it.
                self.naming(
                    Entity::Account,
                    account,
                    "SELECT DISTINCT record_id FROM application_rows
                     WHERE entity = 'transaction'
                     AND ?1 IN (json_extract(before, '$.account'), json_extract(after, '$.account'))",
                )?
            };
        }
        if blocked.is_empty() {
            return Ok(Ok(changes));
        }
        (self.budget, self.transactions) = before;
        Ok(Err(Blocked {
            records: blocked,
            by_money,
        }))
    }

    /// The transactions that name a record: those of a query on the file, and those that were
    /// brought back to it and are not in the file yet.
    fn naming(&self, entity: Entity, id: Id, query: &str) -> Result<Records> {
        let mut statement = self.store.connection.prepare_cached(query)?;
        let mut ids: Vec<Id> = statement
            .query_map([id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let brought_back = self.transactions.values().flatten();
        ids.extend(
            brought_back
                .filter(|one| names(one).contains(&(entity, id)))
                .map(|one| one.id),
        );
        Ok(ids
            .into_iter()
            .map(|one| (Entity::Transaction, one))
            .collect())
    }

    /// The records a row names that are not there any more, so that it cannot come back.
    fn missing(&self, row: &Change) -> Records {
        let budget = &self.budget;
        let mut named = match row {
            Change::Category(delta) => sides(delta).map(|one| (Entity::Group, one.group)).collect(),
            Change::Loan(delta) => sides(delta)
                .filter_map(|one| Some((Entity::Category, one.category?)))
                .collect(),
            Change::Target(delta) => sides(delta)
                .flat_map(|one| {
                    let loan = one.loan.map(|loan| (Entity::Loan, loan));
                    [Some((Entity::Category, one.category)), loan]
                })
                .flatten()
                .collect(),
            Change::Assignment(delta) => sides(delta)
                .map(|one| (Entity::Category, one.category))
                .collect(),
            Change::Transaction(delta) => sides(delta).flat_map(names).collect(),
            _ => Vec::new(),
        };
        named.retain(|&(entity, id)| match entity {
            Entity::Account => budget.account(id).is_none(),
            Entity::Group => budget.group(id).is_none(),
            Entity::Category => budget.category(id).is_none(),
            Entity::Loan => budget.loan(id).is_none(),
            _ => false,
        });
        named
    }

    /// The records that name this one, so that it cannot go.
    fn users(&self, entity: Entity, id: Id) -> Result<Records> {
        let mut users = Vec::new();
        match entity {
            Entity::Account => {
                users.extend(self.naming(
                    entity,
                    id,
                    "SELECT id FROM transactions WHERE account_id = ?1",
                )?);
                users.extend(self.budget.loan(id).map(|_| (Entity::Loan, id)));
            }
            Entity::Group => users.extend(
                self.budget
                    .categories()
                    .iter()
                    .filter(|category| category.group == id)
                    .map(|category| (Entity::Category, category.id)),
            ),
            Entity::Category => {
                users.extend(self.naming(
                    entity,
                    id,
                    "SELECT transaction_id FROM transaction_lines WHERE category_id = ?1",
                )?);
                users.extend(
                    self.budget
                        .category_months(id)
                        .filter(|(_, cell)| !cell.assigned.is_zero())
                        .map(|(month, _)| (Entity::Assignment, Assignment::id(id, month))),
                );
                users.extend(self.budget.target(id).map(|_| (Entity::Target, id)));
                let pays = |loan: &&Loan| loan.category == Some(id);
                users.extend(
                    self.budget
                        .loans()
                        .filter(pays)
                        .map(|loan| (Entity::Loan, loan.account)),
                );
            }
            Entity::Loan => users.extend(
                self.budget
                    .targets()
                    .filter(|target| target.loan == Some(id))
                    .map(|target| (Entity::Target, target.category)),
            ),
            _ => {}
        }
        Ok(users)
    }
}

impl Store {
    /// Undoes a change. With [`How::WithLater`], the ones that depend on it go first, and each is
    /// an application of its own.
    pub fn undo(&mut self, change: Id, how: How, act: &Act) -> Result<Vec<Applied>> {
        let steps = self.plan_undo(change, how, usize::MAX)?;
        self.run(steps, act)
    }

    /// What an undo would leave, and the changes it would take back. Nothing is written.
    pub fn preview_undo(&self, change: Id, how: How) -> Result<Outcome> {
        self.outcome(self.plan_undo(change, how, usize::MAX)?)
    }

    /// The same, unless it would take back more than `most` changes: some take thousands with them.
    pub fn preview_undo_of(&self, change: Id, how: How, most: usize) -> Result<Outcome> {
        self.outcome(self.plan_undo(change, how, most)?)
    }

    /// Puts back a change that was undone.
    pub fn redo(&mut self, change: Id, act: &Act) -> Result<Vec<Applied>> {
        let steps = self.plan_redo(change)?;
        self.run(steps, act)
    }

    /// What a redo would leave. Nothing is written.
    pub fn preview_redo(&self, change: Id) -> Result<Outcome> {
        self.outcome(self.plan_redo(change)?)
    }

    /// What a change did to each record, the last time it did or undid it: what is taken back when it
    /// is undone, and put back when it is redone.
    pub fn did(&self, change: Id) -> Result<Vec<Change>> {
        let head = log::head(&self.connection, change)?;
        let version = if head.applied {
            self.did_at(&head)?
        } else {
            head.version
        };
        log::rows(&self.connection, version)
    }

    /// The changes made since that stand in the way of undoing this one, newest first.
    pub fn dependents(&self, change: Id) -> Result<Vec<ChangeHead>> {
        match self.plan_undo(change, How::Alone, usize::MAX) {
            Ok(_)
            | Err(
                StoreError::AlreadyUndone(_)
                | StoreError::InTheWay { .. }
                | StoreError::LostBalance { .. },
            ) => Ok(Vec::new()),
            Err(StoreError::Depends(later)) => Ok(later),
            Err(error) => Err(error),
        }
    }

    fn outcome(&self, steps: Vec<Step>) -> Result<Outcome> {
        let mut budget = Budget::clone(&self.budget);
        let mut heads = Vec::new();
        let mut changes = Vec::new();
        let mut versions = 0;
        let kind = steps.last().map(|step| step.kind);
        for step in steps {
            versions += 1;
            budget.apply(&step.changes)?;
            // Lifting a balance is a part of undoing its change, which is told once.
            if Some(step.kind) == kind {
                heads.push(log::head(&self.connection, step.change)?);
            }
            changes.extend(step.changes);
        }
        Ok(Outcome {
            budget,
            heads,
            changes,
            versions,
        })
    }

    fn plan_undo(&self, change: Id, how: How, most: usize) -> Result<Vec<Step>> {
        let head = log::head(&self.connection, change)?;
        if !head.applied {
            return Err(StoreError::AlreadyUndone(Box::new(head)));
        }
        if let How::Balance(date) = how {
            let did = log::rows(&self.connection, self.did_at(&head)?)?;
            self.needs_no_lost(&did, || NeededBy::Undo)?;
            let changes = self.balance(&mut Working::new(self), &head, date)?;
            return Ok(vec![Step {
                change,
                kind: ApplicationKind::Undo,
                changes,
            }]);
        }
        let mut first: Vec<Id> = Vec::new();
        loop {
            let mut taken = Taken {
                working: Working::new(self),
                named: change,
                seen: BTreeSet::from([change]),
                steps: Vec::new(),
                stuck: None,
                most,
            };
            let mut taking = || {
                for &one in &first {
                    if !taken.seen.contains(&one) {
                        self.take_back(&mut taken, &log::head(&self.connection, one)?, how)?;
                    }
                }
                self.take_back(&mut taken, &head, how)
            };
            match (taking(), taken.stuck) {
                (Ok(()), _) => return Ok(taken.steps),
                // It gives back what names a record that went before it: a loan that was paid from
                // another category for a while, and both go. So it goes before.
                (Err(StoreError::InTheWay { .. }), Some(stuck))
                    if stuck != change && !first.contains(&stuck) =>
                {
                    first.insert(0, stuck);
                }
                (Err(error), _) => return Err(error),
            }
        }
    }

    /// Adds the steps that undo a change, the ones that depend on it first.
    fn take_back(&self, taken: &mut Taken<'_>, head: &ChangeHead, how: How) -> Result<()> {
        taken.seen.insert(head.id);
        if taken.seen.len() > taken.most {
            return Err(StoreError::TooMany);
        }
        let undo = (ApplicationKind::Undo, self.did_at(head)?);
        let did = log::rows(&self.connection, undo.1)?;
        // Before anything is asked: no choice helps.
        self.needs_no_lost(&did, || match head.id == taken.named {
            true => NeededBy::Undo,
            false => NeededBy::UndoOfLater(Box::new(head.clone())),
        })?;
        // One that was balanced left its records: the balance is lifted, then they go.
        let lift = (!head.applied).then_some((ApplicationKind::Redo, head.version));
        for (kind, version) in lift.into_iter().chain([undo]) {
            let rows = match kind {
                ApplicationKind::Undo => did.clone(),
                _ => log::rows(&self.connection, version)?,
            };
            loop {
                let seen = &taken.seen;
                let stands = |one: &ChangeHead| {
                    Ok(!seen.contains(&one.id) && (one.applied || self.is_balanced(one)?))
                };
                let is_stood_on = |row: &Change| self.is_stood_on(row, head.id, version, stands);
                let blocked = match taken.working.back_all(rows.clone(), is_stood_on)? {
                    Ok(changes) => {
                        taken.steps.push(Step {
                            change: head.id,
                            kind,
                            changes,
                        });
                        break;
                    }
                    Err(blocked) => blocked,
                };
                let mut later = self.later(&blocked.records, head.id, version, stands)?;
                // Nothing but a redo brings back what an undo took away, whatever goes before.
                let lacks = later.is_empty() && self.lacks(&blocked)?;
                if later.is_empty() && !lacks {
                    // What went already may have brought back an older record that leans on it: a
                    // transaction that was in another category while this one was put back.
                    let brought_back = taken.brought_back(&blocked.records);
                    later = self.later(&brought_back, head.id, 0, stands)?;
                }
                let Some(next) = self.done_last(&later)? else {
                    // Nothing leans on it: what it needs was undone since.
                    let mut undone = self.in_the_way(&blocked, head.id, version)?;
                    undone.retain(|one| !seen.contains(&one.id));
                    taken.stuck = (!lacks).then_some(head.id);
                    return Err(self.refusal(undone, version)?);
                };
                if how != How::WithLater {
                    return Err(StoreError::Depends(later));
                }
                self.take_back(taken, next, how)?;
            }
        }
        Ok(())
    }

    /// The one of these changes, newest first, that did what it does last. A balancing change, and taking it
    /// out again, give a change a higher version and do not do it again.
    fn done_last<'a>(&self, changes: &'a [ChangeHead]) -> Result<Option<&'a ChangeHead>> {
        let mut last: Option<(u64, &ChangeHead)> = None;
        for one in changes {
            // None was done after its own version, so the ones that follow were done before this.
            if last.is_some_and(|(version, _)| version >= one.version) {
                break;
            }
            let version = self.did_at(one)?;
            if last.is_none_or(|(other, _)| version > other) {
                last = Some((version, one));
            }
        }
        Ok(last.map(|(_, one)| one))
    }

    /// Whether a later change that stands replaced a field that this row of a change replaced too. The record
    /// does not say: another change may have given the field back since, and both still stand. Amounts assigned
    /// go back by their difference, so nothing stands on them. What made the record does not stand on what was
    /// done to it, also when it was put back after that.
    fn is_stood_on(
        &self,
        row: &Change,
        change: Id,
        version: u64,
        stands: impl Fn(&ChangeHead) -> Result<bool>,
    ) -> Result<bool> {
        let (entity, id) = (row.entity(), row.id());
        if entity == Entity::Assignment {
            return Ok(false);
        }
        let later = self.later(&[(entity, id)], change, version, stands)?;
        if later.is_empty() {
            return Ok(false);
        }
        let own = replaced(row)?;
        let made = self.made(entity, id)?;
        for one in later {
            if made == Some(one.id) {
                continue;
            }
            let Some(did) = log::row(&self.connection, self.did_at(&one)?, entity, id)? else {
                continue;
            };
            let shares = match (&own, replaced(&did)?) {
                (Some(own), Some(other)) => !own.is_disjoint(&other),
                _ => true,
            };
            if shares {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn did_at(&self, head: &ChangeHead) -> Result<u64> {
        let versions = log::versions(&self.connection, head.id)?;
        Ok(did_at(&self.connection, versions, head.applied)?.unwrap_or(head.version))
    }

    /// Whether a record that is in the way is not in the budget, before anything is taken back, and only a redo
    /// brings it back.
    fn lacks(&self, blocked: &Blocked) -> Result<bool> {
        if blocked.by_money {
            return Ok(false);
        }
        for &(entity, id) in &blocked.records {
            let is_there = match entity {
                Entity::Account => self.budget.account(id).is_some(),
                Entity::Group => self.budget.group(id).is_some(),
                Entity::Category => self.budget.category(id).is_some(),
                Entity::Loan => self.budget.loan(id).is_some(),
                Entity::Transaction => records::transaction(&self.connection, id)?.is_some(),
                _ => true,
            };
            if !is_there && !self.comes_back(entity, id)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether a record that is not in the budget comes back with an undo: a change that stands took it away. The
    /// same undo may have brought it back already, be about to, or have taken it away again, and then another
    /// order can help.
    fn comes_back(&self, entity: Entity, id: Id) -> Result<bool> {
        let Some((change, version, _)) = log::last_touch(&self.connection, entity, id)? else {
            return Ok(false);
        };
        let head = log::head(&self.connection, change)?;
        // A redo that took a balance out again does not count: an undo does not bring that one back.
        Ok(head.applied && self.did_at(&head)? == version)
    }

    /// Whether a change that is undone was undone by a balancing change.
    fn is_balanced(&self, head: &ChangeHead) -> Result<bool> {
        let stands = self.stands(head.id, u64::MAX)?;
        Ok(matches!(stands, Stands::Balanced(_)))
    }

    /// How a change stood at a version.
    fn stands(&self, change: Id, version: u64) -> Result<Stands> {
        if log::stood_at(&self.connection, change, version)? {
            return Ok(Stands::Applied);
        }
        let mut versions = log::versions(&self.connection, change)?;
        versions.retain(|one| *one <= version);
        match versions.as_slice() {
            &[.., done, undone] if balances(&self.connection, undone, done)? => {
                Ok(Stands::Balanced(undone))
            }
            _ => Ok(Stands::Undone),
        }
    }

    /// The changes other than `change` that left these records another way than they were at a version, newest
    /// first. One that was made and undone since is not in the way of anything.
    fn in_the_way(&self, blocked: &Blocked, change: Id, version: u64) -> Result<Vec<ChangeHead>> {
        let mut touched: BTreeMap<Id, Records> = BTreeMap::new();
        for &(entity, id) in &blocked.records {
            for one in self.touching(entity, id, version)? {
                touched.entry(one).or_default().push((entity, id));
            }
        }
        touched.remove(&change);
        let mut in_the_way = Vec::new();
        for (one, records) in touched {
            if self.differs_since(one, &records, blocked.by_money, version)? {
                in_the_way.push(one);
            }
        }
        log::newest_first(&self.connection, in_the_way)
    }

    /// Whether what a change did to any of these records is there now and was not at a version, or the other
    /// way round. A balancing change leaves the records and takes the money back, so it depends on which of the
    /// two is in the way.
    fn differs_since(
        &self,
        change: Id,
        records: &[(Entity, Id)],
        by_money: bool,
        version: u64,
    ) -> Result<bool> {
        let then = self.stands(change, version)?;
        let now = self.stands(change, u64::MAX)?;
        let money_moved = (then == Stands::Applied) != (now == Stands::Applied);
        if by_money {
            return Ok(money_moved);
        }
        for &(entity, id) in records {
            let differs = match (entity, self.balance_with(entity, id)?) {
                (_, Some((of, made))) if of == change => {
                    (then == Stands::Balanced(made)) != (now == Stands::Balanced(made))
                }
                // Its amount goes back with a balancing change too.
                (Entity::Assignment, _) => money_moved,
                _ => (then == Stands::Undone) != (now == Stands::Undone),
            };
            if differs {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The change that a transaction took the money back of, and the version that it was made at, when it came
    /// with a balancing change.
    fn balance_with(&self, entity: Entity, id: Id) -> Result<Option<(Id, u64)>> {
        if entity != Entity::Transaction {
            return Ok(None);
        }
        let first = log::first_touch(&self.connection, entity, id)?;
        // Nothing else that an undo brings back is new.
        Ok(first.and_then(|(change, version, kind)| {
            (kind == ApplicationKind::Undo).then_some((change, version))
        }))
    }

    /// The change whose balancing change went for good, when this transaction came with it and is not in the
    /// budget. Another balancing change of the same change has other transactions, so nothing brings it back.
    fn lost_with(&self, transaction: Id) -> Result<Option<Id>> {
        let Some((of, made)) = self.balance_with(Entity::Transaction, transaction)? else {
            return Ok(None);
        };
        // It can also be away with its account, and that can be undone.
        Ok((self.stands(of, u64::MAX)? != Stands::Balanced(made)).then_some(of))
    }

    /// Refuses when what takes these rows back needs a balancing transaction that is gone.
    fn needs_no_lost(&self, rows: &[Change], needed_by: impl FnOnce() -> NeededBy) -> Result<()> {
        for row in rows {
            let Change::Transaction(Delta { after: Some(_), .. }) = row else {
                continue;
            };
            if records::transaction(&self.connection, row.id())?.is_some() {
                continue;
            }
            if let Some(of) = self.lost_with(row.id())? {
                return Err(StoreError::LostBalance {
                    of: Box::new(log::head(&self.connection, of)?),
                    needed_by: needed_by(),
                });
            }
        }
        Ok(())
    }

    /// Refuses for what was done since a version.
    fn refusal(&self, since: Vec<ChangeHead>, version: u64) -> Result<StoreError> {
        let was_balanced = match since.first() {
            Some(first) if first.applied => {
                matches!(self.stands(first.id, version)?, Stands::Balanced(_))
            }
            _ => false,
        };
        Ok(StoreError::InTheWay {
            since,
            was_balanced,
        })
    }

    /// The changes that touched a record after a version. Of a balancing transaction that is gone, only the change
    /// that it was for: what others did to it is gone too, and holds nothing.
    fn touching(&self, entity: Entity, id: Id, version: u64) -> Result<Vec<Id>> {
        let mut changes = log::touching(&self.connection, entity, id, version)?;
        if entity == Entity::Transaction
            && !changes.is_empty()
            && records::transaction(&self.connection, id)?.is_none()
            && let Some(of) = self.lost_with(id)?
        {
            changes.retain(|one| *one == of);
        }
        Ok(changes)
    }

    /// The change that touched a record first, which made it.
    fn made(&self, entity: Entity, id: Id) -> Result<Option<Id>> {
        let first = log::first_touch(&self.connection, entity, id)?;
        Ok(first.map(|(change, ..)| change))
    }

    /// The changes other than `change` that touched these records after a version, newest first. Every other
    /// one is later than the change that made a record. Up to 0.4.2 an undo of that one left the others, and
    /// after its redo their versions are lower.
    fn later(
        &self,
        records: &[(Entity, Id)],
        change: Id,
        version: u64,
        keep: impl Fn(&ChangeHead) -> Result<bool>,
    ) -> Result<Vec<ChangeHead>> {
        let mut touching = Vec::new();
        for &(entity, id) in records {
            let made_it = self.made(entity, id)? == Some(change);
            let version = if made_it { 0 } else { version };
            touching.extend(self.touching(entity, id, version)?);
        }
        let mut later = Vec::new();
        for one in log::newest_first(&self.connection, touching)? {
            if one.id != change && keep(&one)? {
                later.push(one);
            }
        }
        Ok(later)
    }

    fn plan_redo(&self, change: Id) -> Result<Vec<Step>> {
        let head = log::head(&self.connection, change)?;
        if head.applied {
            return Err(StoreError::NotUndone(Box::new(head)));
        }
        let rows = log::rows(&self.connection, head.version)?;
        self.needs_no_lost(&rows, || NeededBy::Redo)?;
        if self.is_balanced(&head)? {
            // This redo only takes the balance out. Then an undo takes back what the change did, and a write that
            // cannot be undone is not made.
            self.needs_no_lost(&log::rows(&self.connection, self.did_at(&head)?)?, || {
                NeededBy::RedoOfBalanced
            })?;
        }
        let mut changed_back_blocks = true;
        loop {
            let mut working = Working::new(self);
            working.changed_back_blocks = changed_back_blocks;
            let blocked = match working.back_all(rows.clone(), |_| Ok(false))? {
                Ok(changes) => {
                    return Ok(vec![Step {
                        change,
                        kind: ApplicationKind::Redo,
                        changes,
                    }]);
                }
                Err(blocked) => blocked,
            };
            let in_the_way = self.in_the_way(&blocked, change, head.version)?;
            if in_the_way.is_empty() && changed_back_blocks {
                changed_back_blocks = false;
                continue;
            }
            return Err(self.refusal(in_the_way, head.version)?);
        }
    }

    /// The transactions that take back the money a change moved, while the records it made stay.
    /// What it assigned goes back as usual.
    fn balance(
        &self,
        working: &mut Working<'_>,
        head: &ChangeHead,
        date: Date,
    ) -> Result<Vec<Change>> {
        let mut changes = Vec::new();
        // The new transaction for each old one, to link the two sides of a transfer.
        let mut made: BTreeMap<Id, Transaction> = BTreeMap::new();
        for row in log::rows(&self.connection, self.did_at(head)?)? {
            match row {
                Change::Transaction(Delta { before, after }) => {
                    let Some(model) = after.clone().or_else(|| before.clone()) else {
                        continue;
                    };
                    let sides = (before.as_ref(), after.as_ref());
                    if let (Some(before), Some(after)) = sides
                        && (before.account, before.transfer) != (after.account, after.transfer)
                    {
                        return Err(StoreError::NoBalance);
                    }
                    let lines = opposite(before.as_ref(), after.as_ref());
                    let amount = live(before.as_ref()) - live(after.as_ref());
                    if amount.is_zero() && lines.is_empty() {
                        continue;
                    }
                    let one = Transaction {
                        // It gets one of its own below.
                        id: 0,
                        date,
                        amount,
                        title: "Balancing change".to_owned(),
                        kind: TransactionKind::Adjustment,
                        deleted: None,
                        lines,
                        ..model
                    };
                    // Its account or a category may be gone since.
                    if !working.missing(&Change::new(one.clone())).is_empty() {
                        return Err(StoreError::NoBalance);
                    }
                    made.insert(model.id, one);
                }
                Change::Assignment(_) => {
                    if let Ok(Some(change)) = working.back_one(row) {
                        changes.push(change);
                    }
                }
                _ => return Err(StoreError::NoBalance),
            }
        }
        if made.is_empty() {
            return Err(StoreError::NoBalance);
        }
        // In the order they are written, which is the one they are found in again (R21). Those that they
        // had when this was made before come first (R20).
        let kept = self.kept.transactions.iter().copied();
        for (transaction, number) in made.values_mut().zip(kept.chain(self.next_id..)) {
            transaction.id = number;
        }
        for transaction in made.values() {
            let mut transaction = transaction.clone();
            if let Some(Transfer {
                transaction: old,
                account,
            }) = transaction.transfer
            {
                let other = made.get(&old).ok_or(StoreError::NoBalance)?;
                transaction.transfer = Some(Transfer {
                    transaction: other.id,
                    account,
                });
            }
            changes.push(Change::new(transaction));
        }
        working.apply(&changes)?;
        if working.budget.unfit(&self.budget, &changes).is_some() {
            return Err(StoreError::NoBalance);
        }
        Ok(changes)
    }

    /// Writes the steps of an undo or a redo in one go.
    fn run(&mut self, steps: Vec<Step>, act: &Act) -> Result<Vec<Applied>> {
        let mut budget = Budget::clone(&self.budget);
        let mut applied = Vec::new();
        let sql = Together::begin(&self.connection)?;
        let last = steps.len().saturating_sub(1);
        // What the whole act did is told with its last step, which is the change that was named.
        let part = Act {
            at: act.at,
            connection: act.connection,
            made: act.made,
            ..Act::default()
        };
        for (at, step) in steps.into_iter().enumerate() {
            let Step {
                change,
                kind,
                changes,
            } = step;
            let act = if at == last { act } else { &part };
            let version = budget.version + 1;
            let touched = budget.apply(&changes)?;
            budget.version = version;
            log::write_application(&sql, version, change, kind, act, &changes)?;
            log::write_state(&sql, change, kind == ApplicationKind::Redo, version)?;
            write_all(&sql, &budget, &changes, &touched)?;
            let budget = Arc::new(budget.clone());
            applied.push(Applied {
                change,
                kind,
                version,
                changes,
                budget,
            });
        }
        sql.keep()?;
        for one in &applied {
            self.take(Arc::clone(&one.budget), &one.changes);
        }
        self.kept = Kept::default();
        Ok(applied)
    }
}

/// The version at which a change last did what it does, of those at which it was made, undone and redone.
/// Putting it back after a balancing change only took the balance out again.
fn did_at(sql: &Connection, mut versions: Vec<u64>, applied: bool) -> Result<Option<u64>> {
    if !applied {
        versions.pop();
    }
    while let &[.., done, undone, _] = versions.as_slice()
        && balances(sql, undone, done)?
    {
        versions.truncate(versions.len() - 2);
    }
    Ok(versions.last().copied())
}

/// Whether an undo is a balancing change: it made transactions that the change had not.
fn balances(sql: &Connection, undone: u64, done: u64) -> Result<bool> {
    let had: BTreeSet<_> = log::rows(sql, done)?
        .iter()
        .map(|row| (row.entity(), row.id()))
        .collect();
    let made = |row: &Change| {
        matches!(row, Change::Transaction(delta) if delta.before.is_none())
            && !had.contains(&(row.entity(), row.id()))
    };
    Ok(log::rows(sql, undone)?.iter().any(made))
}

/// What a change did before it was undone or redone at a version: the same as [`Store::did`] said then.
pub(crate) fn did_before(sql: &Connection, change: Id, version: u64) -> Result<Vec<Change>> {
    let mut versions = log::versions(sql, change)?;
    versions.retain(|one| *one < version);
    let Some(last) = versions.last().copied() else {
        return Ok(Vec::new());
    };
    let did = match log::stood_at(sql, change, last)? {
        true => did_at(sql, versions, true)?,
        false => Some(last),
    };
    log::rows(sql, did.unwrap_or(last))
}

fn sides<T>(delta: &Delta<T>) -> impl Iterator<Item = &T> {
    delta.before.iter().chain(&delta.after)
}

/// The records a transaction names.
fn names(transaction: &Transaction) -> Records {
    let transfer = transaction.transfer.map(|other| other.account);
    let accounts = [Some(transaction.account), transfer].into_iter().flatten();
    let categories = transaction
        .lines
        .iter()
        .filter_map(|line| match line.category {
            Counts::Category(id) => Some((Entity::Category, id)),
            _ => None,
        });
    accounts
        .map(|account| (Entity::Account, account))
        .chain(categories)
        .collect()
}

/// What a transaction moved in its account.
fn live(transaction: Option<&Transaction>) -> Money {
    transaction
        .filter(|one| one.deleted.is_none())
        .map_or(Money::ZERO, |one| one.amount)
}

/// The lines that take back what a transaction's change did in each category.
fn opposite(before: Option<&Transaction>, after: Option<&Transaction>) -> Vec<Line> {
    let mut totals: Vec<(Counts<Id>, Money)> = Vec::new();
    let mut add = |transaction: Option<&Transaction>, back: bool| {
        for line in transaction
            .filter(|one| one.deleted.is_none())
            .iter()
            .flat_map(|t| &t.lines)
        {
            let amount = if back { -line.amount } else { line.amount };
            match totals
                .iter_mut()
                .find(|(category, _)| *category == line.category)
            {
                Some((_, total)) => *total += amount,
                None => totals.push((line.category, amount)),
            }
        }
    };
    add(before, false);
    add(after, true);
    totals
        .into_iter()
        .filter(|(_, amount)| !amount.is_zero())
        .map(|(category, amount)| Line {
            category,
            amount,
            memo: String::new(),
        })
        .collect()
}
