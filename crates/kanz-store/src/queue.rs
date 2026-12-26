//! The queue of a machine: what was changed here and what became of it at the main server (R12 to R31
//! in `docs/architecture/sync.md`). A row is on the disk when a function here returns.
//!
//! What is in a row is private, so none of it is in an error or a log.

use std::fmt;
use std::path::Path;

use kanz_core::{Date, Id};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};

use crate::conflicts::{MadeOn, let_go, made_with_what_is_aside};
use crate::log::{number, read_version};
use crate::numbers::{pair, write_given, write_next};
use crate::schema::open_reader;
use crate::step::step;
use crate::touches::{Touch, read_touches, write_touches};
use crate::{Given, MACHINE_FILE, Machine, Numbers, Result, StoreError};

/// What became of a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// It was never sent.
    Queued,
    /// It was sent at least once, and no answer is known.
    Sent,
    /// The main server has it, or it had nothing left to do there.
    Saved,
    /// It is set aside. A person has to choose.
    Conflict,
    /// A person chose the other side, or it came by way of another machine.
    Dropped,
}

impl RowState {
    pub fn word(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Sent => "sent",
            Self::Saved => "saved",
            Self::Conflict => "conflict",
            Self::Dropped => "dropped",
        }
    }

    fn read(word: &str) -> Option<Self> {
        let all = [
            Self::Queued,
            Self::Sent,
            Self::Saved,
            Self::Conflict,
            Self::Dropped,
        ];
        all.into_iter().find(|state| state.word() == word)
    }

    /// Whether it still has to get to the main server.
    pub fn waits(self) -> bool {
        matches!(self, Self::Queued | Self::Sent)
    }
}

/// Why a change was set aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Someone else changed what it replaces.
    Changed,
    /// The main server does not allow it.
    Refused,
    /// It was made on a main server that was replaced, or taken away by a backup.
    OnlyHere,
    /// It cannot be sent as it is.
    Unreadable,
    /// It has no reason of its own: it depends on another one that was set aside (R29).
    Waits,
}

impl Why {
    pub fn word(self) -> &'static str {
        match self {
            Self::Changed => "changed",
            Self::Refused => "refused",
            Self::OnlyHere => "only_here",
            Self::Unreadable => "unreadable",
            Self::Waits => "waits",
        }
    }

    fn read(word: &str) -> Option<Self> {
        let all = [
            Self::Changed,
            Self::Refused,
            Self::OnlyHere,
            Self::Unreadable,
            Self::Waits,
        ];
        all.into_iter().find(|why| why.word() == word)
    }
}

/// What a change did on the budget it was last compared with. It is worked out again each time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Did {
    /// The version of that budget.
    pub based_on: u64,
    /// In its own sentence.
    pub did: String,
    /// What it did to the balances, as JSON.
    pub effect: String,
    pub touches: Vec<Touch>,
}

/// A change that goes into the queue.
#[derive(Clone)]
pub struct Queued {
    /// `<name of the machine>/<key of the caller>` (R7).
    pub key: String,
    /// The data format of the input.
    pub format: i64,
    pub operation: String,
    /// The exact input, as JSON.
    pub input: String,
    /// What the caller sent.
    pub request: String,
    pub reason: Option<String>,
    pub made_at: i64,
    pub made_on: Date,
    pub door: String,
    pub connection: Option<Id>,
    pub did: Did,
}

/// A change of this machine, with what became of it.
#[derive(Clone)]
pub struct QueueRow {
    /// The number of a conflict.
    pub id: Id,
    pub key: String,
    pub format: i64,
    pub operation: String,
    /// Nothing once the change is in `kanz.db` or had nothing left to do.
    pub input: Option<String>,
    pub request: String,
    pub reason: Option<String>,
    pub made_at: i64,
    pub made_on: Date,
    pub door: String,
    pub did: Did,
    pub state: RowState,
    /// The version it has in `kanz.db`.
    pub version: Option<u64>,
    /// Why it was set aside. One that was dropped after that still says so.
    pub why: Option<Why>,
    /// The refusal of one that is set aside, as JSON.
    pub problem: Option<String>,
    /// Its place in the queue. It gets a new one when it goes to the end, and when it comes into the
    /// budget here again.
    pub position: i64,
    /// The place of whoever made it, or kept it last.
    pub(crate) seen: i64,
    /// The last place that was given while it was still in the budget here, once it was taken out of it. When
    /// that happens again it stays the first one, so something is asked once more at worst.
    pub(crate) until: Option<i64>,
    /// The rows whose changes went out of the budget as the history here was replaced, and that were in front of
    /// whoever made this one: the numbers of the first and of the last of each run of them.
    pub(crate) knew: Vec<(Id, Id)>,
    /// The changes that are set aside and that it depends on itself (R29).
    pub waits_for: Vec<Id>,
    /// The conflicts that a person dropped it with. Its own number is there when it was dropped by itself.
    pub dropped_with: Vec<Id>,
    /// When it was saved or dropped.
    pub(crate) ended: Option<i64>,
}

impl QueueRow {
    /// Whether nothing is wrong with it but that it depends on another one.
    pub fn only_waits(&self) -> bool {
        self.state == RowState::Conflict && self.why == Some(Why::Waits)
    }

    /// Whether the history of the budget was replaced since, so that no number in it means anything (R44).
    pub fn has_no_meaning(&self) -> bool {
        self.why == Some(Why::Unreadable) && self.problem.is_none()
    }

    /// Whether whoever made this one, or kept it last, had another change of this machine in front of them
    /// (R25). It is asked of one that is in the budget here, by its place there. What became of it otherwise
    /// says nothing about that.
    ///
    /// Where nobody noted it, as for some that only the budget file had before it was replaced, it is no, and
    /// a person sees more than they have to.
    pub fn was_made_with(&self, other: &Self) -> bool {
        let is_noted = self.seen > 0;
        let is_before = other.position < self.seen;
        let was_before =
            is_noted && other.id < self.id && other.until.is_some_and(|until| self.seen <= until);
        let knew = |(first, last): &(Id, Id)| (first..=last).contains(&&other.id);
        is_before || was_before || self.knew.iter().any(knew)
    }
}

/// What a change was asked to do is in no log and in no message, whoever prints one.
impl fmt::Debug for Queued {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Queued")
            .field("key", &self.key)
            .field("operation", &self.operation)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for QueueRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QueueRow")
            .field("id", &self.id)
            .field("key", &self.key)
            .field("operation", &self.operation)
            .field("state", &self.state)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

const ROW: &str =
    "SELECT id, key, format, operation, input, request, reason, made_at, made_on, door,
     based_on, did, effect, touches, state, version, problem, why, position, seen, until,
     waits_for, dropped_with, ended, knew FROM queue";

// Each has an index of its own in `0003_queue.sql` or `0004_conflicts.sql`, with the same condition.
const WAIT: &str = "WHERE state IN ('queued', 'sent') ORDER BY position";
/// What waits for another conflict is part of the choice there.
const HOW_MANY: &str = "SELECT (SELECT count(*) FROM queue WHERE state IN ('queued', 'sent')),
     (SELECT count(*) FROM queue WHERE state = 'conflict' AND waits_for = '[]')";
const WITHOUT_A_VERSION: &str = "SELECT key FROM queue WHERE version IS NULL ORDER BY position";
pub(crate) const ASIDE: &str = "WHERE state = 'conflict' ORDER BY position";
pub(crate) const DEPENDS: &str = "WHERE waits_for <> '[]' ORDER BY position";
/// What can still be made, whatever became of it until now.
pub(crate) const NOT_OVER: &str = "WHERE version IS NULL AND input IS NOT NULL ORDER BY position";

/// The place that the next change gets.
const NEXT: &str = "(SELECT coalesce(max(position), 0) + 1 FROM queue)";

fn read_row(row: &Row<'_>) -> rusqlite::Result<QueueRow> {
    // Never with what is in it.
    let unreadable = |index| {
        let what = "a change in the queue that cannot be read";
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, what.into())
    };
    let text = |index: usize| row.get::<_, String>(index);
    let ids = |index| -> rusqlite::Result<Vec<Id>> {
        serde_json::from_str(&text(index)?).map_err(|_| unreadable(index))
    };
    Ok(QueueRow {
        id: row.get(0)?,
        key: row.get(1)?,
        format: row.get(2)?,
        operation: row.get(3)?,
        input: row.get(4)?,
        request: row.get(5)?,
        reason: row.get(6)?,
        made_at: row.get(7)?,
        made_on: text(8)?.parse().map_err(|_| unreadable(8))?,
        door: row.get(9)?,
        did: Did {
            based_on: read_version(row, 10)?,
            did: row.get(11)?,
            effect: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
            touches: read_touches(&text(13)?).ok_or_else(|| unreadable(13))?,
        },
        state: RowState::read(&text(14)?).ok_or_else(|| unreadable(14))?,
        version: row
            .get::<_, Option<i64>>(15)?
            .map(|_| read_version(row, 15))
            .transpose()?,
        problem: row.get(16)?,
        why: match row.get::<_, Option<String>>(17)? {
            Some(why) => Some(Why::read(&why).ok_or_else(|| unreadable(17))?),
            None => None,
        },
        position: row.get(18)?,
        seen: row.get(19)?,
        until: row.get(20)?,
        waits_for: ids(21)?,
        dropped_with: ids(22)?,
        ended: row.get(23)?,
        knew: match row.get::<_, Option<String>>(24)? {
            Some(knew) => serde_json::from_str(&knew).map_err(|_| unreadable(24))?,
            None => Vec::new(),
        },
    })
}

/// The rows that `rest` finds.
pub(crate) fn read_rows(
    sql: &Connection,
    rest: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<QueueRow>> {
    Ok(sql
        .prepare_cached(&format!("{ROW} {rest}"))?
        .query_map(params, read_row)?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn read_one(
    sql: &Connection,
    rest: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Option<QueueRow>> {
    Ok(sql
        .prepare_cached(&format!("{ROW} {rest}"))?
        .query_row(params, read_row)
        .optional()?)
}

/// A row of the queue beside the budget file at `budget`, for whoever cannot get to that budget. What
/// [`Machine`] knows and has not written yet is not in it: such a row is `sent`.
pub fn row_beside(budget: &Path, id: Id) -> Result<Option<QueueRow>> {
    let sql = open_reader(&budget.with_file_name(MACHINE_FILE))?;
    read_one(&sql, "WHERE id = ?1", &[&id])
}

/// How many changes wait here, and how many of them a person has to choose about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    pub queued: u32,
    pub conflicts: u32,
}

/// Writes a new row at the end of the queue.
fn insert(sql: &Connection, change: &Queued, state: RowState) -> Result<Id> {
    sql.prepare_cached(&format!(
        "INSERT INTO queue (position, seen, key, format, operation, input, request, reason, made_at,
             made_on, door, connection_id, based_on, did, effect, touches, state)
         VALUES ({NEXT}, {NEXT}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)"
    ))?
    .execute(params![
        change.key,
        change.format,
        change.operation,
        change.input,
        change.request,
        change.reason,
        change.made_at,
        change.made_on.to_string(),
        change.door,
        change.connection,
        number(change.did.based_on),
        change.did.did,
        change.did.effect,
        write_touches(&change.did.touches),
        state.word(),
    ])?;
    Ok(sql.last_insert_rowid())
}

/// Writes that the row of a change is over (R14), when it did not say so. One that was not in the budget here
/// comes into it now, and this is its place.
fn end(sql: &Connection, key: &str, version: u64, at: i64) -> Result<Option<Id>> {
    let update = format!(
        "UPDATE queue SET state = iif(state IN ('sent', 'saved') OR was_sent, 'saved', 'dropped'),
             position = iif(state IN ('queued', 'sent'), position, {NEXT}),
             version = ?2, input = NULL, why = NULL, problem = NULL, waits_for = '[]', ended = ?3
         WHERE {IS_NEW} RETURNING id"
    );
    Ok(sql
        .prepare_cached(&update)?
        .query_row(params![key, number(version), at], |row| row.get(0))
        .optional()?)
}

/// The row of a key that is not over yet, or not with this version.
const IS_NEW: &str = "key = ?1 AND (version IS NULL OR version <> ?2)";

/// A change that `kanz.db` has, and whose row does not say so yet.
struct Over {
    key: String,
    version: u64,
    at: i64,
}

/// What is so by now and is not in this file yet. Nobody waits for the disk because of it, and whoever asks
/// this machine gets it as if it was written. Nothing is lost with it: each start looks for every row in
/// `kanz.db` (R14), and the moment is only for the eye.
#[derive(Default)]
pub(crate) struct PutOff {
    over: Vec<Over>,
    /// The last moment when this machine had all that its main server has, and the join it was so for.
    pub(crate) synced: Option<(String, i64)>,
}

impl PutOff {
    fn is_nothing(&self) -> bool {
        self.over.is_empty() && self.synced.is_none()
    }

    fn of(&self, key: &str) -> Option<&Over> {
        self.over.iter().find(|one| one.key == key)
    }

    /// A row as it is by now.
    fn as_it_is(&self, row: QueueRow) -> QueueRow {
        match self.of(&row.key) {
            Some(over) => QueueRow {
                state: RowState::Saved,
                version: Some(over.version),
                input: None,
                why: None,
                problem: None,
                waits_for: Vec::new(),
                ended: Some(over.at),
                ..row
            },
            None => row,
        }
    }
}

impl Machine {
    /// Puts a change at the end of the queue, before a byte of it is sent (R12). Answers with its
    /// number.
    pub fn queue(&self, change: &Queued) -> Result<Id> {
        let id = self.with(|sql| insert(sql, change, RowState::Queued))?;
        step("the change is queued");
        Ok(id)
    }

    /// The same for one that goes to the main server at once. It is `sent` from the start, so the disk is
    /// waited for once, and is so before a byte of it goes (R12).
    pub fn queue_as_sent(&self, change: &Queued) -> Result<Id> {
        let id = self.with(|sql| insert(sql, change, RowState::Sent))?;
        step("the change is marked as sent");
        Ok(id)
    }

    /// The same for one that is about to be made on `offline.db`, with the numbers it gets there. Those
    /// before `next` are given then. After a crash it has the same ones again (R20).
    ///
    /// When that file still has a change that was set aside since it was made, this one was made with it.
    /// If it depends on it, it waits for it like those from before (R29).
    pub fn queue_with(
        &self,
        change: &Queued,
        given: &Given,
        next: Numbers,
        made_on: &MadeOn<'_>,
    ) -> Result<Id> {
        let id = self.at_once(|all| {
            let id = insert(all, change, RowState::Queued)?;
            write_given(all, &change.key, given)?;
            write_next(all, next)?;
            made_with_what_is_aside(all, id, made_on)?;
            Ok(id)
        })?;
        step("the change is queued");
        Ok(id)
    }

    /// Runs something that reads before it writes, in one transaction in which nobody else writes. What was put
    /// off is written first: `run` reads the rows of the file, and one that is over has to say so there.
    pub(crate) fn at_once<T>(&self, run: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.catch_up()?;
        self.with(|sql| {
            let all = Transaction::new_unchecked(sql, TransactionBehavior::Immediate)?;
            let done = run(&all)?;
            all.commit()?;
            Ok(done)
        })
    }

    /// The change with a key, whatever became of it (R13).
    pub fn queued_as(&self, key: &str) -> Result<Option<QueueRow>> {
        self.one_row("WHERE key = ?1", params![key])
    }

    /// The one whose change has this temporary number.
    pub fn queued_with(&self, change: Id) -> Result<Option<QueueRow>> {
        let which =
            "WHERE key = (SELECT key FROM numbers WHERE temporary = ?1 AND kind = 'change')";
        self.one_row(which, params![change])
    }

    pub fn queued(&self, id: Id) -> Result<Option<QueueRow>> {
        self.one_row("WHERE id = ?1", params![id])
    }

    fn one_row(&self, rest: &str, params: &[&dyn rusqlite::ToSql]) -> Result<Option<QueueRow>> {
        let row = self.with(|sql| read_one(sql, rest, params))?;
        Ok(row.map(|row| self.put_off.borrow().as_it_is(row)))
    }

    /// What still has to get to the main server, in its order.
    pub fn waiting(&self) -> Result<Vec<QueueRow>> {
        self.rows_not_over(WAIT, &[])
    }

    /// What was set aside, in the order of the queue: what a person has to choose about, and what waits
    /// for that.
    pub fn aside(&self) -> Result<Vec<QueueRow>> {
        self.rows_not_over(ASIDE, &[])
    }

    /// The rows that `rest` finds, which has to look for some without a version. One that is over by now and
    /// does not say so in the file is none of them.
    pub(crate) fn rows_not_over(
        &self,
        rest: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<QueueRow>> {
        let mut rows = self.with(|sql| read_rows(sql, rest, params))?;
        let put_off = self.put_off.borrow();
        rows.retain(|row| put_off.of(&row.key).is_none());
        Ok(rows)
    }

    /// Whether a change of this machine ever was in the queue.
    pub fn has_a_queue(&self) -> Result<bool> {
        self.with(|sql| Ok(sql.prepare("SELECT 1 FROM queue LIMIT 1")?.exists([])?))
    }

    pub fn how_many_wait(&self) -> Result<Waiting> {
        let waiting = self.with(|sql| {
            Ok(sql.prepare_cached(HOW_MANY)?.query_row([], |row| {
                Ok(Waiting {
                    queued: row.get(0)?,
                    conflicts: row.get(1)?,
                })
            })?)
        })?;
        // Each of these is `sent` in the file.
        let over = u32::try_from(self.put_off.borrow().over.len()).unwrap_or(u32::MAX);
        Ok(Waiting {
            queued: waiting.queued.saturating_sub(over),
            ..waiting
        })
    }

    /// Notes that the main server may have a change, before a byte of it is sent (R12).
    pub fn mark_sent(&self, id: Id) -> Result<()> {
        self.set_row("state = 'sent' WHERE id = ?1", params![id])?;
        step("the change is marked as sent");
        Ok(())
    }

    /// Takes over what a change does on a budget that it was compared with later.
    pub fn compared(&self, id: Id, now: &Did) -> Result<()> {
        self.set_row(
            "based_on = ?2, did = ?3, effect = ?4, touches = ?5 WHERE id = ?1",
            params![
                id,
                number(now.based_on),
                now.did,
                now.effect,
                write_touches(&now.touches)
            ],
        )
    }

    /// `kanz.db` has a change, so its row is over, whatever it was (R14). One that another machine sent
    /// is not this machine's own. The input is in `kanz.db` now. The numbers that the change made here
    /// stand for the ones it has there from now on (R21), which `budget` says.
    ///
    /// Answers with the changes that waited for it alone and are queued again (R29). Nothing when there is
    /// no such row, or it was over already.
    pub fn is_over(
        &self,
        budget: &Connection,
        key: &str,
        version: u64,
        at: i64,
    ) -> Result<Option<Vec<Id>>> {
        // Another program may hold up a write to this file, and most changes have no row.
        let is_new = self.with(|sql| {
            let look = format!("SELECT 1 FROM queue WHERE {IS_NEW}");
            let mut look = sql.prepare_cached(&look)?;
            Ok(look.exists(params![key, number(version)])?)
        })?;
        if !is_new {
            return Ok(None);
        }
        let released = self.at_once(|all| {
            pair(all, budget, key, version)?;
            match end(all, key, version, at)? {
                Some(id) => let_go(all, id),
                // Another program was first.
                None => Ok(Vec::new()),
            }
        })?;
        step("the row is saved");
        Ok(Some(released))
    }

    /// The same for a change whose caller waits for its answer: it is read from `kanz.db` (R15), so the row can
    /// be written after it, with [`Self::catch_up`]. Until then everybody who asks here gets it as over.
    ///
    /// False, and nothing is done, when the row has to say so before anything else happens: one that was never
    /// sent from here, and one with temporary numbers, which what comes after it may need (R21). Nothing waits
    /// for one that is `sent`: that went into the queue with it (R29).
    pub fn is_over_soon(&self, key: &str, version: u64, at: i64) -> Result<bool> {
        let can_wait = self.with(|sql| {
            let says = "SELECT 1 FROM queue WHERE key = ?1 AND state = 'sent' AND version IS NULL
                 AND NOT EXISTS (SELECT 1 FROM numbers WHERE key = ?1)";
            Ok(sql.prepare_cached(says)?.exists([key])?)
        })?;
        let mut put_off = self.put_off.borrow_mut();
        if can_wait && put_off.of(key).is_none() {
            let key = key.to_owned();
            put_off.over.push(Over { key, version, at });
        }
        Ok(can_wait)
    }

    /// Writes what was put off, all of it at once. When that fails it stays put off.
    pub fn catch_up(&self) -> Result<()> {
        if self.put_off.borrow().is_nothing() {
            return Ok(());
        }
        let mut is_new = false;
        self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            let put_off = self.put_off.borrow();
            for one in &put_off.over {
                is_new |= end(&all, &one.key, one.version, one.at)?.is_some();
            }
            if let Some((joined, at)) = &put_off.synced {
                match self.set_synced_at(joined, *at) {
                    // It follows nobody any more, or another one, and that was for the one before.
                    Ok(()) | Err(StoreError::NotFollowed) => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(all.commit()?)
        })?;
        self.put_off.take();
        if is_new {
            step("the row is saved");
        }
        Ok(())
    }

    /// The budget was already as a change would have left it (R27).
    pub fn had_nothing_to_do(&self, id: Id, at: i64) -> Result<()> {
        self.set_row(
            "state = 'saved', input = NULL, ended = ?2 WHERE id = ?1",
            params![id, at],
        )?;
        step("it had nothing to do");
        Ok(())
    }

    /// Those that somebody kept after a version of `kanz.db`, and that have no version there.
    pub fn kept_without_a_version(&self, after: u64) -> Result<Vec<QueueRow>> {
        let which =
            "WHERE state IN ('queued', 'sent', 'saved') AND version IS NULL AND based_on > ?1";
        self.rows_not_over(which, &[&number(after)])
    }

    /// Removes a new change that was refused while its caller waits: the only row that ever goes (R31). What its
    /// numbers stood for goes with it. The next change with this key has others, and nobody who still has
    /// one of these may get to what that one made.
    pub fn was_refused(&self, id: Id) -> Result<()> {
        self.with(|sql| {
            let both = sql.unchecked_transaction()?;
            both.prepare_cached(
                "DELETE FROM numbers WHERE key = (SELECT key FROM queue WHERE id = ?1)",
            )?
            .execute([id])?;
            both.prepare_cached("DELETE FROM queue WHERE id = ?1")?
                .execute([id])?;
            Ok(both.commit()?)
        })
    }

    fn set_row(&self, rest: &str, params: &[&dyn rusqlite::ToSql]) -> Result<()> {
        self.with(|sql| {
            let changed = sql
                .prepare_cached(&format!("UPDATE queue SET {rest}"))?
                .execute(params)?;
            match changed {
                1 => Ok(()),
                _ => Err(StoreError::Unreadable("no such change".to_owned())),
            }
        })
    }

    /// How many changes a connected app made since a moment that went through the queue (R34).
    pub fn queued_since(&self, connection: Id, at: i64) -> Result<u32> {
        self.with(|sql| {
            let says = "SELECT count(*) FROM queue WHERE connection_id = ?1 AND made_at > ?2";
            Ok(sql
                .prepare_cached(says)?
                .query_row(params![connection, at], |row| row.get(0))?)
        })
    }

    /// The keys of every row that `kanz.db` may have by now: at a start each is looked for there (R14).
    pub fn keys_without_a_version(&self) -> Result<Vec<String>> {
        let mut keys = self.with(|sql| {
            Ok(sql
                .prepare(WITHOUT_A_VERSION)?
                .query_map([], |row| row.get(0))?
                .collect::<Result<Vec<String>, _>>()?)
        })?;
        let put_off = self.put_off.borrow();
        keys.retain(|key| put_off.of(key).is_none());
        Ok(keys)
    }
}

/// The budget here goes on from an older version than what waits was made on, and gives those numbers to
/// something else (R44). So what was made on a version after `common` means nothing any more, and is never
/// sent.
pub(crate) fn lose_the_numbers(sql: &Connection, common: i64) -> Result<()> {
    sql.execute(
        "UPDATE queue SET state = iif(state = 'dropped', state, 'conflict'), why = 'unreadable',
             problem = NULL, for_its_format = 0,
             until = coalesce(until, (SELECT max(position) FROM queue))
         WHERE input IS NOT NULL AND based_on > ?1",
        [common],
    )?;
    Ok(())
}

/// Starts with an empty queue, for a budget that nothing in it was made for.
pub(crate) fn empty(sql: &Connection) -> Result<()> {
    sql.execute("DELETE FROM queue", [])?;
    sql.execute("DELETE FROM numbers", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows are never deleted once they were saved. What is asked with every change and every state that
    /// is shown reads those that wait, and none of the rest.
    #[test]
    fn nothing_reads_the_whole_queue() {
        let folder = tempfile::tempdir().unwrap();
        let budget = folder.path().join("kanz.db");
        drop(crate::open_here(&budget, "2026-12-15").unwrap());
        let sql = Connection::open(folder.path().join(crate::MACHINE_FILE)).unwrap();
        for (says, indexes) in [
            (format!("{ROW} {WAIT}"), vec!["queue_waiting"]),
            (
                HOW_MANY.to_owned(),
                vec!["queue_waiting", "queue_conflicts"],
            ),
            (
                WITHOUT_A_VERSION.to_owned(),
                vec!["queue_without_a_version"],
            ),
            (format!("{ROW} {NOT_OVER}"), vec!["queue_without_a_version"]),
            (format!("{ROW} {ASIDE}"), vec!["queue_conflicts"]),
            (format!("{ROW} {DEPENDS}"), vec!["queue_depending"]),
        ] {
            let mut plan = sql.prepare(&format!("EXPLAIN QUERY PLAN {says}")).unwrap();
            let plan = plan.query_map([], |row| row.get("detail")).unwrap();
            let plan: Vec<String> = plan.map(Result::unwrap).collect();
            let reads: Vec<_> = plan.iter().filter(|one| one.contains(" queue")).collect();
            assert_eq!(reads.len(), indexes.len(), "{plan:?}");
            for (one, index) in reads.iter().zip(indexes) {
                assert!(one.contains(index), "{one}");
            }
        }
    }
}
