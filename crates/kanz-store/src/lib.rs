//! The SQLite file that holds the budget: its records, its kept totals and its change log. And
//! `queue.db` beside it, with what belongs to the machine ([`Machine`]).
//!
//! One [`Store`] writes. Readers have a connection of their own and take the [`Budget`] in memory,
//! which is replaced in one step when a write commits.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kanz_core::{Budget, Change, Entity, Id, Touched, Transaction};
use rusqlite::Connection;

use schema::Opening;
use step::step_in_the_commit;

mod check;
mod conflicts;
mod connections;
mod error;
mod formats;
pub mod log;
mod machine;
mod numbers;
mod offline;
mod queue;
mod readable;
mod records;
mod room;
#[cfg(debug_assertions)]
mod rules;
mod schema;
mod sending;
mod step;
mod touches;
mod undo;
mod whole;

pub use check::Report;
pub use conflicts::{MadeOn, Uses};
pub use connections::{
    AdminEntry, Connected, admin_log, connections, device_hashes, find_connection, is_connected,
};
pub use error::{Result, StoreError, twice};
pub use formats::{Asks, Told};
pub use log::{
    Act, Application, ApplicationHead, ApplicationKind, Area, Asked, ChangeHead, Entry, Keyed,
    Made, first_stamp,
};
pub use machine::{
    BUDGET_FILE, Follows, Here, Last, MACHINE_FILE, Machine, MainServer, OldMain, Replacement,
    Standing, coming_file, is_there, new_file, open_here, open_to_replace, remove_whole,
    take_the_place,
};
pub use numbers::{Given, Kept, Numbered, Numbers, REAL_NUMBERS_END, Real};
pub use offline::{OFFLINE_FILE, last_whole, leave_offline, offline_file};
pub use queue::{Did, QueueRow, Queued, RowState, Waiting, Why, row_beside};
pub use readable::{Written, can_be_read, written};
pub use records::{TRANSACTION, read_transactions, transaction};
pub use room::has_room;
#[cfg(debug_assertions)]
pub use rules::{Rule, is_left_out, leave_out};
pub use schema::{
    FILE_VERSION, WITH_IDENTITY, copy_before_format, copy_before_migration, file_version,
    open_reader,
};
pub use sending::{ToSend, sending_file, to_send};
#[cfg(debug_assertions)]
pub use step::at_each_step;
pub use step::{
    Hears, STEPS, STEPS_OF_A_CHANGE, STEPS_OF_A_CHOICE, STEPS_OF_A_COPY, STEPS_OF_A_LOSS,
    STEPS_OF_A_PROMOTION, STEPS_OF_AN_END, STEPS_OFFLINE, step,
};
pub use touches::{Does, Subject, Touch, guessed, in_the_numbers_of};
pub use undo::{How, Outcome};
pub use whole::{Accepted, Logged, LoggedChange, LoggedRow, whole_after};

pub struct Store {
    connection: Connection,
    path: PathBuf,
    identity: String,
    replaced: i64,
    budget: Arc<Budget>,
    next_id: Id,
    /// The number the next change gets. SQLite gives it the one after the highest without it.
    next_change: Option<Id>,
    /// What the next change gets before new ones.
    kept: Kept,
}

/// What [`Store::attempt`] goes back to when it is dropped before it is kept, after a panic too.
struct Attempt<'a> {
    store: &'a mut Store,
    before: (Arc<Budget>, Id, Option<Id>, Kept),
    stays: bool,
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if self.stays {
            return;
        }
        // It fails when SQLite went back by itself, as on a full disk, and nothing is left to do.
        let _ = (self.store.connection).execute_batch("ROLLBACK TO attempt; RELEASE attempt");
        let (budget, next_id, next_change, kept) = &mut self.before;
        self.store.budget = Arc::clone(budget);
        self.store.kept = std::mem::take(kept);
        // The numbers of an `offline.db` are noted elsewhere before anything has them, so they are used up
        // (R20 in `docs/architecture/sync.md`).
        if next_change.is_none() {
            self.store.next_id = *next_id;
            self.store.next_change = None;
        }
    }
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
    /// Opens a budget file by itself, makes it when there is none, and brings it to the current
    /// version. **Not for the budget of this machine**, which [`open_here`] opens: what a file of
    /// 0.2.0 has of its machine is gone after this.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(
            path,
            Opening {
                back_up: true,
                identity: None,
            },
        )
    }

    /// Opens a file that was just copied from another. It needs no backup beside it when it is of an
    /// earlier version. `identity` is what it gets when it is older than identities.
    pub fn open_copy(path: &Path, identity: Option<&str>) -> Result<Self> {
        step("kanz.new.db is copied");
        Self::open_with(
            path,
            Opening {
                back_up: false,
                identity,
            },
        )
    }

    pub(crate) fn open_with(path: &Path, opening: Opening<'_>) -> Result<Self> {
        let connection = schema::open_writer(path, opening)?;
        let (identity, replaced) =
            connection.query_row("SELECT identity, replaced FROM budget", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        let budget = Arc::new(Budget::from(records::load(&connection)?));
        let next_id = connection.query_row(
            "SELECT 1 + max(coalesce((SELECT max(record_id) FROM application_rows
                 WHERE entity = 'transaction'), 0),
                 coalesce((SELECT max(record_id) FROM application_rows
                 WHERE entity = 'category'), 0),
                 coalesce((SELECT max(record_id) FROM application_rows
                 WHERE entity = 'group'), 0),
                 coalesce((SELECT max(record_id) FROM application_rows
                 WHERE entity = 'account'), 0))",
            [],
            |row| row.get(0),
        )?;
        schema::keep_the_log(&connection, false)?;
        schema::empty_the_log(&connection, path)?;
        Ok(Self {
            connection,
            path: path.to_owned(),
            identity,
            replaced,
            budget,
            next_id,
            next_change: None,
            kept: Kept::default(),
        })
    }

    /// An empty budget that is in no file, for a machine that waits for its own.
    pub fn nowhere() -> Result<Self> {
        Ok(Self {
            connection: Connection::open_in_memory()?,
            path: PathBuf::new(),
            identity: String::new(),
            replaced: 0,
            budget: Arc::default(),
            next_id: 1,
            next_change: None,
            kept: Kept::default(),
        })
    }

    /// The last version and its stamp. Nothing for a budget that was not started.
    pub fn last(&self) -> Result<Option<Last>> {
        let version = self.budget.version;
        let origin = log::origin(&self.connection, version)?;
        Ok(origin.map(|origin| Last {
            version,
            stamp: origin.stamp,
        }))
    }

    /// Whether the history here has this version with this stamp, and so all that came before it.
    pub fn has(&self, last: &Last) -> Result<bool> {
        let origin = log::origin(&self.connection, last.version)?;
        Ok(origin.is_some_and(|origin| origin.stamp == last.stamp))
    }

    /// Which budget this is. A copy of the file has the same.
    pub fn identity(&self) -> &str {
        &self.identity
    }

    /// How many times the main server of this budget was replaced.
    pub fn replaced(&self) -> i64 {
        self.replaced
    }

    pub fn set_replaced(&mut self, replaced: i64) -> Result<()> {
        self.connection
            .execute("UPDATE budget SET replaced = ?1", [replaced])?;
        self.replaced = replaced;
        Ok(())
    }

    /// Takes the numbers of the connected apps out of the change log, for a file that comes to
    /// another machine.
    pub fn forget_connections(&self) -> Result<()> {
        machine::forget_connections(&self.connection)
    }

    /// Whether a number in it is a temporary one of a copy (R20).
    pub fn has_temporary_numbers(&self) -> Result<bool> {
        // An assigned amount has no number of its own: its category is among these.
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM changes WHERE id > ?1)
                 OR EXISTS (SELECT 1 FROM applications WHERE version > ?1)
                 OR EXISTS (SELECT 1 FROM application_rows
                     WHERE entity IN ('account', 'group', 'category', 'transaction')
                     AND record_id > ?1)",
            [REAL_NUMBERS_END],
            |row| row.get(0),
        )?)
    }

    /// Leaves the file alone, with nothing beside it, and closes it.
    pub fn close(mut self) -> Result<()> {
        let is_the_budget = self
            .path
            .file_name()
            .is_some_and(|name| name == BUDGET_FILE);
        step_in_the_commit(
            &mut self.connection,
            is_the_budget.then_some("in the middle of closing the budget"),
        )?;
        self.connection
            .pragma_update_and_check(None, "journal_mode", "delete", |_| Ok(()))?;
        self.connection
            .close()
            .map_err(|(_, error)| StoreError::from(error))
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

    /// Writes several changes in one transaction: all of them, or none when `run` fails. Without
    /// `keep` none is written either, for a dry run. No reader sees one before this returns.
    ///
    /// An `offline.db` does not get the numbers back that were given meanwhile: see
    /// [`Self::given_until`].
    pub fn attempt<T, E>(
        &mut self,
        keep: bool,
        run: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<Result<T, E>> {
        let before = (
            self.budget(),
            self.next_id,
            self.next_change,
            self.kept.clone(),
        );
        self.connection.execute_batch("SAVEPOINT attempt")?;
        let mut attempt = Attempt {
            store: self,
            before,
            stays: false,
        };
        let done = run(attempt.store);
        if keep && done.is_ok() {
            (attempt.store.connection).execute_batch("RELEASE attempt")?;
            attempt.stays = true;
        }
        Ok(done)
    }

    /// Refuses changes to a record that was changed after `based_on`, up to the version `until`.
    pub fn unchanged_since(&self, changes: &[Change], based_on: u64, until: u64) -> Result<()> {
        let since = log::touched_between(&self.connection, changes, based_on, until)?;
        if since.is_empty() {
            Ok(())
        } else {
            Err(StoreError::Stale(since))
        }
    }

    /// Writes one change: every record or none, with the totals and the log.
    ///
    /// `based_on` is the version the caller had seen. The write is refused when a record it touches
    /// has changed since.
    pub fn commit(
        &mut self,
        entry: &Entry,
        act: &Act,
        changes: Vec<Change>,
        based_on: Option<u64>,
    ) -> Result<Applied> {
        let changes: Vec<_> = changes
            .into_iter()
            .filter(|one| !one.changes_nothing())
            .collect();
        if let Some(based_on) = based_on {
            self.unchanged_since(&changes, based_on, u64::MAX)?;
        }
        self.expect(&changes, &Pending::new())?;
        let mut budget = Budget::clone(&self.budget);
        let version = budget.version + 1;
        let touched = budget.apply(&changes)?;
        budget.version = version;

        let sql = self.connection.savepoint()?;
        let number = self.kept.change.or(self.next_change);
        let change = log::write_entry(&sql, entry, act, version, number)?;
        log::write_application(&sql, version, change, ApplicationKind::Do, act, &changes)?;
        write_all(&sql, &budget, &changes, &touched)?;
        sql.commit()?;

        self.take(Arc::new(budget), &changes);
        self.next_change = self.next_change.map(|next| next.max(change + 1));
        self.kept = Kept::default();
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
        let new = changes.iter().filter(|change| change.makes_a_record());
        let highest = new.map(Change::id).max().unwrap_or(0);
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
}

/// Copies a budget file, whole and consistent, while it is in use. Only its owner can read the copy.
pub fn copy_file(path: &Path, to: &Path) -> Result<()> {
    schema::copy_whole(&open_reader(path)?, to)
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
