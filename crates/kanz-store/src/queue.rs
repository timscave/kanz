//! The queue of a machine: what was changed here and what became of it at the main server (R12 to R31
//! in `docs/architecture/sync.md`). A row is on the disk when a function here returns.
//!
//! What is in a row is private, so none of it is in an error or a log.

use std::fmt;

use kanz_core::{Assignment, Change, Date, Entity, Id, Month};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

use crate::log::{number, read_version};
use crate::numbers::{REAL_NUMBERS_END, pair, write_given, write_next};
use crate::step::step;
use crate::{Given, Machine, Numbers, Result, StoreError};

/// A record that a change touches, and how (R23).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Touch {
    pub entity: Entity,
    /// The number of the record, as the log has it.
    pub record: Id,
    /// The category and the month of an assigned amount.
    assigned: Option<(Id, Month)>,
    /// False when it only adds: what others did to the record is no reason to ask anybody.
    pub replaces: bool,
}

impl Touch {
    pub fn of(change: &Change, replaces: bool) -> Self {
        let assigned = match change {
            Change::Assignment(delta) => delta.after.as_ref().or(delta.before.as_ref()),
            _ => None,
        };
        Self {
            entity: change.entity(),
            record: change.id(),
            assigned: assigned.map(|one| (one.category, one.month)),
            replaces,
        }
    }

    /// The same with the numbers that another file has for its records. `known` has them for the temporary
    /// ones. Nothing for a record that is not there: nobody can have changed it.
    pub fn in_another(self, known: impl Fn(Id) -> Option<Id>) -> Option<Self> {
        let number = |id| match id > REAL_NUMBERS_END {
            true => known(id),
            false => Some(id),
        };
        let assigned = match self.assigned {
            Some((category, month)) => Some((number(category)?, month)),
            None => None,
        };
        let record = match assigned {
            Some((category, month)) => Assignment::id(category, month),
            None => number(self.record)?,
        };
        Some(Self {
            record,
            assigned,
            ..self
        })
    }

    fn write(self) -> Value {
        let how = if self.replaces { "replaces" } else { "adds" };
        match self.assigned {
            Some((category, month)) => json!([self.entity, category, month, how]),
            None => json!([self.entity, self.record, how]),
        }
    }

    fn read(value: &Value) -> Option<Self> {
        fn part<T: serde::de::DeserializeOwned>(value: &Value) -> Option<T> {
            serde_json::from_value(value.clone()).ok()
        }
        let (entity, number, month, how) = match value.as_array()?.as_slice() {
            [entity, number, how] => (entity, number, None, how),
            [entity, category, month, how] => (entity, category, Some(month), how),
            _ => return None,
        };
        let assigned = match month {
            Some(month) => Some((number.as_i64()?, part(month)?)),
            None => None,
        };
        Some(Self {
            entity: part(entity)?,
            record: match assigned {
                Some((category, month)) => Assignment::id(category, month),
                None => number.as_i64()?,
            },
            assigned,
            replaces: match how.as_str()? {
                "replaces" => true,
                "adds" => false,
                _ => return None,
            },
        })
    }
}

fn write_touches(touches: &[Touch]) -> String {
    Value::Array(touches.iter().map(|one| one.write()).collect()).to_string()
}

fn read_touches(text: &str) -> Option<Vec<Touch>> {
    let all: Vec<Value> = serde_json::from_str(text).ok()?;
    // Another version of Kanz had records that this one has none of, as 0.1.0 had payees. Nobody can
    // have changed one here.
    let is_known = |one: &&Value| match one.get(0) {
        Some(kind @ Value::String(_)) => serde_json::from_value::<Entity>(kind.clone()).is_ok(),
        _ => true,
    };
    all.iter().filter(is_known).map(Touch::read).collect()
}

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
    /// It cannot be sent as it is.
    Unreadable,
}

impl Why {
    pub fn word(self) -> &'static str {
        match self {
            Self::Changed => "changed",
            Self::Refused => "refused",
            Self::Unreadable => "unreadable",
        }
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
    /// The refusal of one that is set aside, as JSON.
    pub problem: Option<String>,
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
     based_on, did, effect, touches, state, version, problem FROM queue";

// Each has an index of its own in `0003_queue.sql`, with the same condition.
const WAIT: &str = "WHERE state IN ('queued', 'sent') ORDER BY position";
const HOW_MANY: &str = "SELECT (SELECT count(*) FROM queue WHERE state IN ('queued', 'sent')),
     (SELECT count(*) FROM queue WHERE state = 'conflict')";
const WITHOUT_A_VERSION: &str = "SELECT key FROM queue WHERE version IS NULL ORDER BY position";

fn read_row(row: &Row<'_>) -> rusqlite::Result<QueueRow> {
    // Never with what is in it.
    let unreadable = |index| {
        let what = "a change in the queue that cannot be read";
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, what.into())
    };
    let text = |index: usize| row.get::<_, String>(index);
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
    })
}

/// How many changes wait here, and how many of them a person has to choose about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    pub queued: u32,
    pub conflicts: u32,
}

/// Writes a new row at the end of the queue.
fn insert(sql: &Connection, change: &Queued, state: RowState) -> Result<Id> {
    sql.prepare_cached(
        "INSERT INTO queue (position, key, format, operation, input, request, reason, made_at,
             made_on, door, connection_id, based_on, did, effect, touches, state)
         VALUES ((SELECT coalesce(max(position), 0) + 1 FROM queue), ?1, ?2, ?3, ?4, ?5, ?6,
             ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
    )?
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

/// Writes that the row of a change is over (R14).
fn end(sql: &Connection, key: &str, version: u64, at: i64) -> Result<usize> {
    let update = format!(
        "UPDATE queue SET state = iif(state IN ('sent', 'saved'), 'saved', 'dropped'),
             version = ?2, input = NULL, why = NULL, problem = NULL, waits_for = '[]', ended = ?3
         WHERE {NOT_OVER}"
    );
    Ok(sql
        .prepare_cached(&update)?
        .execute(params![key, number(version), at])?)
}

/// The row of a key that is not over yet, or not with this version.
const NOT_OVER: &str = "key = ?1 AND (version IS NULL OR version <> ?2)";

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
    pub fn queue_with(&self, change: &Queued, given: &Given, next: Numbers) -> Result<Id> {
        let id = self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            let id = insert(&all, change, RowState::Queued)?;
            write_given(&all, &change.key, given)?;
            write_next(&all, next)?;
            all.commit()?;
            Ok(id)
        })?;
        step("the change is queued");
        Ok(id)
    }

    /// The change with a key, whatever became of it (R13).
    pub fn queued_as(&self, key: &str) -> Result<Option<QueueRow>> {
        self.one_row("WHERE key = ?1", params![key])
    }

    pub fn queued(&self, id: Id) -> Result<Option<QueueRow>> {
        self.one_row("WHERE id = ?1", params![id])
    }

    fn one_row(&self, rest: &str, params: &[&dyn rusqlite::ToSql]) -> Result<Option<QueueRow>> {
        let row = self.with(|sql| {
            Ok(sql
                .prepare_cached(&format!("{ROW} {rest}"))?
                .query_row(params, read_row)
                .optional()?)
        })?;
        Ok(row.map(|row| self.put_off.borrow().as_it_is(row)))
    }

    /// What still has to get to the main server, in its order.
    pub fn waiting(&self) -> Result<Vec<QueueRow>> {
        let mut waiting = self.with(|sql| {
            Ok(sql
                .prepare_cached(&format!("{ROW} {WAIT}"))?
                .query_map([], read_row)?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        let put_off = self.put_off.borrow();
        waiting.retain(|row| put_off.of(&row.key).is_none());
        Ok(waiting)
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
    /// Answers whether there is such a row and something about it changed.
    pub fn is_over(&self, budget: &Connection, key: &str, version: u64, at: i64) -> Result<bool> {
        let changed = self.with(|sql| {
            let found = params![key, number(version)];
            // Another program may hold up a write to this file, and most changes have no row.
            let look = format!("SELECT 1 FROM queue WHERE {NOT_OVER}");
            if !sql.prepare_cached(&look)?.exists(found)? {
                return Ok(false);
            }
            // It reads before it writes, and nobody may write in between.
            let all = Transaction::new_unchecked(sql, TransactionBehavior::Immediate)?;
            pair(&all, budget, key, version)?;
            end(&all, key, version, at)?;
            all.commit()?;
            Ok(true)
        })?;
        self.put_off.borrow_mut().over.retain(|one| one.key != key);
        if changed {
            step("the row is saved");
        }
        Ok(changed)
    }

    /// The same for a change whose caller waits for its answer: it is read from `kanz.db` (R15), so the row can
    /// be written after it, with [`Self::catch_up`]. Until then everybody who asks here gets it as over.
    ///
    /// False, and nothing is done, when the row has to say so before anything else happens: one that was never
    /// sent from here, and one with temporary numbers, which what comes after it may need (R21).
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
                is_new |= end(&all, &one.key, one.version, one.at)? > 0;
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

    /// Sets a change aside, for a person to choose. `problem` is the refusal, as JSON.
    pub fn set_aside(&self, id: Id, why: Why, problem: &str) -> Result<()> {
        self.set_row(
            "state = 'conflict', why = ?2, problem = ?3 WHERE id = ?1",
            params![id, why.word(), problem],
        )?;
        step("it is set aside");
        Ok(())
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

    /// Whether this machine sent the change with this key itself (R25). The name in a key does not
    /// count: this machine may have made a change that another one sent.
    pub fn sent_itself(&self, key: &str) -> Result<bool> {
        self.with(|sql| {
            let says = "SELECT 1 FROM queue WHERE key = ?1 AND state IN ('sent', 'saved')";
            Ok(sql.prepare_cached(says)?.exists([key])?)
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

/// The history here is replaced by another one of the same budget, where a number may stand for another
/// record (R44). So what still has its input means nothing any more, and is never sent.
pub(crate) fn lose_the_numbers(sql: &Connection) -> Result<()> {
    sql.execute(
        "UPDATE queue SET state = iif(state = 'dropped', state, 'conflict'), why = 'unreadable',
             problem = NULL WHERE input IS NOT NULL",
        [],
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
