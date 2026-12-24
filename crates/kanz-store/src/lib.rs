//! The SQLite file that holds the budget: its records, its kept totals and its change log.
//!
//! One [`Store`] writes. Readers have a connection of their own and take the [`Budget`] in memory,
//! which is replaced in one step when a write commits.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kanz_core::{Budget, Change, Entity, Id, Touched, Transaction};
use rusqlite::Connection;

mod check;
mod error;
mod log;
mod records;
mod schema;
mod undo;

pub use check::Report;
pub use error::{Result, StoreError};
pub use log::{Application, ApplicationKind, Area, ChangeHead, Entry};
pub use records::{TRANSACTION, read_transactions, transaction};
pub use schema::{FILE_VERSION, copy_before_migration, file_version, open_reader};
pub use undo::How;

pub struct Store {
    connection: Connection,
    path: PathBuf,
    budget: Arc<Budget>,
    next_id: Id,
}

/// A change that was applied, undone or redone.
#[derive(Clone, Debug)]
pub struct Applied {
    pub change: Id,
    pub kind: ApplicationKind,
    pub version: u64,
    /// What it did to each record, for the clients that follow.
    pub changes: Vec<Change>,
    /// The budget after it.
    pub budget: Arc<Budget>,
}

/// The transactions a check or an undo has changed and not written yet, over those in the file.
pub(crate) type Pending = BTreeMap<Id, Option<Transaction>>;

impl Store {
    /// Opens the budget file, makes it when there is none, and brings it to the current version.
    pub fn open(path: &Path) -> Result<Self> {
        let connection = schema::open_writer(path)?;
        let budget = Arc::new(Budget::from(records::load(&connection)?));
        let next_id = connection.query_row(
            "SELECT 1 + max(coalesce((SELECT max(record_id) FROM application_rows
                 WHERE entity = 'transaction'), 0),
                 coalesce((SELECT max(record_id) FROM application_rows
                 WHERE entity = 'payee'), 0),
                 coalesce((SELECT max(record_id) FROM application_rows
                 WHERE entity = 'category'), 0),
                 coalesce((SELECT max(record_id) FROM application_rows
                 WHERE entity = 'group'), 0),
                 coalesce((SELECT max(record_id) FROM application_rows
                 WHERE entity = 'account'), 0))",
            [],
            |row| row.get(0),
        )?;
        Ok(Self {
            connection,
            path: path.to_owned(),
            budget,
            next_id,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The budget as it is now. It does not change under whoever holds it.
    pub fn budget(&self) -> Arc<Budget> {
        Arc::clone(&self.budget)
    }

    /// The number the next record gets, and those after it.
    pub fn next_id(&self) -> Id {
        self.next_id
    }

    /// The connection, for reads that must see what was just written.
    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    /// The budget as these changes would leave it. Nothing is written.
    pub fn preview(&self, changes: &[Change]) -> Result<Budget> {
        self.expect(changes, &Pending::new())?;
        let mut budget = Budget::clone(&self.budget);
        budget.apply(changes)?;
        Ok(budget)
    }

    /// Writes one change: every record or none, with the totals and the log.
    ///
    /// `based_on` is the version the caller had seen. The write is refused when a record it touches
    /// has changed since.
    pub fn commit(
        &mut self,
        entry: &Entry,
        changes: Vec<Change>,
        based_on: Option<u64>,
    ) -> Result<Applied> {
        let changes: Vec<_> = changes
            .into_iter()
            .filter(|one| !one.changes_nothing())
            .collect();
        if let Some(based_on) = based_on {
            let since = log::touched_since(&self.connection, &changes, based_on)?;
            if !since.is_empty() {
                return Err(StoreError::Stale(since));
            }
        }
        self.expect(&changes, &Pending::new())?;
        let mut budget = Budget::clone(&self.budget);
        let version = budget.version + 1;
        let touched = budget.apply(&changes)?;
        budget.version = version;

        let sql = self.connection.transaction()?;
        let change = log::write_entry(&sql, entry, version)?;
        log::write_application(
            &sql,
            version,
            change,
            ApplicationKind::Do,
            entry.at,
            &changes,
        )?;
        write_all(&sql, &budget, &changes, &touched)?;
        sql.commit()?;

        self.take(Arc::new(budget), &changes);
        let budget = self.budget();
        Ok(Applied {
            change,
            kind: ApplicationKind::Do,
            version,
            changes,
            budget,
        })
    }

    /// Makes a budget that was written the current one.
    fn take(&mut self, budget: Arc<Budget>, changes: &[Change]) {
        self.budget = budget;
        let own_number = |change: &&Change| {
            matches!(
                change.entity(),
                Entity::Account
                    | Entity::Group
                    | Entity::Category
                    | Entity::Payee
                    | Entity::Transaction
            )
        };
        let highest = changes
            .iter()
            .filter(own_number)
            .map(Change::id)
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(highest + 1);
    }

    /// Checks that the transactions are in the file as the changes found them. The budget in memory
    /// checks every other record itself.
    fn expect(&self, changes: &[Change], pending: &Pending) -> Result<()> {
        let mut seen = pending.clone();
        for change in changes {
            if let Change::Transaction(delta) = change {
                let id = change.id();
                let now = match seen.get(&id) {
                    Some(transaction) => transaction.clone(),
                    None => transaction(&self.connection, id)?,
                };
                if now != delta.before {
                    return Err(kanz_core::Broken::Moved(Entity::Transaction, id).into());
                }
                seen.insert(id, delta.after.clone());
            }
        }
        Ok(())
    }

    /// A change that was made with this key, for a write that is sent again. With it, what the
    /// write asked.
    pub fn by_key(&self, key: &str) -> Result<Option<(ChangeHead, String)>> {
        log::by_key(&self.connection, key)
    }

    /// Copies the file, whole and consistent, while it is in use.
    pub fn copy_to(&self, path: &Path) -> Result<()> {
        self.connection
            .execute("VACUUM INTO ?1", [path.to_string_lossy()])?;
        Ok(())
    }
}

fn write_all(
    sql: &Connection,
    budget: &Budget,
    changes: &[Change],
    touched: &Touched,
) -> Result<()> {
    for change in changes {
        records::write(sql, change)?;
    }
    records::write_totals(sql, budget, touched)
}
