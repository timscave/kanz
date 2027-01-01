//! The SQLite file that holds the budget: its records, its kept totals and its change log. And
//! `queue.db` beside it, with what belongs to the machine ([`Machine`]).
//!
//! One [`Store`] writes. Readers have a connection of their own and take the [`Budget`] in memory,
//! which is replaced in one step when a write commits.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use kanz_core::{Budget, Change, Entity, Id, Touched, Transaction};
use rusqlite::Connection;

use schema::Opening;
use step::step_in_the_commit;
use together::Together;

mod apart;
mod check;
mod conflicts;
mod connections;
mod error;
mod formats;
pub mod log;
mod machine;
mod numbers;
mod offline;
mod place;
mod queue;
mod readable;
mod records;
mod room;
#[cfg(debug_assertions)]
mod rules;
mod schema;
mod sending;
mod step;
mod together;
mod touches;
mod undo;
mod whole;

pub use apart::{AsQueued, Inputs, Of, OnlyHere, Renumbered};
pub use check::Report;
pub use conflicts::{MadeOn, Uses};
pub use connections::{
    AdminEntry, Connected, admin_log, connections, device_hashes, find_connection, is_connected,
};
pub use error::{NeededBy, Result, StoreError, twice};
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
pub use place::{Found, Place};
use place::{Log, Says, What};
pub use queue::{Did, QueueRow, Queued, RowState, Waiting, Why, row_beside};
pub use readable::can_be_read;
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
    Hears, STEPS, STEPS_OF_A_CHANGE, STEPS_OF_A_CHOICE, STEPS_OF_A_COMMIT, STEPS_OF_A_COPY,
    STEPS_OF_A_LOOK, STEPS_OF_A_LOSS, STEPS_OF_A_PROMOTION, STEPS_OF_AN_END, STEPS_OFFLINE, step,
};
pub use touches::{Does, Subject, Touch, guessed, in_the_numbers_of};
pub use undo::{How, Outcome};
pub use whole::{Accepted, Logged, LoggedChange, LoggedRow, whole_after};

pub struct Store {
    connection: Connection,
    path: PathBuf,
    place: Arc<Place>,
    identity: String,
    replaced: i64,
    budget: Arc<Budget>,
    next_id: Id,
    /// The number the next change gets. SQLite gives it the one after the highest without it.
    next_change: Option<Id>,
    /// What the next change gets before new ones.
    kept: Kept,
}

/// What was kept of a budget that was open while something happened to its file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptBudget {
    /// All of it is in this file.
    pub whole: Option<PathBuf>,
    /// The log that was beside the file. It may have changes that are in no other file.
    pub log: Option<PathBuf>,
}

/// What [`Store::attempt`] goes back to when it is dropped before it is kept, after a panic too.
struct Attempt<'a> {
    store: &'a mut Store,
    before: (Arc<Budget>, Id, Option<Id>, Kept),
    is_outermost: bool,
    stays: bool,
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if self.stays {
            return;
        }
        together::go_back(&self.store.connection, self.is_outermost);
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
        let mut connection = schema::open_writer(path, opening)?;
        let place = Arc::new(Place::of(path));
        place.watches(&mut connection)?;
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
        if let Some(emptied) = place.puts_in(
            || schema::empty_the_log(&connection, path),
            |_| place.has_an_empty_log(),
        ) {
            emptied?;
        }
        place.has_its_log();
        Ok(Self {
            connection,
            path: path.to_owned(),
            place,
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
            place: Arc::new(Place::of(Path::new(""))),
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

    /// Whether the file is still the one that was opened.
    pub fn place(&self) -> &Arc<Place> {
        &self.place
    }

    /// Leaves the file alone, with nothing beside it, and closes it.
    pub fn close(mut self) -> Result<()> {
        for _ in 0..3 {
            if self.leave(&since_1970())?.is_some() {
                return Ok(());
            }
            // Its place says after this whether the file is still the one that was closed.
            let place = Arc::clone(&self.place);
            if let Some(closed) = place.puts_in(|| self.closes(), Result::is_ok) {
                return closed;
            }
        }
        Err(place::still_in_use())
    }

    fn closes(&mut self) -> Result<()> {
        let is_the_budget = self
            .path
            .file_name()
            .is_some_and(|name| name == BUDGET_FILE);
        Place::watches_no_more(&mut self.connection)?;
        step_in_the_commit(
            &mut self.connection,
            is_the_budget.then_some("in the middle of closing the budget"),
        )?;
        self.connection
            .pragma_update_and_check(None, "journal_mode", "delete", |_| Ok(()))?;
        std::mem::replace(&mut self.connection, Connection::open_in_memory()?)
            .close()
            .map_err(|(_, error)| StoreError::from(error))
    }

    /// Lets go of a file that has another budget by now, or none. Nothing is written there any more, and a log
    /// that does not belong to the file goes away from it: see `Place::settles_the_log`.
    ///
    /// When the file has lost its name, what is open is all there is of it. It goes into `backups/`, and
    /// that is what comes back.
    ///
    /// Nothing when the file has this very budget, also when somebody touched it or wrote the same into it.
    /// The budget goes on then. When this fails it stays open, and can be asked again.
    pub fn leave(&mut self, when: &str) -> Result<Option<KeptBudget>> {
        let found = self.place.look();
        if found != Found::AsLeft {
            schema::keep_the_log(&self.connection, true)?;
        }
        let (what, whole) = match found {
            Found::AsLeft => return Ok(None),
            Found::Written if self.place.has_lost_its_log() => {
                let whole = self.place.at_rest(|| self.keeps_without_its_log(when));
                (What::Other, whole.map(|(whole, _)| whole))
            }
            Found::Written => match self.goes_on() {
                Ok(true) => return Ok(None),
                Ok(false) => (What::Other, Ok(None)),
                Err(error) => (What::Unknown, Err(error)),
            },
            Found::Gone | Found::Another => {
                // Somebody may have written over it before that. Then this is no copy of the budget, and stays
                // where it is all the same: that file is nowhere else now.
                let whole = self.keeps_what_is_open(when).and_then(|kept| {
                    let is_whole = kept
                        .as_ref()
                        .map(|kept| self.is_whole_in(kept))
                        .transpose()?;
                    Ok(kept.filter(|_| is_whole == Some(true)))
                });
                let what = match &whole {
                    _ if self.place.is_where_it_was() => What::Same,
                    Ok(Some(_)) => What::OtherAndKept,
                    Ok(None) | Err(_) => What::Other,
                };
                (what, whole)
            }
        };
        let log = self.place.whose_log();
        let to = || machine::free_for_a_log(&self.path, when);
        let moved = self.place.settles_the_log(what, log, to);
        // A log that could not be moved is still beside the file, and whoever asks is told so.
        let is_at = match &moved {
            Ok(moved) => moved.clone(),
            Err(_) => Some(self.place.log()),
        };
        let whole = match (whole, is_at.clone()) {
            (Err(error), Some(log)) => return Err(StoreError::NotKept(Box::new(error), log)),
            (whole, _) => whole?,
        };
        if whole.is_none() {
            moved?;
        }
        // The file may only have another name now. Then it is whole there.
        if whole.is_some() && log == Log::Ours {
            let _ = schema::move_the_log(&self.connection);
        }
        self.has_let_go();
        Ok(Some(KeptBudget { whole, log: is_at }))
    }

    /// Nothing that happens to the file concerns this one any more.
    fn has_let_go(&mut self) {
        self.place = Arc::new(Place::of(Path::new("")));
    }

    /// Keeps what can still be read from here. Nothing when that adds up to no budget, since somebody wrote other
    /// pages into the file.
    fn keeps_what_is_open(&self, when: &str) -> Result<Option<PathBuf>> {
        // What was mapped may not be there any more, and to read it would end the program.
        self.connection.pragma_update(None, "mmap_size", 0)?;
        match machine::keep_open(&self.connection, &self.path, when) {
            Err(error) if error.is_damage() => Ok(None),
            kept => kept.map(Some),
        }
    }

    /// Keeps all of a budget whose log was removed, when it can still be read from here.
    fn keeps_without_its_log(&self, when: &str) -> Result<Option<PathBuf>> {
        let Some(whole) = self.keeps_what_is_open(when)? else {
            return Ok(None);
        };
        if self.is_whole_in(&whole)? {
            return Ok(Some(whole));
        }
        // It is the file that is there now.
        machine::remove(&whole)?;
        Ok(None)
    }

    /// Opens the file again when it has this very budget, as a start does it. What the connection from before
    /// remembers may be of a file with other pages.
    fn goes_on(&mut self) -> Result<bool> {
        let (is_the_same, now) = self.place.at_rest(|| self.is_in_the_file())?;
        if !is_the_same {
            return Ok(false);
        }
        let connection = self.place.opens_again(now, || {
            let mut connection = schema::open_writer(&self.path, Opening::default())?;
            schema::keep_the_log(&connection, false)?;
            // The log is of the pages from before too.
            schema::move_the_log(&connection)?;
            match self.place.whose_log() {
                Log::Empty => {}
                _ => return Err(place::still_in_use()),
            }
            self.place.watches(&mut connection)?;
            Ok(connection)
        })?;
        let mut before = std::mem::replace(&mut self.connection, connection);
        // It is not the last one, so it writes nothing as it closes.
        Place::watches_no_more(&mut before)?;
        Ok(true)
    }

    /// Goes on with an `offline.db` that somebody wrote to, when it still has this very budget.
    pub fn goes_on_as_it_is(&self) -> Result<bool> {
        // `check` is for `kanz.db`: here the versions of what waits are far behind the others.
        let is_it =
            || Ok(self.has_the_same_facts(&self.path)?.is_some() && can_be_read(&self.path)?);
        let (is_the_same, now) = self.place.at_rest(is_it)?;
        if is_the_same {
            self.place.takes(now);
        }
        Ok(is_the_same)
    }

    /// Whether the file, with the log beside it, has this very budget and adds up: that is what the next
    /// start finds. An error says nothing of what is in it. It changes neither of the two.
    fn is_in_the_file(&self) -> Result<bool> {
        // Kanz has no `-journal` while a budget is open. With another log it is another budget, and SQLite
        // would take that one for the log it knows.
        if schema::has_a_journal(&self.path)
            || matches!(self.place.whose_log(), Log::Others | Log::Broken)
        {
            return Ok(false);
        }
        self.place.holds_the_log(|| {
            Ok(!self.is_an_older_one()?
                && self.is_whole_in(&self.path)?
                && schema::takes_a_log(&self.path)?)
        })
    }

    /// Whether somebody put an older file of this budget there. The log here has what that one lacks, so the
    /// two together can be the very budget that is open, and still somebody wants the older one.
    ///
    /// **It is older only when it lacks something that was put into the file here before, and is a whole budget by
    /// itself.** Another program can put a part of the log into the file, and then what is read of it alone says
    /// little. What the file and the log are together decides about each other one.
    fn is_an_older_one(&self) -> Result<bool> {
        let tried = || {
            let alone = Says::alone(&self.path)?;
            // From memory: what this connection reads may be of the other file already.
            if self.has_all(&alone) || !self.place.is_before_what_was_left(&alone) {
                return Ok(false);
            }
            let mut there = Self::nowhere()?;
            there.connection = schema::open_alone(&self.path)?;
            there.budget = Arc::new(Budget::from(records::load(&there.connection)?));
            Ok(there.check()?.problems.is_empty())
        };
        match twice(tried) {
            Err(error) if error.is_damage() => Ok(false),
            tried => tried,
        }
    }

    fn has_all(&self, alone: &Says) -> bool {
        alone.identity == self.identity
            && alone.replaced == self.replaced
            && alone.version() == self.budget.version
    }

    /// Puts the last changes into the file, when nobody asks for anything. A write does so only when the log is
    /// long, since that would make it slower.
    ///
    /// Answers whether all of it is in the file since just now. [`Self::begins_the_log`] is due then.
    pub fn puts_the_log_in(&self) -> bool {
        self.place.puts_in_what_waits(&self.connection)
    }

    /// Begins the log anew after all of it was put into the file. The next change would have to do that, and SQLite
    /// waits for the disk once more for it: what is left of the old log may never be read after a power cut. So
    /// this is one commit that changes nothing, and only its beginning is waited for.
    pub fn begins_the_log(&self) -> Result<()> {
        if !self.place.is_all_in_the_file() {
            // Somebody saved something since.
            return Ok(());
        }
        let waits = |how| self.connection.pragma_update(None, "synchronous", how);
        waits("normal")?;
        let version = schema::file_version(&self.connection)?;
        let version = i64::try_from(version).unwrap_or(i64::MAX);
        let begun = (self.connection).pragma_update(None, "user_version", version);
        // Whatever came of it, each change is waited for from here on.
        waits("full")?;
        begun?;
        self.place.has_nothing_to_put_in();
        Ok(())
    }

    /// Whether a file has this very budget and adds up. It is read by a connection of its own: what this one
    /// remembers says nothing of it.
    fn is_whole_in(&self, path: &Path) -> Result<bool> {
        match twice(|| self.says_the_same(path)) {
            Err(error) if error.is_damage() => Ok(false),
            said => said,
        }
    }

    fn says_the_same(&self, path: &Path) -> Result<bool> {
        match self.has_the_same_facts(path)? {
            Some(there) => Ok(there.check()?.problems.is_empty()),
            None => Ok(false),
        }
    }

    /// The budget in a file, when it is this one.
    fn has_the_same_facts(&self, path: &Path) -> Result<Option<Self>> {
        let mut there = Self::nowhere()?;
        there.connection = schema::open_to_compare(path)?;
        let is_of_this = "SELECT identity = ?1 AND replaced = ?2 FROM budget";
        let is_of_this =
            there
                .connection
                .query_row(is_of_this, (&self.identity, self.replaced), |row| {
                    row.get(0)
                })?;
        there.budget = Arc::new(Budget::from(records::load(&there.connection)?));
        let mut differ = check::differences(&there.budget, &self.budget);
        let is_the_same = is_of_this
            && schema::file_version(&there.connection)? == FILE_VERSION
            && differ.next().is_none();
        drop(differ);
        Ok(is_the_same.then_some(there))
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
        let mut attempt = Attempt {
            is_outermost: together::begin(&self.connection)?,
            store: self,
            before,
            stays: false,
        };
        let done = run(attempt.store);
        if keep && done.is_ok() {
            together::keep(&attempt.store.connection)?;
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

        let sql = Together::begin(&self.connection)?;
        let number = self.kept.change.or(self.next_change);
        let change = log::write_entry(&sql, entry, act, version, number)?;
        log::write_application(&sql, version, change, ApplicationKind::Do, act, &changes)?;
        write_all(&sql, &budget, &changes, &touched)?;
        sql.keep()?;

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

impl Drop for Store {
    /// SQLite would put its log into the file as it closes, whosever it is.
    fn drop(&mut self) {
        // Nothing of an `offline.db` is kept, and its log stays beside it until both are removed.
        if self.path.file_name() != Some(OFFLINE_FILE.as_ref()) {
            let _ = self.leave(&since_1970());
        }
    }
}

/// A name for what is kept, where nobody says what day it is.
fn since_1970() -> String {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
        .to_string()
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
