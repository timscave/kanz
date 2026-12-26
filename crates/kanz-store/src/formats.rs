//! The changes of the queue in the data format of this version (R36 and R38 in
//! `docs/architecture/sync.md`). What a step from one format to the next does is not known here:
//! `kanz-commands` has the steps.

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::params;

use crate::conflicts::take_out;
use crate::machine::{beside, is_free};
use crate::queue::Why;
use crate::schema::{copy_before_format, open_reader};
use crate::{Machine, Result, Uses};

/// What a change asks, as one data format has it. It is private, so nothing prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct Asks {
    pub format: i64,
    pub operation: String,
    /// As JSON.
    pub input: String,
}

/// The refusals that a change is kept with, as JSON.
#[derive(Clone, Copy)]
pub struct Told<'a> {
    /// It cannot be brought to the format of this version.
    pub unreadable: &'a str,
    /// It could not be, and now it can.
    pub readable_again: &'a str,
}

/// A row that is written again.
struct Row {
    id: i64,
    key: String,
    /// What is there now.
    asks: Asks,
    becomes: Becomes,
}

/// What becomes of a row.
enum Becomes {
    Asks(Asks),
    /// An earlier version could not read it, and this one can.
    ReadableAgain(Asks),
    Unreadable,
}

impl Machine {
    /// Brings every change that still has its input to the data format `to`, whatever became of it, in
    /// one transaction. Its key stays, so one that the main server has already is not made twice.
    ///
    /// `bring` answers with nothing for an input that cannot be brought there. That change is set aside
    /// for a person and keeps its input as it is, for a version that can read it. That one looks at it
    /// again also when it is in its own format: a version in between could not read it. What depends on it
    /// waits for it (R29), and `uses` reads that from the inputs as they are by then.
    ///
    /// The file is copied first when there is something to do: see [`Self::keep_what_was_asked`].
    pub fn bring_to(
        &self,
        to: i64,
        told: Told<'_>,
        bring: impl Fn(&Asks) -> Option<Asks>,
        uses: Uses<'_>,
    ) -> Result<()> {
        let mut all = Vec::new();
        self.with(|sql| {
            let says = "SELECT id, key, format, operation, input, why, for_its_format FROM queue
                 WHERE input IS NOT NULL
                     AND (format <> ?1 OR (why = ?2 AND for_its_format))
                 ORDER BY position";
            let mut rows = sql.prepare(says)?;
            let mut rows = rows.query(params![to, Why::Unreadable.word()])?;
            while let Some(row) = rows.next()? {
                let asks = Asks {
                    format: row.get(2)?,
                    operation: row.get(3)?,
                    input: row.get(4)?,
                };
                let (why, for_its_format): (Option<String>, bool) = (row.get(5)?, row.get(6)?);
                let is_aside = why.as_deref() == Some(Why::Unreadable.word());
                let becomes = match bring(&asks) {
                    // One whose numbers mean nothing any more is unreadable in every format.
                    Some(now) if is_aside && for_its_format => Becomes::ReadableAgain(now),
                    Some(now) => Becomes::Asks(now),
                    // It is known already, so there is nothing to write at each start.
                    None if is_aside => continue,
                    None => Becomes::Unreadable,
                };
                all.push(Row {
                    id: row.get(0)?,
                    key: row.get(1)?,
                    asks,
                    becomes,
                });
            }
            Ok(())
        })?;
        if all.is_empty() {
            return Ok(());
        }
        self.keep_what_was_asked(&all)?;
        self.at_once(|whole| {
            let mut out = BTreeSet::new();
            for Row { id, becomes, .. } in &all {
                if let Becomes::Asks(now) | Becomes::ReadableAgain(now) = becomes {
                    whole
                        .prepare_cached(
                            "UPDATE queue SET format = ?2, operation = ?3, input = ?4 WHERE id = ?1",
                        )?
                        .execute(params![id, to, now.operation, now.input])?;
                }
                let is_unreadable = matches!(becomes, Becomes::Unreadable);
                let (why, problem) = match becomes {
                    Becomes::Asks(_) => continue,
                    Becomes::ReadableAgain(_) => (Why::Refused, told.readable_again),
                    Becomes::Unreadable => (Why::Unreadable, told.unreadable),
                };
                let says = "SELECT 1 FROM queue WHERE id = ?1 AND state IN ('queued', 'sent')";
                if whole.prepare_cached(says)?.exists([id])? {
                    out.insert(*id);
                }
                // What it needs is found again below.
                whole
                    .prepare_cached(
                        "UPDATE queue SET state = iif(state = 'dropped', state, 'conflict'),
                             why = ?2, problem = ?3, for_its_format = ?4,
                             was_sent = iif(state = 'sent', 1, was_sent), waits_for = '[]',
                             until = coalesce(until, (SELECT max(position) FROM queue))
                         WHERE id = ?1",
                    )?
                    .execute(params![id, why.word(), problem, is_unreadable])?;
            }
            take_out(whole, &out, uses)
        })
    }

    /// Copies this file beside itself as `queue.db.format-1`, by the lowest format in the rows that are
    /// written again, for its owner alone. No token is in the copy: whoever is revoked later could get in
    /// again with it (R3).
    ///
    /// A copy is never written over: it may be the only place that has what was asked. The next one is
    /// `queue.db.format-1-2`. One that has all these rows as they are is enough, so that a start which
    /// fails after it, again and again, makes no other.
    fn keep_what_was_asked(&self, all: &[Row]) -> Result<()> {
        let path = self.with(|sql| Ok(sql.path().unwrap_or_default().to_owned()))?;
        let lowest = all.iter().map(|row| row.asks.format).min();
        let first = copy_before_format(Path::new(&path), lowest.unwrap_or_default());
        let mut place = first.clone();
        for number in 2.. {
            if is_free(&place) {
                break;
            }
            // One that cannot be read has nothing of it.
            if place.exists() && has_all(&place, all).unwrap_or(false) {
                return Ok(());
            }
            place = beside(&first, &format!("-{number}"));
        }
        self.copy_without(&place, "UPDATE connections SET token_hash = NULL")
    }
}

/// Whether a copy has each of these rows with what it asks now.
fn has_all(copy: &Path, all: &[Row]) -> Result<bool> {
    let copy = open_reader(copy)?;
    let mut same = copy.prepare(
        "SELECT 1 FROM queue WHERE key = ?1 AND format = ?2 AND operation = ?3 AND input = ?4",
    )?;
    for Row { key, asks, .. } in all {
        if !same.exists(params![key, asks.format, asks.operation, asks.input])? {
            return Ok(false);
        }
    }
    Ok(true)
}
