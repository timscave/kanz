//! A budget held in memory: its records, and every total worked out from them.
//!
//! The server and the page both hold one and both change it here, by applying [`Change`]s. That is
//! what makes a predicted figure and a saved one the same figure.
//!
//! Transactions are the one record it does not keep, since there may be tens of thousands. It keeps
//! what they add up to, and the few that still need a category.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{
    Account, AccountKind, Assignment, Category, CategoryMonth, CategoryTarget, Change, Cleared,
    Counts, Date, Delta, Entity, Format, Group, Id, Identity, Loan, LoanKind, Money, Month,
    MonthFlow, Note, Owed, Payee, ReadyToAssign, Record, Settings, TargetStatus, Transaction,
    ready_to_assign,
};

/// What an account holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Balance {
    /// Everything entered.
    pub working: Money,
    /// What the bank has: cleared and reconciled transactions.
    pub cleared: Money,
    /// How many transactions are not cleared.
    pub uncleared: u32,
    /// How many are cleared and not reconciled yet.
    pub to_reconcile: u32,
}

/// What went in and out of an account in a month.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountMonth {
    pub money_in: Money,
    /// Below zero.
    pub money_out: Money,
}

impl AccountMonth {
    pub fn total(self) -> Money {
        self.money_in + self.money_out
    }
}

/// How a payee was last used: the category that is suggested for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastUse {
    pub date: Date,
    pub transaction: Id,
    /// A category, or [`crate::READY_TO_ASSIGN`].
    pub category: Id,
}

/// Every record and total of a budget at one version, as it is stored and as the page loads it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub version: u64,
    pub settings: Option<Settings>,
    pub accounts: Vec<Account>,
    pub groups: Vec<Group>,
    pub categories: Vec<Category>,
    pub payees: Vec<Payee>,
    pub loans: Vec<Loan>,
    pub targets: Vec<CategoryTarget>,
    pub notes: Vec<Note>,
    /// Category, month, carried, Assigned, Activity.
    pub category_months: Vec<(Id, Month, Money, Money, Money)>,
    pub months: Vec<(Month, MonthFlow)>,
    pub account_months: Vec<(Id, Month, AccountMonth)>,
    pub balances: Vec<(Id, Balance)>,
    /// The transactions that need a category.
    pub needs_category: Vec<Transaction>,
    pub last_uses: Vec<(Id, LastUse)>,
    /// How many transactions name each account, payee and category, deleted ones included.
    pub uses: Vec<(Id, u32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Budget {
    pub version: u64,
    settings: Option<Settings>,
    accounts: BTreeMap<Id, Account>,
    groups: BTreeMap<Id, Group>,
    categories: BTreeMap<Id, Category>,
    payees: BTreeMap<Id, Payee>,
    loans: BTreeMap<Id, Loan>,
    targets: BTreeMap<Id, CategoryTarget>,
    notes: BTreeMap<Month, Note>,
    /// Only the months in which something was assigned or happened. The others follow from the one
    /// before.
    category_months: BTreeMap<(Id, Month), CategoryMonth>,
    months: BTreeMap<Month, MonthFlow>,
    account_months: BTreeMap<(Id, Month), AccountMonth>,
    balances: BTreeMap<Id, Balance>,
    needs_category: BTreeMap<Id, Transaction>,
    last_uses: BTreeMap<Id, LastUse>,
    uses: BTreeMap<Id, u32>,
    /// The categories to work out again, from their first month touched.
    dirty: BTreeMap<Id, Month>,
    touched: Touched,
}

/// The totals that changed. One that is no longer there has nothing left to hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    pub category_months: BTreeSet<(Id, Month)>,
    pub months: BTreeSet<Month>,
    pub account_months: BTreeSet<(Id, Month)>,
    pub balances: BTreeSet<Id>,
}

/// Why an account may not be left as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// It is closed, and there is money in it.
    Closed,
    /// It is a loan, and more was paid than was owed.
    Overpaid,
}

/// A change that does not fit the budget. An operation that checks what it is given never causes
/// one, so this is a fault in the program or the file and not in what a person typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Broken {
    /// The record is not as it was when the change was made.
    Moved(Entity, Id),
    /// It names a record that is not there.
    Missing(Entity, Id, &'static str),
    /// It is still named by other records.
    InUse(Entity, Id),
    /// The record contradicts itself.
    Shape(Entity, Id, &'static str),
    /// The accounts do not hold what the budget explains.
    Identity(Month, Identity),
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Moved(entity, id) => write!(f, "{entity:?} {id} is not as it was"),
            Self::Missing(entity, id, what) => write!(f, "{entity:?} {id} names no {what}"),
            Self::InUse(entity, id) => write!(f, "{entity:?} {id} is still in use"),
            Self::Shape(entity, id, why) => write!(f, "{entity:?} {id}: {why}"),
            Self::Identity(month, identity) => {
                write!(
                    f,
                    "{month} is off by {:?}: {identity:?}",
                    identity.difference()
                )
            }
        }
    }
}

impl std::error::Error for Broken {}

/// Puts the new state of a record in its place, if the old one is there.
fn swap<K: Ord, T: Record>(
    records: &mut BTreeMap<K, T>,
    key: K,
    entity: Entity,
    delta: &Delta<T>,
) -> Result<(), Broken> {
    if records.get(&key) != delta.before.as_ref() {
        let id = delta
            .before
            .as_ref()
            .or(delta.after.as_ref())
            .map_or(0, Record::id);
        return Err(Broken::Moved(entity, id));
    }
    match &delta.after {
        Some(after) => records.insert(key, after.clone()),
        None => records.remove(&key),
    };
    Ok(())
}

impl Budget {
    pub fn settings(&self) -> Option<&Settings> {
        self.settings.as_ref()
    }

    /// How amounts and dates are written; the usual way before a choice was made.
    pub fn format(&self) -> Format {
        self.settings
            .as_ref()
            .map(Settings::format)
            .unwrap_or_default()
    }

    pub fn account(&self, id: Id) -> Option<&Account> {
        self.accounts.get(&id)
    }

    pub fn group(&self, id: Id) -> Option<&Group> {
        self.groups.get(&id)
    }

    pub fn category(&self, id: Id) -> Option<&Category> {
        self.categories.get(&id)
    }

    pub fn payee(&self, id: Id) -> Option<&Payee> {
        self.payees.get(&id)
    }

    pub fn loan(&self, account: Id) -> Option<&Loan> {
        self.loans.get(&account)
    }

    pub fn target(&self, category: Id) -> Option<&CategoryTarget> {
        self.targets.get(&category)
    }

    pub fn note(&self, month: Month) -> Option<&Note> {
        self.notes.get(&month)
    }

    /// In the order a person gave them.
    pub fn accounts(&self) -> Vec<&Account> {
        let mut accounts: Vec<_> = self.accounts.values().collect();
        accounts.sort_by_key(|account| (account.position, account.id));
        accounts
    }

    /// In the order a person gave them.
    pub fn groups(&self) -> Vec<&Group> {
        let mut groups: Vec<_> = self.groups.values().collect();
        groups.sort_by_key(|group| (group.position, group.id));
        groups
    }

    /// Every category, by group and then in the order a person gave them.
    pub fn categories(&self) -> Vec<&Category> {
        let mut categories: Vec<_> = self.categories.values().collect();
        categories.sort_by_key(|category| {
            let group = self
                .groups
                .get(&category.group)
                .map_or(0, |group| group.position);
            (group, category.group, category.position, category.id)
        });
        categories
    }

    /// Whether a category is put away, by itself or with its group.
    pub fn is_hidden(&self, category: &Category) -> bool {
        category.hidden || self.group(category.group).is_some_and(|group| group.hidden)
    }

    pub fn payees(&self) -> impl Iterator<Item = &Payee> {
        self.payees.values()
    }

    pub fn loans(&self) -> impl Iterator<Item = &Loan> {
        self.loans.values()
    }

    pub fn targets(&self) -> impl Iterator<Item = &CategoryTarget> {
        self.targets.values()
    }

    pub fn balance(&self, account: Id) -> Balance {
        self.balances.get(&account).copied().unwrap_or_default()
    }

    /// What was paid on a loan above what was owed, or paid back above what was lent.
    fn overpaid(&self, account: Id) -> Money {
        let balance = self.balance(account).working;
        match self.loan(account).map(|loan| loan.kind) {
            None => Money::ZERO,
            Some(LoanKind::Lent) => (-balance).or_zero(),
            Some(_) => balance.or_zero(),
        }
    }

    /// The first account that these changes, made to `before`, leave as it may not be.
    pub fn unfit(&self, before: &Self, changes: &[Change]) -> Option<(Id, Unfit)> {
        let accounts = changes.iter().flat_map(|change| match change {
            Change::Account(_) | Change::Loan(_) => vec![change.id()],
            Change::Transaction(delta) => {
                let sides = delta.before.iter().chain(&delta.after);
                sides.map(|one| one.account).collect()
            }
            _ => vec![],
        });
        accounts.into_iter().find_map(|id| {
            let closed = self.account(id).is_some_and(|account| account.closed);
            if closed && !self.balance(id).working.is_zero() {
                Some((id, Unfit::Closed))
            } else if self.overpaid(id) > before.overpaid(id) {
                Some((id, Unfit::Overpaid))
            } else {
                None
            }
        })
    }

    /// What an account held at the end of a month.
    pub fn balance_at(&self, account: Id, month: Month) -> Money {
        self.account_months
            .range((account, FIRST)..=(account, month))
            .map(|(_, change)| change.total())
            .sum()
    }

    /// What went through an account, month by month, oldest first.
    pub fn account_months(&self, account: Id) -> impl Iterator<Item = (Month, AccountMonth)> {
        self.account_months
            .range((account, FIRST)..=(account, LAST))
            .map(|(&(_, month), &change)| (month, change))
    }

    pub fn account_month(&self, account: Id, month: Month) -> AccountMonth {
        self.account_months
            .get(&(account, month))
            .copied()
            .unwrap_or_default()
    }

    pub fn needs_category(&self) -> impl DoubleEndedIterator<Item = &Transaction> {
        self.needs_category.values()
    }

    pub fn last_use(&self, payee: Id) -> Option<&LastUse> {
        self.last_uses.get(&payee)
    }

    /// Whether any transaction names it, deleted ones included.
    pub fn is_used(&self, id: Id) -> bool {
        self.uses.contains_key(&id)
    }

    /// How many transactions name it, deleted ones included.
    pub fn uses(&self, id: Id) -> u32 {
        self.uses.get(&id).copied().unwrap_or(0)
    }

    /// A category in a month, whether or not anything happened in it then.
    pub fn category_month(&self, category: Id, month: Month) -> CategoryMonth {
        match self
            .category_months
            .range((category, FIRST)..=(category, month))
            .next_back()
        {
            Some((&(_, at), cell)) if at == month => *cell,
            Some((_, cell)) => cell.into_next(),
            None => CategoryMonth::default(),
        }
    }

    /// The totals kept for a category and a month; `None` when nothing happened in it then.
    pub fn kept(&self, category: Id, month: Month) -> Option<CategoryMonth> {
        self.category_months.get(&(category, month)).copied()
    }

    /// The months in which something was assigned to a category or happened in it, oldest first.
    pub fn category_months(
        &self,
        category: Id,
    ) -> impl DoubleEndedIterator<Item = (Month, CategoryMonth)> {
        self.category_months
            .range((category, FIRST)..=(category, LAST))
            .map(|(&(_, month), &cell)| (month, cell))
    }

    pub fn flow(&self, month: Month) -> MonthFlow {
        self.months.get(&month).copied().unwrap_or_default()
    }

    /// The months in which anything happened, oldest first.
    pub fn months(&self) -> impl DoubleEndedIterator<Item = (Month, &MonthFlow)> {
        self.months.iter().map(|(&month, flow)| (month, flow))
    }

    pub fn ready_to_assign(&self, month: Month) -> ReadyToAssign {
        ready_to_assign(self.months(), month)
    }

    /// What is owed on a loan at the end of a month, and what was owed before its payments. Below
    /// zero for money lent.
    pub fn owed(&self, account: Id, month: Month) -> Owed {
        let now = -self.balance_at(account, month);
        let paid = self
            .account_months
            .get(&(account, month))
            .map_or(Money::ZERO, |m| m.money_in);
        Owed {
            at_start: now + paid,
            now,
        }
    }

    /// What a category's target asks for in a month; `None` when it has no target.
    pub fn target_status(&self, category: Id, month: Month) -> Option<TargetStatus> {
        let target = self.targets.get(&category)?;
        self.status_of(target, month)
    }

    /// The same for a target that is not saved, which is how a change is shown before it is made.
    pub fn status_of(&self, target: &CategoryTarget, month: Month) -> Option<TargetStatus> {
        let loan = target.loan.and_then(|loan| self.loans.get(&loan));
        let owed = target
            .loan
            .map(|loan| self.owed(loan, month))
            .unwrap_or_default();
        let cell = self.category_month(target.category, month);
        Some(target.rule(loan)?.status(month, cell, owed, target.paused))
    }

    /// The change that makes the amount assigned to a category in a month exactly `amount`; `None`
    /// when it is that already.
    pub fn assignment(&self, category: Id, month: Month, amount: Money) -> Option<Change> {
        let record = |amount: Money| {
            (!amount.is_zero()).then_some(Assignment {
                month,
                category,
                amount,
            })
        };
        let now = self
            .category_months
            .get(&(category, month))
            .map_or(Money::ZERO, |c| c.assigned);
        (now != amount).then(|| {
            Assignment::change(Delta {
                before: record(now),
                after: record(amount),
            })
        })
    }

    /// The balance identity at the end of a month.
    pub fn identity(&self, month: Month) -> Identity {
        let ready = self.ready_to_assign(month);
        Identity {
            accounts: self
                .account_months
                .iter()
                .filter(|&(&(account, at), _)| {
                    at <= month && self.accounts.get(&account).is_some_and(|one| one.on_budget)
                })
                .map(|(_, change)| change.total())
                .sum(),
            ready_to_assign: ready.amount,
            held_for_later: ready.held_for_later,
            available: self
                .categories
                .keys()
                .map(|&category| self.category_month(category, month).available)
                .sum(),
            uncategorised: self
                .months
                .range(..=month)
                .map(|(_, flow)| flow.uncategorised)
                .sum(),
        }
    }

    /// Applies changes, all of them or none, and proves that the budget still adds up. Returns the
    /// totals they changed.
    ///
    /// On an error the budget is left half changed: the caller works on a copy and drops it.
    pub fn apply(&mut self, changes: &[Change]) -> Result<Touched, Broken> {
        let touched = self.replay(changes)?;
        self.prove(&touched)?;
        Ok(touched)
    }

    /// The same without the proof, for changes that were proved when they were made.
    pub fn replay(&mut self, changes: &[Change]) -> Result<Touched, Broken> {
        for change in changes {
            self.change(change)?;
        }
        self.settle();
        Ok(std::mem::take(&mut self.touched))
    }

    fn change(&mut self, change: &Change) -> Result<(), Broken> {
        let (entity, id) = (change.entity(), change.id());
        match change {
            Change::Settings(delta) => {
                if self.settings != delta.before {
                    return Err(Broken::Moved(entity, id));
                }
                self.settings.clone_from(&delta.after);
            }
            Change::Account(delta) => {
                if let (Some(before), Some(after)) = (&delta.before, &delta.after)
                    && before.on_budget != after.on_budget
                {
                    return Err(Broken::Shape(
                        entity,
                        id,
                        "an account cannot move to the budget",
                    ));
                }
                if delta.after.is_none() && (self.is_used(id) || self.loans.contains_key(&id)) {
                    return Err(Broken::InUse(entity, id));
                }
                swap(&mut self.accounts, id, entity, delta)?;
            }
            Change::Group(delta) => {
                if delta.after.is_none() && self.categories.values().any(|one| one.group == id) {
                    return Err(Broken::InUse(entity, id));
                }
                swap(&mut self.groups, id, entity, delta)?;
            }
            Change::Category(delta) => {
                if let Some(after) = &delta.after {
                    if !self.groups.contains_key(&after.group) {
                        return Err(Broken::Missing(entity, id, "group"));
                    }
                } else if self.is_used(id)
                    || self.targets.contains_key(&id)
                    || self.loans.values().any(|loan| loan.category == Some(id))
                    || self
                        .category_months(id)
                        .any(|(_, cell)| !cell.assigned.is_zero())
                {
                    return Err(Broken::InUse(entity, id));
                }
                swap(&mut self.categories, id, entity, delta)?;
            }
            Change::Payee(delta) => {
                if delta.after.is_none() && self.is_used(id) {
                    return Err(Broken::InUse(entity, id));
                }
                swap(&mut self.payees, id, entity, delta)?;
            }
            Change::Loan(delta) => {
                if let Some(after) = &delta.after {
                    let account = self.accounts.get(&after.account);
                    if account.is_none_or(|one| one.kind != AccountKind::Loan) {
                        return Err(Broken::Missing(entity, id, "loan account"));
                    }
                    if after
                        .category
                        .is_some_and(|one| !self.categories.contains_key(&one))
                    {
                        return Err(Broken::Missing(entity, id, "category"));
                    }
                } else if self.targets.values().any(|target| target.loan == Some(id)) {
                    return Err(Broken::InUse(entity, id));
                }
                swap(&mut self.loans, id, entity, delta)?;
            }
            Change::Target(delta) => {
                if let Some(after) = &delta.after {
                    if !self.categories.contains_key(&after.category) {
                        return Err(Broken::Missing(entity, id, "category"));
                    }
                    if after
                        .loan
                        .is_some_and(|loan| !self.loans.contains_key(&loan))
                    {
                        return Err(Broken::Missing(entity, id, "loan"));
                    }
                    if after
                        .rule(after.loan.and_then(|loan| self.loans.get(&loan)))
                        .is_none()
                    {
                        return Err(Broken::Shape(entity, id, "it lacks its date or its loan"));
                    }
                }
                swap(&mut self.targets, id, entity, delta)?;
            }
            Change::Note(delta) => {
                if let Some(note) = delta.after.as_ref().or(delta.before.as_ref()) {
                    swap(&mut self.notes, note.month, entity, delta)?;
                }
            }
            Change::Assignment(delta) => self.assign(delta)?,
            Change::Transaction(delta) => {
                if let Some(before) = &delta.before {
                    self.count(before, false)?;
                }
                if let Some(after) = &delta.after {
                    self.count(after, true)?;
                }
            }
        }
        Ok(())
    }

    fn assign(&mut self, delta: &Delta<Assignment>) -> Result<(), Broken> {
        let Some(Assignment {
            month, category, ..
        }) = delta.after.as_ref().or(delta.before.as_ref()).cloned()
        else {
            return Ok(());
        };
        let id = Assignment::id(category, month);
        if !self.categories.contains_key(&category) {
            return Err(Broken::Missing(Entity::Assignment, id, "category"));
        }
        if delta
            .after
            .as_ref()
            .is_some_and(|after| after.amount.is_zero())
        {
            return Err(Broken::Shape(Entity::Assignment, id, "nothing is assigned"));
        }
        let amount = |record: &Option<Assignment>| {
            record
                .as_ref()
                .map_or(Money::ZERO, |assignment| assignment.amount)
        };
        let cell = self.category_months.entry((category, month)).or_default();
        if cell.assigned != amount(&delta.before) {
            return Err(Broken::Moved(Entity::Assignment, id));
        }
        cell.assigned = amount(&delta.after);
        self.months.entry(month).or_default().assigned +=
            amount(&delta.after) - amount(&delta.before);
        self.touched.months.insert(month);
        self.mark(category, month);
        Ok(())
    }

    fn mark(&mut self, category: Id, month: Month) {
        // Even when its Available ends as it was: what was assigned and spent may both differ.
        self.touched.category_months.insert((category, month));
        let first = self.dirty.entry(category).or_insert(month);
        *first = month.min(*first);
    }

    /// Why a transaction cannot be, if it cannot.
    fn fault(&self, transaction: &Transaction) -> Option<Broken> {
        let entity = Entity::Transaction;
        let id = transaction.id;
        let Some(account) = self.accounts.get(&transaction.account) else {
            return Some(Broken::Missing(entity, id, "account"));
        };
        if transaction
            .payee
            .is_some_and(|payee| !self.payees.contains_key(&payee))
        {
            return Some(Broken::Missing(entity, id, "payee"));
        }
        let mut within = false;
        if let Some(transfer) = transaction.transfer {
            let Some(other) = self.accounts.get(&transfer.account) else {
                return Some(Broken::Missing(entity, id, "account on the other side"));
            };
            within = other.on_budget;
        }
        if !account.on_budget || within {
            return (!transaction.lines.is_empty()).then_some(Broken::Shape(
                entity,
                id,
                "it counts in no category",
            ));
        }
        for line in &transaction.lines {
            if let Counts::Category(category) = line.category
                && !self.categories.contains_key(&category)
            {
                return Some(Broken::Missing(entity, id, "category"));
            }
        }
        let total: Money = transaction.lines.iter().map(|line| line.amount).sum();
        (transaction.lines.is_empty() || total != transaction.amount).then_some(Broken::Shape(
            entity,
            id,
            "its lines do not add up to it",
        ))
    }

    /// Adds a transaction to every total it counts in, or takes it out.
    fn count(&mut self, transaction: &Transaction, add: bool) -> Result<(), Broken> {
        if let Some(fault) = self.fault(transaction) {
            return Err(fault);
        }
        let categories = transaction
            .lines
            .iter()
            .filter_map(|line| match line.category {
                Counts::Category(category) => Some(category),
                _ => None,
            });
        for id in categories
            .chain([transaction.account])
            .chain(transaction.payee)
        {
            self.count_use(id, add);
        }
        if transaction.deleted.is_some() {
            return Ok(());
        }
        let signed = |amount: Money| if add { amount } else { -amount };
        let step = |count: &mut u32| {
            *count = if add {
                *count + 1
            } else {
                count.saturating_sub(1)
            };
        };

        let balance = self.balances.entry(transaction.account).or_default();
        balance.working += signed(transaction.amount);
        match transaction.cleared {
            Cleared::Uncleared => step(&mut balance.uncleared),
            Cleared::Cleared => step(&mut balance.to_reconcile),
            Cleared::Reconciled => {}
        }
        if transaction.cleared != Cleared::Uncleared {
            balance.cleared += signed(transaction.amount);
        }
        if *balance == Balance::default() {
            self.balances.remove(&transaction.account);
        }
        self.touched.balances.insert(transaction.account);

        let month = transaction.date.month();
        let key = (transaction.account, month);
        let through = self.account_months.entry(key).or_default();
        if transaction.amount.is_negative() {
            through.money_out += signed(transaction.amount);
        } else {
            through.money_in += signed(transaction.amount);
        }
        if *through == AccountMonth::default() {
            self.account_months.remove(&key);
        }
        self.touched.account_months.insert(key);

        for line in &transaction.lines {
            let amount = signed(line.amount);
            let flow = self.months.entry(month).or_default();
            match line.category {
                Counts::ReadyToAssign => flow.income += amount,
                Counts::Uncategorised => flow.uncategorised += amount,
                Counts::Category(category) => {
                    flow.activity += amount;
                    self.category_months
                        .entry((category, month))
                        .or_default()
                        .activity += amount;
                    self.mark(category, month);
                }
            }
        }
        self.touched.months.insert(month);

        if transaction.needs_category() {
            if add {
                self.needs_category
                    .insert(transaction.id, transaction.clone());
            } else {
                self.needs_category.remove(&transaction.id);
            }
        }
        if add {
            self.remember(transaction);
        }
        Ok(())
    }

    fn count_use(&mut self, id: Id, add: bool) {
        let uses = self.uses.entry(id).or_default();
        *uses = if add {
            *uses + 1
        } else {
            uses.saturating_sub(1)
        };
        if *uses == 0 {
            self.uses.remove(&id);
        }
    }

    /// Keeps the category a payee was last used with. It is a suggestion: it is not taken back when
    /// the transaction is.
    fn remember(&mut self, transaction: &Transaction) {
        let (Some(payee), [line]) = (transaction.payee, transaction.lines.as_slice()) else {
            return;
        };
        let Some(category) = crate::to_number(line.category) else {
            return;
        };
        let use_now = LastUse {
            date: transaction.date,
            transaction: transaction.id,
            category,
        };
        let last = self.last_uses.entry(payee).or_insert(use_now);
        if (use_now.date, use_now.transaction) >= (last.date, last.transaction) {
            *last = use_now;
        }
    }

    /// Carries every category that changed forward from its first month touched.
    fn settle(&mut self) {
        for (category, first) in std::mem::take(&mut self.dirty) {
            let before = first.previous();
            let mut left = self.category_month(category, before).available.or_zero();
            let mut empty = Vec::new();
            for (&key, cell) in self
                .category_months
                .range_mut((category, first)..=(category, LAST))
            {
                // Until now `available` is what it was before the changes.
                let settled = CategoryMonth::new(left, cell.assigned, cell.activity);
                let nothing = cell.assigned.is_zero() && cell.activity.is_zero();
                if settled != *cell || nothing {
                    let more = settled.overspent() - cell.overspent();
                    if !more.is_zero() {
                        self.months.entry(key.1).or_default().overspent += more;
                        self.touched.months.insert(key.1);
                    }
                    self.touched.category_months.insert(key);
                    *cell = settled;
                }
                if nothing {
                    empty.push(key);
                }
                left = settled.available.or_zero();
            }
            for key in empty {
                self.category_months.remove(&key);
            }
        }
        for month in &self.touched.months {
            if self.months.get(month) == Some(&MonthFlow::default()) {
                self.months.remove(month);
            }
        }
    }

    /// The balance identity in each month that changed, and at the end of the budget.
    fn prove(&self, touched: &Touched) -> Result<(), Broken> {
        let last = self.months.keys().next_back().copied();
        let accounts = touched.account_months.iter().map(|&(_, month)| month);
        let months: BTreeSet<Month> = touched
            .months
            .iter()
            .copied()
            .chain(accounts)
            .chain(last)
            .collect();
        for month in months {
            let identity = self.identity(month);
            if !identity.holds() {
                return Err(Broken::Identity(month, identity));
            }
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            version: self.version,
            settings: self.settings.clone(),
            accounts: self.accounts.values().cloned().collect(),
            groups: self.groups.values().cloned().collect(),
            categories: self.categories.values().cloned().collect(),
            payees: self.payees.values().cloned().collect(),
            loans: self.loans.values().cloned().collect(),
            targets: self.targets.values().cloned().collect(),
            notes: self.notes.values().cloned().collect(),
            category_months: self
                .category_months
                .iter()
                .map(|(&(id, month), cell)| (id, month, cell.carried, cell.assigned, cell.activity))
                .collect(),
            months: self
                .months
                .iter()
                .map(|(&month, &flow)| (month, flow))
                .collect(),
            account_months: self
                .account_months
                .iter()
                .map(|(&(id, month), &change)| (id, month, change))
                .collect(),
            balances: self
                .balances
                .iter()
                .map(|(&id, &balance)| (id, balance))
                .collect(),
            needs_category: self.needs_category.values().cloned().collect(),
            last_uses: self
                .last_uses
                .iter()
                .map(|(&id, &last)| (id, last))
                .collect(),
            uses: self.uses.iter().map(|(&id, &uses)| (id, uses)).collect(),
        }
    }
}

impl From<Snapshot> for Budget {
    fn from(from: Snapshot) -> Self {
        fn by_id<T: Record>(records: Vec<T>) -> BTreeMap<Id, T> {
            records
                .into_iter()
                .map(|record| (record.id(), record))
                .collect()
        }
        Self {
            version: from.version,
            settings: from.settings,
            accounts: by_id(from.accounts),
            groups: by_id(from.groups),
            categories: by_id(from.categories),
            payees: by_id(from.payees),
            loans: by_id(from.loans),
            targets: by_id(from.targets),
            notes: from
                .notes
                .into_iter()
                .map(|note| (note.month, note))
                .collect(),
            category_months: from
                .category_months
                .into_iter()
                .map(|(id, month, carried, assigned, activity)| {
                    ((id, month), CategoryMonth::new(carried, assigned, activity))
                })
                .collect(),
            months: from.months.into_iter().collect(),
            account_months: from
                .account_months
                .into_iter()
                .map(|(id, month, change)| ((id, month), change))
                .collect(),
            balances: from.balances.into_iter().collect(),
            needs_category: by_id(from.needs_category),
            last_uses: from.last_uses.into_iter().collect(),
            uses: from.uses.into_iter().collect(),
            dirty: BTreeMap::new(),
            touched: Touched::default(),
        }
    }
}

const FIRST: Month = Month::FIRST;
const LAST: Month = Month::LAST;

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{
        DateFormat, Line, LoanKind, NumberFormat, READY_TO_ASSIGN, TargetKind, TransactionKind,
        Transfer, Weekday, from_number, work_out,
    };

    const CASH: Id = 1;
    const CURRENT: Id = 2;
    const LOAN: Id = 3;
    const GROUP: Id = 10;
    const FOOD: Id = 11;
    const DEBT: Id = 12;
    const FUN: Id = 13;

    fn month(text: &str) -> Month {
        text.parse().unwrap()
    }

    fn units(units: i64) -> Money {
        Money::units(units)
    }

    fn account(id: Id, kind: AccountKind) -> Account {
        Account {
            id,
            name: format!("Account {id}"),
            kind,
            on_budget: kind != AccountKind::Loan,
            position: id,
            closed: false,
            added: Date::new(2026, 1, 1).unwrap(),
            reconciled: None,
        }
    }

    fn category(id: Id) -> Category {
        Category {
            id,
            group: GROUP,
            name: format!("Category {id}"),
            position: id,
            hidden: false,
            pinned: None,
            note: String::new(),
        }
    }

    fn set_up() -> Budget {
        let mut budget = Budget::default();
        budget
            .apply(&[
                Change::new(Settings {
                    currency: "MAD".into(),
                    numbers: NumberFormat::default(),
                    dates: DateFormat::default(),
                    week_starts: Weekday::Monday,
                    began: month("2026-10"),
                }),
                Change::new(account(CASH, AccountKind::Cash)),
                Change::new(account(CURRENT, AccountKind::Current)),
                Change::new(account(LOAN, AccountKind::Loan)),
                Change::new(Group {
                    id: GROUP,
                    name: "Everyday".into(),
                    colour: "#0C787C".into(),
                    position: 0,
                    hidden: false,
                }),
                Change::new(category(FOOD)),
                Change::new(category(DEBT)),
                Change::new(category(FUN)),
                Change::new(Loan {
                    account: LOAN,
                    kind: LoanKind::Flexible,
                    original: units(2000),
                    rate: 0,
                    payment: Money::ZERO,
                    payment_day: None,
                    category: Some(DEBT),
                    who: "A relative".into(),
                    interest_through: None,
                }),
            ])
            .unwrap();
        budget
    }

    fn transaction(id: Id, date: &str, account: Id, amount: Money) -> Transaction {
        Transaction {
            id,
            date: date.parse().unwrap(),
            account,
            payee: None,
            memo: String::new(),
            amount,
            cleared: Cleared::Uncleared,
            kind: TransactionKind::Normal,
            transfer: None,
            deleted: None,
            lines: vec![],
        }
    }

    fn spent(id: Id, date: &str, category: Option<Id>, amount: i64) -> Transaction {
        let mut spent = transaction(id, date, CASH, units(amount));
        spent.lines = vec![Line {
            category: from_number(category),
            amount: units(amount),
            memo: "".into(),
        }];
        spent
    }

    #[test]
    fn a_payment_moves_the_account_the_loan_and_the_category() {
        let mut budget = set_up();
        let mut paid = spent(102, "2026-12-05", Some(DEBT), -500);
        paid.transfer = Some(Transfer {
            transaction: 103,
            account: LOAN,
        });
        let mut received = transaction(103, "2026-12-05", LOAN, units(500));
        received.transfer = Some(Transfer {
            transaction: 102,
            account: CASH,
        });
        budget
            .apply(&[
                Change::new(spent(100, "2026-12-01", Some(READY_TO_ASSIGN), 3000)),
                Change::new(transaction(101, "2026-11-02", LOAN, units(-2000))),
                Change::new(paid),
                Change::new(received),
                budget
                    .assignment(DEBT, month("2026-12"), units(600))
                    .unwrap(),
                Change::new(CategoryTarget {
                    category: DEBT,
                    kind: TargetKind::PayOff,
                    amount: Money::ZERO,
                    by: Some(month("2027-01")),
                    yearly: false,
                    loan: Some(LOAN),
                    paused: false,
                    since: month("2026-12"),
                }),
            ])
            .unwrap();
        let december = month("2026-12");
        assert_eq!(budget.balance(CASH).working, units(2500));
        assert_eq!(budget.balance(LOAN).working, units(-1500));
        let owed = budget.owed(LOAN, december);
        assert_eq!((owed.at_start, owed.now), (units(2000), units(1500)));
        assert_eq!(budget.category_month(DEBT, december).available, units(100));
        let status = budget.target_status(DEBT, december).unwrap();
        assert_eq!(
            (status.monthly, status.more_needed),
            (units(1000), units(400))
        );
        assert_eq!(budget.ready_to_assign(december).amount, units(2400));
    }

    #[test]
    fn a_change_that_does_not_fit_is_refused() {
        let refused = |change: Change| set_up().apply(&[change]).unwrap_err();
        let mut short = spent(100, "2026-12-01", Some(FOOD), -50);
        short.lines[0].amount = units(-40);
        assert!(matches!(
            refused(Change::new(short)),
            Broken::Shape(Entity::Transaction, 100, _)
        ));
        let lost = spent(100, "2026-12-01", Some(99), -50);
        assert_eq!(
            refused(Change::new(lost)),
            Broken::Missing(Entity::Transaction, 100, "category")
        );
        let mut beside = spent(100, "2026-12-01", Some(FOOD), -50);
        beside.account = LOAN;
        assert!(matches!(refused(Change::new(beside)), Broken::Shape(..)));
        assert_eq!(
            refused(Change::remove(category(DEBT))),
            Broken::InUse(Entity::Category, DEBT)
        );
        assert_eq!(
            refused(Change::replace(category(99), category(99))),
            Broken::Moved(Entity::Category, 99)
        );
    }

    #[test]
    fn one_side_of_a_transfer_does_not_add_up() {
        let mut out = transaction(100, "2026-12-05", CASH, units(-500));
        out.transfer = Some(Transfer {
            transaction: 101,
            account: CURRENT,
        });
        let mut into = transaction(101, "2026-12-05", CURRENT, units(500));
        into.transfer = Some(Transfer {
            transaction: 100,
            account: CASH,
        });
        let alone = set_up().apply(&[Change::new(out.clone())]).unwrap_err();
        assert!(matches!(alone, Broken::Identity(..)), "{alone}");
        assert!(
            set_up()
                .apply(&[Change::new(out), Change::new(into)])
                .is_ok()
        );
    }

    #[test]
    fn the_category_a_payee_was_last_used_with_is_remembered() {
        let mut budget = set_up();
        let payee = Payee {
            id: 50,
            name: "Marché central".into(),
            hidden: false,
        };
        budget.apply(&[Change::new(payee)]).unwrap();
        for (id, date, category) in [
            (100, "2026-12-01", FUN),
            (101, "2026-12-03", FOOD),
            (102, "2026-11-01", FUN),
        ] {
            let mut one = spent(id, date, Some(category), -10);
            one.payee = Some(50);
            budget.apply(&[Change::new(one)]).unwrap();
        }
        assert_eq!(budget.last_use(50).unwrap().category, FOOD);
        assert_eq!(budget.uses(50), 3);
    }

    /// A step of a random walk: a transaction added, replaced or taken away, or an assignment.
    #[derive(Clone, Debug)]
    enum Step {
        Add {
            day: i32,
            lines: Vec<(Option<Id>, i64)>,
            cleared: Cleared,
        },
        Replace {
            which: usize,
            day: i32,
            amount: i64,
        },
        Delete {
            which: usize,
        },
        Remove {
            which: usize,
        },
        Assign {
            category: Id,
            month: i32,
            amount: i64,
        },
    }

    fn any_step() -> impl Strategy<Value = Step> {
        let category = prop_oneof![
            Just(None),
            Just(Some(READY_TO_ASSIGN)),
            Just(Some(FOOD)),
            Just(Some(FUN)),
            Just(Some(DEBT)),
        ];
        let cleared = prop_oneof![
            Just(Cleared::Uncleared),
            Just(Cleared::Cleared),
            Just(Cleared::Reconciled)
        ];
        let line = (category, -200_000i64..200_000);
        prop_oneof![
            4 => (0i32..200, prop::collection::vec(line, 1..4), cleared)
                .prop_map(|(day, lines, cleared)| Step::Add { day, lines, cleared }),
            2 => (any::<usize>(), 0i32..200, -200_000i64..200_000)
                .prop_map(|(which, day, amount)| Step::Replace { which, day, amount }),
            1 => any::<usize>().prop_map(|which| Step::Delete { which }),
            1 => any::<usize>().prop_map(|which| Step::Remove { which }),
            3 => (FOOD..=FUN, 0i32..7, -200_000i64..200_000)
                .prop_map(|(category, month, amount)| Step::Assign { category, month, amount }),
        ]
    }

    fn day(offset: i32) -> Date {
        "2026-10-01"
            .parse::<Date>()
            .unwrap()
            .plus_days(offset)
            .unwrap()
    }

    /// What a step does to the budget and to the plain list of transactions beside it.
    fn take(step: Step, budget: &Budget, list: &mut BTreeMap<Id, Transaction>) -> Option<Change> {
        let pick = |list: &BTreeMap<Id, Transaction>, which: usize| {
            (!list.is_empty()).then(|| list.values().nth(which % list.len()).unwrap().clone())
        };
        Some(match step {
            Step::Add {
                day: at,
                lines,
                cleared,
            } => {
                let id = 100 + list.last_key_value().map_or(0, |(id, _)| *id);
                let total = lines.iter().map(|&(_, amount)| amount).sum();
                let mut new = transaction(id, "2026-10-01", CASH, Money::from_milli(total));
                new.date = day(at);
                new.cleared = cleared;
                new.lines = lines
                    .into_iter()
                    .map(|(category, amount)| Line {
                        category: from_number(category),
                        amount: Money::from_milli(amount),
                        memo: String::new(),
                    })
                    .collect();
                list.insert(id, new.clone());
                Change::new(new)
            }
            Step::Replace {
                which,
                day: at,
                amount,
            } => {
                let before = pick(list, which)?;
                let mut after = before.clone();
                after.date = day(at);
                after.amount += Money::from_milli(amount);
                after.lines[0].amount += Money::from_milli(amount);
                after.deleted = None;
                list.insert(after.id, after.clone());
                Change::replace(before, after)
            }
            Step::Delete { which } => {
                let before = pick(list, which)?;
                let after = Transaction {
                    deleted: Some(before.date),
                    ..before.clone()
                };
                list.insert(after.id, after.clone());
                Change::replace(before, after)
            }
            Step::Remove { which } => {
                let before = pick(list, which)?;
                list.remove(&before.id);
                Change::remove(before)
            }
            Step::Assign {
                category,
                month: at,
                amount,
            } => budget.assignment(
                category,
                month("2026-10").plus(at),
                Money::from_milli(amount),
            )?,
        })
    }

    /// Everything but the suggestions, which are not taken back.
    fn facts(budget: &Budget) -> Snapshot {
        Snapshot {
            last_uses: vec![],
            ..budget.snapshot()
        }
    }

    proptest! {
        #[test]
        fn the_totals_are_those_worked_out_from_the_start(
            steps in prop::collection::vec(any_step(), 1..40),
        ) {
            let mut budget = set_up();
            let start = facts(&budget);
            let mut list = BTreeMap::new();
            let mut assigned = BTreeMap::new();
            let mut done = Vec::new();
            for step in steps {
                let Some(change) = take(step, &budget, &mut list) else { continue };
                if let Change::Assignment(delta) = &change {
                    let id = change.id();
                    match &delta.after {
                        Some(after) => assigned.insert(id, after.clone()),
                        None => assigned.remove(&id),
                    };
                }
                budget.apply(std::slice::from_ref(&change)).unwrap();
                done.push(change);
            }

            let live = || list.values().filter(|one| one.deleted.is_none());
            let truth = work_out(
                live().flat_map(|one| {
                    one.lines.iter().map(|line| (one.date.month(), line.category, line.amount))
                }),
                assigned.values().map(|one| (one.month, one.category, one.amount)),
            );
            for at in month("2026-09").through(month("2027-08")) {
                for category in FOOD..=FUN {
                    prop_assert_eq!(
                        budget.category_month(category, at),
                        truth.category(at, category)
                    );
                }
                prop_assert_eq!(budget.flow(at), truth.flows.get(&at).copied().unwrap_or_default());
                prop_assert_eq!(budget.ready_to_assign(at), truth.ready_to_assign(at));
                prop_assert_eq!(
                    budget.balance_at(CASH, at),
                    live().filter(|one| one.date.month() <= at).map(|one| one.amount).sum::<Money>()
                );
                prop_assert!(budget.identity(at).holds());
            }
            prop_assert_eq!(
                budget.needs_category().map(|one| one.id).collect::<Vec<_>>(),
                list.values().filter(|one| one.needs_category()).map(|one| one.id).collect::<Vec<_>>()
            );
            let cleared = live().filter(|one| one.cleared != Cleared::Uncleared);
            prop_assert_eq!(
                budget.balance(CASH).cleared,
                cleared.map(|one| one.amount).sum::<Money>()
            );

            // Written and read, it is the same budget.
            prop_assert_eq!(&Budget::from(budget.snapshot()), &budget);

            // Taken back in one go, nothing is left of any of it.
            let back: Vec<_> = done.into_iter().rev().map(Change::inverse).collect();
            budget.apply(&back).unwrap();
            prop_assert_eq!(facts(&budget), start);
        }
    }
}
