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
    Record, Transaction, TransactionKind, Transfer,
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
fn back<T: Record + Serialize + DeserializeOwned>(
    delta: Delta<T>,
    now: Option<T>,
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
    for name in old.keys().chain(new.keys()) {
        if old.get(name) == new.get(name) || merged.get(name) == old.get(name) {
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
        match row {
            Change::Settings(delta) => back(delta, budget.settings().cloned()),
            Change::Account(delta) => back(delta, budget.account(id).cloned()),
            Change::Group(delta) => back(delta, budget.group(id).cloned()),
            Change::Category(delta) => back(delta, budget.category(id).cloned()),
            // A payee that others were entered with since stays.
            Change::Payee(delta) if delta.before.is_none() && budget.is_used(id) => Ok(None),
            Change::Payee(delta) => back(delta, budget.payee(id).cloned()),
            Change::Loan(delta) => back(delta, budget.loan(id).cloned()),
            Change::Target(delta) => back(delta, budget.target(id).cloned()),
            Change::Note(delta) => {
                let month = delta
                    .after
                    .as_ref()
                    .or(delta.before.as_ref())
                    .map(|note| note.month);
                back(delta, month.and_then(|month| budget.note(month)).cloned())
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
            Change::Transaction(delta) => back(delta, self.transaction(id)?),
        }
    }

    /// What takes a whole change back, or the rows that stand in the way.
    fn back_all(&mut self, rows: Vec<Change>) -> Result<Result<Vec<Change>, Blocked>> {
        let mut changes = Vec::new();
        let mut blocked = Vec::new();
        // Payees go last: whether one stays depends on the transactions that go.
        let (payees, others): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .rev()
            .partition(|row| row.entity() == Entity::Payee);
        for row in others.into_iter().chain(payees) {
            let key = (row.entity(), row.id());
            match self.back_one(row) {
                Ok(None) => {}
                Err(Conflict::Fault(error)) => return Err(error),
                Err(Conflict::Replaced) => blocked.push(key),
                Ok(Some(change)) if blocked.is_empty() => {
                    match self.apply(std::slice::from_ref(&change)) {
                        Ok(()) => changes.push(change),
                        Err(_) => {
                            blocked.push(key);
                            blocked.extend(self.users(key.0, key.1)?);
                        }
                    }
                }
                // Something is in the way already: only look for what else is.
                Ok(Some(_)) => {}
            }
        }
        Ok(if blocked.is_empty() {
            Ok(changes)
        } else {
            Err(blocked)
        })
    }

    /// The records that name this one, so that it cannot go.
    fn users(&self, entity: Entity, id: Id) -> Result<Blocked> {
        let sql = &self.store.connection;
        let ids = |query: &str| -> Result<Vec<Id>> {
            let mut statement = sql.prepare_cached(query)?;
            let ids = statement
                .query_map([id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            Ok(ids)
        };
        let mut users = Vec::new();
        match entity {
            Entity::Account => {
                let transactions = ids("SELECT id FROM transactions WHERE account_id = ?1")?;
                users.extend(
                    transactions
                        .into_iter()
                        .map(|one| (Entity::Transaction, one)),
                );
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
                let lines =
                    ids("SELECT transaction_id FROM transaction_lines WHERE category_id = ?1")?;
                users.extend(lines.into_iter().map(|one| (Entity::Transaction, one)));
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
        let steps = self.plan_undo(change, how)?;
        self.run(steps, act)
    }

    /// What an undo would leave, and the changes it would take back. Nothing is written.
    pub fn preview_undo(&self, change: Id, how: How) -> Result<Outcome> {
        self.outcome(self.plan_undo(change, how)?)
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
        match self.plan_undo(change, How::Alone) {
            Ok(_) | Err(StoreError::AlreadyUndone(_)) => Ok(Vec::new()),
            Err(StoreError::Depends(later)) => Ok(later),
            Err(error) => Err(error),
        }
    }

    fn outcome(&self, steps: Vec<Step>) -> Result<Outcome> {
        let mut budget = Budget::clone(&self.budget);
        let mut heads = Vec::new();
        let mut changes = Vec::new();
        for step in steps {
            budget.apply(&step.changes)?;
            heads.push(log::head(&self.connection, step.change)?);
            changes.extend(step.changes);
        }
        Ok(Outcome {
            budget,
            heads,
            changes,
        })
    }

    fn plan_undo(&self, change: Id, how: How) -> Result<Vec<Step>> {
        let head = log::head(&self.connection, change)?;
        if !head.applied {
            return Err(StoreError::AlreadyUndone(Box::new(head)));
        }
        let mut working = Working::new(self);
        let mut steps = Vec::new();
        if let How::Balance(date) = how {
            let changes = self.balance(&mut working, &head, date)?;
            steps.push(Step {
                change,
                kind: ApplicationKind::Undo,
                changes,
            });
        } else {
            let mut path = BTreeSet::new();
            self.take_back(&mut working, &head, how, &mut path, &mut steps)?;
        }
        Ok(steps)
    }

    /// Adds the steps that undo a change, the ones it depends on first.
    fn take_back(
        &self,
        working: &mut Working<'_>,
        head: &ChangeHead,
        how: How,
        path: &mut BTreeSet<Id>,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        path.insert(head.id);
        loop {
            let rows = log::rows(&self.connection, head.version)?;
            let before = (working.budget.clone(), working.transactions.clone());
            let blocked = match working.back_all(rows)? {
                Ok(changes) => {
                    steps.push(Step {
                        change: head.id,
                        kind: ApplicationKind::Undo,
                        changes,
                    });
                    return Ok(());
                }
                Err(blocked) => blocked,
            };
            (working.budget, working.transactions) = before;
            let later = self.later(&blocked, head, |id| {
                path.contains(&id) || steps.iter().any(|step| step.change == id)
            })?;
            let (How::WithLater, Some(next)) = (how, later.first()) else {
                return Err(StoreError::Depends(later));
            };
            self.take_back(working, next, how, path, steps)?;
        }
    }

    /// The applied changes that touched these records after a change, newest first.
    fn later(
        &self,
        records: &[(Entity, Id)],
        head: &ChangeHead,
        done: impl Fn(Id) -> bool,
    ) -> Result<Vec<ChangeHead>> {
        let mut later = Vec::new();
        for &(entity, id) in records {
            later.extend(log::touching(&self.connection, entity, id, head.version)?);
        }
        let mut later = log::newest_first(&self.connection, later)?;
        later.retain(|one| one.applied && one.id != head.id && !done(one.id));
        Ok(later)
    }

    fn plan_redo(&self, change: Id) -> Result<Vec<Step>> {
        let head = log::head(&self.connection, change)?;
        if head.applied {
            return Err(StoreError::NotUndone(Box::new(head)));
        }
        let rows = log::rows(&self.connection, head.version)?;
        match Working::new(self).back_all(rows)? {
            Ok(changes) => Ok(vec![Step {
                change,
                kind: ApplicationKind::Redo,
                changes,
            }]),
            Err(blocked) => Err(StoreError::Depends(self.later(&blocked, &head, |_| false)?)),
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
        let mut next = self.next_id;
        // The new transaction for each old one, to link the two sides of a transfer.
        let mut made: BTreeMap<Id, Transaction> = BTreeMap::new();
        for row in log::rows(&self.connection, head.version)? {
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
                    made.insert(
                        model.id,
                        Transaction {
                            id: next,
                            date,
                            amount,
                            memo: "Balancing change".to_owned(),
                            cleared: Cleared::Uncleared,
                            kind: TransactionKind::Adjustment,
                            deleted: None,
                            lines,
                            ..model
                        },
                    );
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
