//! The transactions the page has at hand. The budget holds what they add up to, and few of them.

use std::cell::Cell;
use std::collections::BTreeMap;

use kanz_core::{Budget, Change, Id, Transaction};
use kanz_ops::{Code, Ledger, Problem, Which};

/// Transactions by number. Nothing in the place of one that is gone.
#[derive(Clone, Debug, Default)]
pub struct Known(BTreeMap<Id, Option<Transaction>>);

impl Known {
    /// The ones that need a category are the ones a budget keeps.
    pub fn of(budget: &Budget) -> Self {
        Self::from_iter(budget.needs_category().cloned())
    }

    pub fn learn(&mut self, changes: &[Change]) {
        for change in changes {
            if let Change::Transaction(delta) = change {
                self.0.insert(change.id(), delta.after.clone());
            }
        }
    }

    /// Whether a change starts from what is known.
    #[cfg(feature = "stand-in")]
    pub fn fits(&self, change: &Change) -> bool {
        match change {
            Change::Transaction(delta) => {
                self.0.get(&change.id()).cloned().flatten() == delta.before
            }
            _ => true,
        }
    }
}

impl FromIterator<Transaction> for Known {
    fn from_iter<T: IntoIterator<Item = Transaction>>(some: T) -> Self {
        Self(some.into_iter().map(|one| (one.id, Some(one))).collect())
    }
}

pub struct AtHand<'a> {
    known: &'a Known,
    /// What the writes that wait would do, over what is known.
    planned: &'a [Change],
    /// Whether these are all there are.
    whole: bool,
    /// Whether one was asked for that is not here. What was planned without it may be wrong.
    missed: Cell<bool>,
}

impl<'a> AtHand<'a> {
    pub fn some(known: &'a Known, planned: &'a [Change]) -> Self {
        Self {
            known,
            planned,
            whole: false,
            missed: Cell::new(false),
        }
    }

    #[cfg(feature = "stand-in")]
    pub fn all(known: &'a Known) -> Self {
        Self {
            whole: true,
            ..Self::some(known, &[])
        }
    }

    pub fn missed(&self) -> bool {
        self.missed.get()
    }

    fn find(&self, id: Id) -> Option<&Option<Transaction>> {
        let planned = self.planned.iter().rev().find_map(|change| match change {
            Change::Transaction(delta) if change.id() == id => Some(&delta.after),
            _ => None,
        });
        planned.or_else(|| self.known.0.get(&id))
    }
}

impl Ledger for AtHand<'_> {
    fn transaction(&self, id: Id) -> Result<Option<Transaction>, Problem> {
        match self.find(id) {
            Some(found) => Ok(found.clone()),
            None if self.whole => Ok(None),
            None => {
                self.missed.set(true);
                Err(Problem::new(
                    Code::Internal,
                    "The transaction is not at hand here.",
                ))
            }
        }
    }

    fn select(&self, which: Which) -> Result<Option<Vec<Transaction>>, Problem> {
        #[cfg(feature = "stand-in")]
        if self.whole {
            return Ok(Some(select(self.known, which)));
        }
        let _ = which;
        self.missed.set(true);
        Ok(None)
    }
}

/// The same as the server's store selects, newest first.
#[cfg(feature = "stand-in")]
fn select(known: &Known, which: Which) -> Vec<Transaction> {
    use kanz_core::{Cleared, Counts};
    let counts_in = |one: &Transaction, id| {
        let counts = Counts::Category(id);
        one.lines.iter().any(|line| line.category == counts)
    };
    let fits = |one: &&Transaction| match which {
        Which::ToReconcile(account) => {
            one.account == account && one.cleared == Cleared::Cleared && one.deleted.is_none()
        }
        Which::Naming(id) => {
            one.account == id
                || one.payee == Some(id)
                || one.transfer.is_some_and(|other| other.account == id)
                || counts_in(one, id)
        }
        Which::InCategory(id, month) => {
            counts_in(one, id) && one.date.month() == month && one.deleted.is_none()
        }
        Which::InAccount(account) => one.account == account && one.deleted.is_none(),
    };
    let mut found: Vec<_> = known.0.values().flatten().filter(fits).cloned().collect();
    found.sort_by_key(|one| std::cmp::Reverse((one.date, one.id)));
    found
}
