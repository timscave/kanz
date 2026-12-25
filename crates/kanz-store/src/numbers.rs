//! The numbers a budget gives to what is made in it, and where the temporary ones begin (R20 in
//! `docs/architecture/sync.md`).

use std::sync::Arc;

use kanz_core::Id;

use crate::{Result, Store};

/// No real number is above this one. What a copy makes while its main server is away has temporary
/// ones, from three ranges.
pub const REAL_NUMBERS_END: Id = 4_000_000_000_000;

/// The number the next of each kind gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numbers {
    /// For an account, a group, a category or a transaction.
    pub record: Id,
    pub change: Id,
    pub version: u64,
}

impl Numbers {
    /// The first temporary ones. Each kind has a range of its own, so that no number can be taken
    /// for one of another kind.
    pub const TEMPORARY: Self = Self {
        record: 4_000_000_000_001,
        change: 5_000_000_000_001,
        version: 6_000_000_000_001,
    };
}

impl Store {
    /// The numbers the next ones get.
    pub fn next_numbers(&self) -> Result<Numbers> {
        let change = match self.next_change {
            Some(next) => next,
            None => self.connection.query_row(
                "SELECT coalesce(max(id), 0) + 1 FROM changes",
                [],
                |row| row.get(0),
            )?,
        };
        Ok(Numbers {
            record: self.next_id,
            change,
            version: self.budget.version + 1,
        })
    }

    /// Gives what is made from here on these numbers, for an `offline.db`.
    ///
    /// The budget takes the version for itself, and the first change the one after it. So its
    /// version is a temporary one before there is a change, and whoever follows it misses none.
    /// Versions only go up. The other two are taken as they are given, so that a change that is made
    /// again can get the numbers it had.
    pub fn number_from(&mut self, first: Numbers) {
        self.next_id = first.record;
        self.next_change = Some(first.change);
        if self.budget.version < first.version {
            Arc::make_mut(&mut self.budget).version = first.version;
        }
    }
}
