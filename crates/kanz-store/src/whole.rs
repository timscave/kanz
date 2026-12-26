//! One application of the change log with everything that is kept of it. Another machine that writes
//! these in order has the same budget and the same History (R10 and R11 in
//! `docs/architecture/sync.md`).

use std::sync::Arc;

use kanz_core::{Budget, Change, Date, Entity, Id};
use rusqlite::{Connection, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::log::{
    self, ApplicationKind, Area, number, read_made, read_version, write_act, write_entry,
    write_row, write_state,
};
use crate::together::Together;
use crate::{Act, Applied, Asked, Entry, Keyed, Made, Pending, Result, Store, StoreError};

/// JSON exactly as the file has it, so that both files have the same bytes.
type Json = Box<RawValue>;

/// The record of the log, as one machine sends it to another. **What is in it belongs to the data
/// format** (R36): the test of `docs/data-format.json` fails when it changes and the number does not.
///
/// The connected app that asked is not in it. It is a number in the list of one machine.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Logged {
    pub version: u64,
    pub stamp: String,
    pub kind: ApplicationKind,
    /// When it was saved, in seconds since 1970.
    pub at: i64,
    /// When a person made it, if another device said so. Nothing for what was saved as it was made.
    pub made_at: Option<i64>,
    /// The day it was then where they were. Nothing for what the budget does itself.
    pub made_on: Option<Date>,
    /// The record it made or changed.
    pub record: Option<Id>,
    /// What it did to the balances.
    #[schemars(with = "Option<serde_json::Value>")]
    pub effect: Option<Json>,
    /// The key of the write, and what it asked. Both or none.
    pub key: Option<String>,
    pub request: Option<String>,
    /// What was asked, and the data format of that. Both or none.
    #[schemars(with = "Option<serde_json::Value>")]
    pub input: Option<Json>,
    pub format: Option<i64>,
    pub change: LoggedChange,
    pub rows: Vec<LoggedRow>,
}

/// The change that was applied, undone or redone. It is the same each time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoggedChange {
    pub id: Id,
    pub operation: String,
    pub area: Area,
    /// Which way it came: app, api, mcp, cli.
    pub door: String,
    pub did: String,
    pub reason: Option<String>,
    pub automatic: bool,
}

/// A record before and after it: a [`Change`] as it is written in the file.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LoggedRow {
    pub entity: Entity,
    #[schemars(with = "Option<serde_json::Value>")]
    pub before: Option<Json>,
    #[schemars(with = "Option<serde_json::Value>")]
    pub after: Option<Json>,
}

impl LoggedRow {
    pub fn change(&self) -> Result<Change> {
        let text = |side: &Option<Json>| side.as_ref().map_or("null", |side| side.get()).to_owned();
        let (before, after) = (text(&self.before), text(&self.after));
        let entity = log::entity_word(self.entity)?;
        log::read_change(&entity, Some(&before), Some(&after))
    }
}

/// More than one application is read at a time, up to about this many bytes. One can be larger.
const PAGE: usize = 512 * 1024;
const MOST: u32 = 256;

const WHOLE: &str = "a.version, a.stamp, a.kind, a.at, a.made_at, a.made_on, a.record_id, a.effect,
     a.idempotency_key, a.request, a.input, a.format,
     c.id, c.operation, c.area, c.door, c.did, c.reason, c.automatic";

fn json(text: Option<String>) -> Result<Option<Json>> {
    Ok(text.map(RawValue::from_string).transpose()?)
}

fn read(row: &Row<'_>) -> Result<Logged> {
    let made = read_made(row, 4, 5)?;
    Ok(Logged {
        version: read_version(row, 0)?,
        stamp: row.get(1)?,
        kind: ApplicationKind::read(row.get_ref(2)?.as_str().unwrap_or_default())?,
        at: row.get(3)?,
        made_at: made.and_then(|made| made.at),
        made_on: made.map(|made| made.on),
        record: row.get(6)?,
        effect: json(row.get(7)?)?,
        key: row.get(8)?,
        request: row.get(9)?,
        input: json(row.get(10)?)?,
        format: row.get(11)?,
        change: LoggedChange {
            id: row.get(12)?,
            operation: row.get(13)?,
            area: Area::read(row.get_ref(14)?.as_str().unwrap_or_default())?,
            door: row.get(15)?,
            did: row.get(16)?,
            reason: row.get(17)?,
            automatic: row.get(18)?,
        },
        rows: Vec::new(),
    })
}

/// Fills in the rows. Answers with how many bytes they have.
fn read_rows(sql: &Connection, logged: &mut Logged) -> Result<usize> {
    let mut statement = sql.prepare_cached(
        "SELECT entity, before, after FROM application_rows WHERE version = ?1 ORDER BY position",
    )?;
    let mut rows = statement.query([number(logged.version)])?;
    let mut bytes = 0;
    while let Some(row) = rows.next()? {
        let word = row.get_ref(0)?.as_str().unwrap_or_default();
        let entity = serde_json::from_value(word.into())?;
        let (before, after) = (json(row.get(1)?)?, json(row.get(2)?)?);
        bytes += [&before, &after]
            .into_iter()
            .flatten()
            .map(|side| side.get().len())
            .sum::<usize>();
        logged.rows.push(LoggedRow {
            entity,
            before,
            after,
        });
    }
    Ok(bytes)
}

/// The applications after a version, the oldest first: as many as go into one page, or that come
/// before one that cannot be read. Nothing when there is none yet.
pub fn whole_after(sql: &Connection, version: u64) -> Result<Vec<Logged>> {
    let mut statement = sql.prepare_cached(&format!(
        "SELECT {WHOLE} FROM applications a JOIN changes c ON c.id = a.change_id
         WHERE a.version > ?1 ORDER BY a.version LIMIT ?2"
    ))?;
    let mut found = statement.query(params![number(version), MOST])?;
    let mut page = Vec::new();
    let mut bytes = 0;
    while let Some(row) = found.next()? {
        let whole = read(row).and_then(|mut logged| {
            bytes += read_rows(sql, &mut logged)?;
            Ok(logged)
        });
        let logged = match whole {
            Ok(logged) => logged,
            Err(_) if !page.is_empty() => break,
            Err(error) if error.is_damage() => {
                let version: i64 = row.get(0)?;
                return Err(StoreError::Unreadable(format!(
                    "a change that cannot be read, at version {version}"
                )));
            }
            Err(error) => return Err(error),
        };
        let texts = [&logged.effect, &logged.input];
        bytes += texts
            .into_iter()
            .flatten()
            .map(|text| text.get().len())
            .sum::<usize>();
        page.push(logged);
        if bytes >= PAGE {
            break;
        }
    }
    Ok(page)
}

/// The versions of the log that another machine could not be sent, whatever their rows have.
pub(crate) fn unreadable(sql: &Connection) -> Result<Vec<i64>> {
    let mut statement = sql.prepare(&format!(
        "SELECT {WHOLE} FROM applications a JOIN changes c ON c.id = a.change_id ORDER BY a.version"
    ))?;
    let mut found = statement.query([])?;
    let mut versions = Vec::new();
    while let Some(row) = found.next()? {
        match read(row) {
            Err(error) if error.is_damage() => versions.push(row.get(0)?),
            read => drop(read?),
        }
    }
    Ok(versions)
}

/// Writes an application as the other machine has it: the same numbers, the same stamp, the same
/// texts.
fn write(sql: &Connection, logged: &Logged, changes: &[Change]) -> Result<()> {
    let Logged {
        version, change, ..
    } = logged;
    let text = |json: &Option<Json>| json.as_ref().map(|json| json.get().to_owned());
    let act = Act {
        at: logged.at,
        connection: None,
        record: logged.record,
        effect: text(&logged.effect),
        keyed: Option::zip(logged.key.clone(), logged.request.clone())
            .map(|(key, request)| Keyed { key, request }),
        made: logged.made_on.map(|on| Made {
            at: logged.made_at,
            on,
        }),
        asked: Option::zip(text(&logged.input), logged.format)
            .map(|(input, format)| Asked { input, format }),
    };
    if logged.kind == ApplicationKind::Do {
        let entry = Entry {
            operation: change.operation.clone(),
            area: change.area,
            did: change.did.clone(),
            reason: change.reason.clone(),
            automatic: change.automatic,
            door: change.door.clone(),
        };
        write_entry(sql, &entry, &act, *version, Some(change.id))?;
    } else {
        let applied = logged.kind == ApplicationKind::Redo;
        write_state(sql, change.id, applied, *version)?;
    }
    write_act(
        sql,
        *version,
        change.id,
        logged.kind,
        &act,
        Some(&logged.stamp),
    )?;
    for (position, (row, change)) in logged.rows.iter().zip(changes).enumerate() {
        let side = |side: &Option<Json>| side.as_ref().map(|side| side.get().to_owned());
        write_row(
            sql,
            *version,
            position,
            change,
            (side(&row.before), side(&row.after)),
        )?;
    }
    Ok(())
}

/// What was written of several applications that came together.
#[derive(Debug)]
pub struct Accepted {
    /// Those that are in the file now, in their order. Each has the budget after the last of them.
    pub applied: Vec<Applied>,
    /// Why the next one is not in it.
    pub stopped: Option<StoreError>,
}

impl Store {
    /// Writes the next application of the log of another machine, whole or not at all. It has to
    /// follow the last one here, to find each record as it says, and to leave a budget that adds up
    /// (R10).
    pub fn accept(&mut self, logged: &Logged) -> Result<Applied> {
        let mut budget = Budget::clone(&self.budget);
        let is_next = logged.version == budget.version + 1;
        #[cfg(debug_assertions)]
        let is_next = is_next || crate::is_left_out(crate::Rule::NextVersion);
        if !is_next {
            return Err(StoreError::NotNext {
                after: budget.version,
                came: logged.version,
            });
        }
        let changes: Vec<_> = (logged.rows.iter())
            .map(LoggedRow::change)
            .collect::<Result<_>>()?;
        self.expect(&changes, &Pending::new())?;
        let touched = budget.apply(&changes)?;
        budget.version = logged.version;

        let sql = Together::begin(&self.connection)?;
        write(&sql, logged, &changes)?;
        crate::write_all(&sql, &budget, &changes, &touched)?;
        sql.keep()?;

        self.take(Arc::new(budget), &changes);
        Ok(Applied {
            change: logged.change.id,
            kind: logged.kind,
            version: logged.version,
            changes,
            budget: self.budget(),
        })
    }

    /// The same for several that came together, in one transaction: the disk is waited for once. Each has
    /// a savepoint of its own, so one that does not fit leaves nothing of itself, and those before it stay.
    ///
    /// Without an answer none of them is in the file, and the budget is the one from before.
    pub fn accept_all(&mut self, all: &[Logged]) -> Result<Accepted> {
        let mut stopped = None;
        // Each of them leaves a whole budget, and nobody ever sees one but the last.
        let none = Arc::default();
        let applied = self.attempt(true, |store| {
            let mut applied = Vec::with_capacity(all.len());
            for logged in all {
                match store.accept(logged) {
                    Ok(one) => applied.push(Applied {
                        budget: Arc::clone(&none),
                        ..one
                    }),
                    // SQLite went back by itself, as on a full disk, and took those before it along.
                    Err(error) if store.connection.is_autocommit() => return Err(error),
                    Err(error) => {
                        stopped = Some(error);
                        break;
                    }
                }
            }
            Ok(applied)
        })??;
        let budget = self.budget();
        let applied = applied.into_iter().map(|one| Applied {
            budget: Arc::clone(&budget),
            ..one
        });
        Ok(Accepted {
            applied: applied.collect(),
            stopped,
        })
    }
}
