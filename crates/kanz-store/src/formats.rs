//! The changes of the queue in the data format of this version (R36 and R38 in
//! `docs/architecture/sync.md`). What a step from one format to the next does is not known here:
//! `kanz-commands` has the steps.

use std::path::Path;

use rusqlite::params;

use crate::queue::Why;
use crate::schema::copy_before_format;
use crate::{Machine, Result};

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

/// What becomes of one row.
enum Becomes {
    Asks(Asks, Readable),
    Unreadable,
}

/// Whether a row was set aside because an earlier version could not read it.
#[derive(PartialEq, Eq)]
enum Readable {
    Always,
    Again,
}

impl Machine {
    /// Brings every change that still has its input to the data format `to`, whatever became of it, in
    /// one transaction. Its key stays, so one that the main server has already is not made twice.
    ///
    /// `bring` answers with nothing for an input that cannot be brought there. That change is set aside
    /// for a person and keeps its input as it is, for a version that can read it.
    ///
    /// The file is copied first when there is something to do: see [`Self::copy_the_queue`].
    pub fn bring_to(
        &self,
        to: i64,
        told: Told<'_>,
        bring: impl Fn(&Asks) -> Option<Asks>,
    ) -> Result<()> {
        let mut oldest = to;
        let mut all = Vec::new();
        self.with(|sql| {
            let says = "SELECT id, format, operation, input, why, problem FROM queue
                 WHERE input IS NOT NULL AND format <> ?1 ORDER BY position";
            let mut rows = sql.prepare(says)?;
            let mut rows = rows.query([to])?;
            while let Some(row) = rows.next()? {
                let asks = Asks {
                    format: row.get(1)?,
                    operation: row.get(2)?,
                    input: row.get(3)?,
                };
                let format = asks.format;
                let (why, problem): (Option<String>, Option<String>) = (row.get(4)?, row.get(5)?);
                let is_aside = why.as_deref() == Some(Why::Unreadable.word());
                let becomes = match bring(&asks) {
                    // One whose numbers mean nothing any more is unreadable in every format.
                    Some(now) if is_aside && problem.as_deref() == Some(told.unreadable) => {
                        Becomes::Asks(now, Readable::Again)
                    }
                    Some(now) => Becomes::Asks(now, Readable::Always),
                    // It is known already, so there is nothing to write at each start.
                    None if is_aside => continue,
                    None => Becomes::Unreadable,
                };
                oldest = oldest.min(format);
                all.push((row.get::<_, i64>(0)?, becomes));
            }
            Ok(())
        })?;
        if all.is_empty() {
            return Ok(());
        }
        self.copy_the_queue(oldest)?;
        self.with(|sql| {
            let whole = sql.unchecked_transaction()?;
            for (id, becomes) in &all {
                match becomes {
                    Becomes::Asks(now, readable) => {
                        whole
                            .prepare_cached(
                                "UPDATE queue SET format = ?2, operation = ?3, input = ?4
                                 WHERE id = ?1",
                            )?
                            .execute(params![id, to, now.operation, now.input])?;
                        if *readable == Readable::Again {
                            whole
                                .prepare_cached(
                                    "UPDATE queue SET why = ?2, problem = ?3 WHERE id = ?1",
                                )?
                                .execute(params![id, Why::Refused.word(), told.readable_again])?;
                        }
                    }
                    Becomes::Unreadable => {
                        whole
                            .prepare_cached(
                                "UPDATE queue SET state = iif(state = 'dropped', state, 'conflict'),
                                     why = ?2, problem = ?3 WHERE id = ?1",
                            )?
                            .execute(params![id, Why::Unreadable.word(), told.unreadable])?;
                    }
                }
            }
            Ok(whole.commit()?)
        })
    }

    /// Copies this file beside itself as `queue.db.format-1`, by the oldest format in it, for its owner
    /// alone. No token is in the copy: whoever is revoked later could get in again with it (R3).
    fn copy_the_queue(&self, format: i64) -> Result<()> {
        let path = self.with(|sql| Ok(sql.path().unwrap_or_default().to_owned()))?;
        self.copy_without(
            &copy_before_format(Path::new(&path), format),
            "UPDATE connections SET token_hash = NULL",
        )
    }
}
