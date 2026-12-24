//! Taking a change back, and putting it back.
//!
//! Undo is per field: it gives back what the change replaced, and leaves what later changes did to
//! other fields of the same record. Amounts assigned go back by their difference, so an assignment
//! made since stays. When a later change replaced the same field, or uses what this one made, the
//! caller chooses: undo those too, add a balancing change, or keep it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kanz_core::{
    Assignment, Budget, Change, Cleared, Counts, Date, Delta, Entity, Id, Line, Loan, Money,
    Record, Transaction, TransactionKind, Transfer, Unfit,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::log::{self, Act, ApplicationKind};
use crate::{Applied, ChangeHead, Pending, Result, Store, StoreError, records, write_all};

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
}

/// The records that stand in the way of taking a change back.
type Blocked = Vec<(Entity, Id)>;

/// The budget and the transactions as they will be, while several changes are taken back in one go.
struct Working<'a> {
    store: &'a Store,
    budget: Budget,
    transactions: Pending,
    /// Whether a field that has its old value again is in the way: a later change gave it back.
    changed_back_blocks: bool,
}

/// What is taken back so far, of a change and those that depend on it.
struct Taken<'a> {
    working: Working<'a>,
    /// Every change that was looked at: each goes once.
    seen: BTreeSet<Id>,
    steps: Vec<Step>,
    /// The change that could not go.
    stuck: Option<Id>,
    /// How many changes may go.
    most: usize,
}

impl Taken<'_> {
    /// Those of these records that the steps so far changed.
    fn brought_back(&self, records: &[(Entity, Id)]) -> Blocked {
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

/// The change that brings a record back from `delta.after` to `delta.before`, given how it is now.
/// A field that has its old value again is left, or with `changed_back_blocks` is in the way.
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
            // A payee that others were entered with since stays.
            Change::Payee(delta) if delta.before.is_none() && budget.is_used(id) => Ok(None),
            Change::Payee(delta) => back(delta, budget.payee(id).cloned(), blocks),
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
                let locked = |one: &Option<Transaction>| {
                    one.as_ref()
                        .is_some_and(|one| one.cleared == Cleared::Reconciled)
                };
                let locked = locked(&now) && !locked(&delta.after);
                let change = back(delta, now, blocks)?;
                // It was reconciled since: what the account was matched with does not change
                // under it.
                if locked && change.as_ref().is_some_and(moves) {
                    return Err(Conflict::Replaced);
                }
                Ok(change)
            }
        }
    }

    /// What takes a whole change back, or the rows that stand in the way: then nothing is.
    fn back_all(&mut self, rows: Vec<Change>) -> Result<Result<Vec<Change>, Blocked>> {
        let before = (self.budget.clone(), self.transactions.clone());
        let mut changes = Vec::new();
        let mut blocked = Vec::new();
        let mut rows: Vec<_> = rows.into_iter().rev().collect();
        // A payee that comes back goes first: transactions that come back name it. One that goes
        // is last: whether it stays depends on the transactions that go.
        rows.sort_by_key(|row| match row {
            Change::Payee(delta) if delta.after.is_none() => 0,
            Change::Payee(delta) if delta.before.is_none() => 2,
            _ => 1,
        });
        for row in rows {
            let key = (row.entity(), row.id());
            match self.back_one(row.clone()) {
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
            blocked = if unfit == Unfit::Closed && was_closed {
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
        Ok(Err(blocked))
    }

    /// The transactions that name a record: those of a query on the file, and those that were
    /// brought back to it and are not in the file yet.
    fn naming(&self, entity: Entity, id: Id, query: &str) -> Result<Blocked> {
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
    fn missing(&self, row: &Change) -> Blocked {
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
            Entity::Payee => budget.payee(id).is_none(),
            Entity::Loan => budget.loan(id).is_none(),
            _ => false,
        });
        named
    }

    /// The records that name this one, so that it cannot go.
    fn users(&self, entity: Entity, id: Id) -> Result<Blocked> {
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

    /// The changes made since that stand in the way of undoing this one, newest first.
    pub fn dependents(&self, change: Id) -> Result<Vec<ChangeHead>> {
        match self.plan_undo(change, How::Alone, usize::MAX) {
            Ok(_) | Err(StoreError::AlreadyUndone(_) | StoreError::InTheWay(_)) => Ok(Vec::new()),
            Err(StoreError::Depends(later)) => Ok(later),
            Err(error) => Err(error),
        }
    }

    fn outcome(&self, steps: Vec<Step>) -> Result<Outcome> {
        let mut budget = Budget::clone(&self.budget);
        let mut heads = Vec::new();
        let mut changes = Vec::new();
        let kind = steps.last().map(|step| step.kind);
        for step in steps {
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
        })
    }

    fn plan_undo(&self, change: Id, how: How, most: usize) -> Result<Vec<Step>> {
        let head = log::head(&self.connection, change)?;
        if !head.applied {
            return Err(StoreError::AlreadyUndone(Box::new(head)));
        }
        if let How::Balance(date) = how {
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
                (Err(StoreError::InTheWay(_)), Some(stuck))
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
        // One that was balanced left its records: the balance is lifted, then they go.
        let lift = (!head.applied).then_some((ApplicationKind::Redo, head.version));
        for (kind, version) in lift.into_iter().chain([undo]) {
            let mut changed_back_blocks = kind == ApplicationKind::Undo;
            loop {
                taken.working.changed_back_blocks = changed_back_blocks;
                let rows = log::rows(&self.connection, version)?;
                let blocked = match taken.working.back_all(rows)? {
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
                let seen = &taken.seen;
                let stands = |one: &ChangeHead| {
                    Ok(!seen.contains(&one.id) && (one.applied || self.is_balanced(one)?))
                };
                let mut later = self.later(&blocked, head.id, version, stands)?;
                if later.is_empty() && changed_back_blocks {
                    // No change that stands gave the old value back, so there is nothing to ask.
                    changed_back_blocks = false;
                    continue;
                }
                if later.is_empty() {
                    // What went already may have brought back an older record that leans on it: a
                    // transaction that was in another category while this one was put back.
                    let brought_back = taken.brought_back(&blocked);
                    later = self.later(&brought_back, head.id, 0, stands)?;
                }
                let Some(next) = later.first() else {
                    // Nothing leans on it: what it needs was undone since.
                    let undone = self.later(&blocked, head.id, version, |one| {
                        Ok(!seen.contains(&one.id) && self.reversed_since(one, version)?)
                    })?;
                    taken.stuck = Some(head.id);
                    return Err(StoreError::InTheWay(undone));
                };
                if how != How::WithLater {
                    return Err(StoreError::Depends(later));
                }
                self.take_back(taken, next, how)?;
            }
        }
        Ok(())
    }

    /// The version at which a change last did what it does. Putting it back after a balancing
    /// change only took the balance out again.
    fn did_at(&self, head: &ChangeHead) -> Result<u64> {
        let mut versions = log::versions(&self.connection, head.id)?;
        if !head.applied {
            versions.pop();
        }
        while let &[.., done, undone, _] = versions.as_slice()
            && self.balances(undone, done)?
        {
            versions.truncate(versions.len() - 2);
        }
        Ok(versions.last().copied().unwrap_or(head.version))
    }

    /// Whether a change that is undone was undone by a balancing change.
    fn is_balanced(&self, head: &ChangeHead) -> Result<bool> {
        match log::versions(&self.connection, head.id)?.as_slice() {
            &[.., done, undone] if !head.applied => self.balances(undone, done),
            _ => Ok(false),
        }
    }

    /// Whether an undo is a balancing change: it made transactions that the change had not.
    fn balances(&self, undone: u64, done: u64) -> Result<bool> {
        let had: BTreeSet<_> = log::rows(&self.connection, done)?
            .iter()
            .map(|row| (row.entity(), row.id()))
            .collect();
        let made = |row: &Change| {
            matches!(row, Change::Transaction(delta) if delta.before.is_none())
                && !had.contains(&(row.entity(), row.id()))
        };
        Ok(log::rows(&self.connection, undone)?.iter().any(made))
    }

    /// Whether a change was made or undone since a version, all told: one that was made and undone
    /// since is not in the way of anything.
    fn reversed_since(&self, head: &ChangeHead, version: u64) -> Result<bool> {
        Ok(log::stood_at(&self.connection, head.id, version)? != head.applied)
    }

    /// The changes other than `change` that touched these records after a version, newest first.
    fn later(
        &self,
        records: &[(Entity, Id)],
        change: Id,
        version: u64,
        keep: impl Fn(&ChangeHead) -> Result<bool>,
    ) -> Result<Vec<ChangeHead>> {
        let mut touching = Vec::new();
        for &(entity, id) in records {
            touching.extend(log::touching(&self.connection, entity, id, version)?);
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
        for changed_back_blocks in [true, false] {
            let mut working = Working::new(self);
            working.changed_back_blocks = changed_back_blocks;
            let blocked = match working.back_all(rows.clone())? {
                Ok(changes) => {
                    return Ok(vec![Step {
                        change,
                        kind: ApplicationKind::Redo,
                        changes,
                    }]);
                }
                Err(blocked) => blocked,
            };
            let since = |one: &ChangeHead| self.reversed_since(one, head.version);
            let in_the_way = self.later(&blocked, change, head.version, since)?;
            if !in_the_way.is_empty() || !changed_back_blocks {
                return Err(StoreError::InTheWay(in_the_way));
            }
        }
        Err(StoreError::InTheWay(Vec::new()))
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
        let mut next = self.next_id;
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
                        id: next,
                        date,
                        amount,
                        payee: model.payee.filter(|&id| working.budget.payee(id).is_some()),
                        memo: "Balancing change".to_owned(),
                        cleared: Cleared::Uncleared,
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
                    next += 1;
                }
                Change::Assignment(_) => {
                    if let Ok(Some(change)) = working.back_one(row) {
                        changes.push(change);
                    }
                }
                Change::Payee(_) => {}
                _ => return Err(StoreError::NoBalance),
            }
        }
        if made.is_empty() {
            return Err(StoreError::NoBalance);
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
        let sql = self.connection.transaction()?;
        let last = steps.len().saturating_sub(1);
        // What the whole act did is told with its last step, which is the change that was named.
        let part = Act {
            at: act.at,
            connection: act.connection,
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
        sql.commit()?;
        for one in &applied {
            self.take(Arc::clone(&one.budget), &one.changes);
        }
        Ok(applied)
    }
}

fn sides<T>(delta: &Delta<T>) -> impl Iterator<Item = &T> {
    delta.before.iter().chain(&delta.after)
}

/// The records a transaction names.
fn names(transaction: &Transaction) -> Blocked {
    let transfer = transaction.transfer.map(|other| other.account);
    let accounts = [Some(transaction.account), transfer].into_iter().flatten();
    let payee = transaction.payee.map(|payee| (Entity::Payee, payee));
    let categories = transaction
        .lines
        .iter()
        .filter_map(|line| match line.category {
            Counts::Category(id) => Some((Entity::Category, id)),
            _ => None,
        });
    accounts
        .map(|account| (Entity::Account, account))
        .chain(payee)
        .chain(categories)
        .collect()
}

/// Whether a change to a transaction changes what its account holds, or when.
fn moves(change: &Change) -> bool {
    let Change::Transaction(Delta { before, after }) = change else {
        return false;
    };
    let figures = |one: &Option<Transaction>| {
        one.as_ref()
            .filter(|one| one.deleted.is_none())
            .map(|one| (one.account, one.date, one.amount))
    };
    figures(before) != figures(after)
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
