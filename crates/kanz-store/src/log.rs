//! The change log: what was done, when, by which door, and what it did to each record.

use kanz_core::{Change, Entity, Id};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Result, StoreError};

/// What History can be filtered by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Transactions,
    Budget,
    Accounts,
}

impl Area {
    pub fn word(self) -> &'static str {
        match self {
            Self::Transactions => "transactions",
            Self::Budget => "budget",
            Self::Accounts => "accounts",
        }
    }

    fn read(word: &str) -> Result<Self> {
        match word {
            "transactions" => Ok(Self::Transactions),
            "budget" => Ok(Self::Budget),
            "accounts" => Ok(Self::Accounts),
            other => Err(StoreError::Unreadable(format!("the area {other}"))),
        }
    }
}

/// What the log keeps about a change beside its rows.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Seconds since 1970.
    pub at: i64,
    pub operation: String,
    pub area: Area,
    pub did: String,
    pub reason: Option<String>,
    pub automatic: bool,
    pub door: String,
    pub connection: Option<Id>,
    /// Of a write that may be sent again.
    pub key: Option<String>,
    /// What the write asked, to know a retry from another write with the same key.
    pub request: Option<String>,
}

/// A change as History lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeHead {
    pub id: Id,
    pub at: i64,
    pub operation: String,
    pub area: Area,
    pub did: String,
    pub reason: Option<String>,
    pub automatic: bool,
    pub door: String,
    pub connection: Option<Id>,
    /// False when it is undone.
    pub applied: bool,
    /// The version of its latest application.
    pub version: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationKind {
    Do,
    Undo,
    Redo,
}

impl ApplicationKind {
    fn word(self) -> &'static str {
        match self {
            Self::Do => "do",
            Self::Undo => "undo",
            Self::Redo => "redo",
        }
    }
}

/// One application of a change, with what it did.
#[derive(Clone, Debug)]
pub struct Application {
    pub version: u64,
    pub change: Id,
    pub changes: Vec<Change>,
}

pub(crate) fn number(version: u64) -> i64 {
    i64::try_from(version).unwrap_or(i64::MAX)
}

fn read_version(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    row.get::<_, i64>(index)
        .map(|version| u64::try_from(version).unwrap_or(0))
}

pub fn write_entry(sql: &Connection, entry: &Entry, version: u64) -> Result<Id> {
    sql.prepare_cached(
        "INSERT INTO changes (at, operation, area, did, reason, automatic, door, connection_id,
             idempotency_key, request, applied, version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, ?11)",
    )?
    .execute(params![
        entry.at,
        entry.operation,
        entry.area.word(),
        entry.did,
        entry.reason,
        entry.automatic,
        entry.door,
        entry.connection,
        entry.key,
        entry.request,
        number(version),
    ])?;
    Ok(sql.last_insert_rowid())
}

pub fn write_application(
    sql: &Connection,
    version: u64,
    change: Id,
    kind: ApplicationKind,
    at: i64,
    changes: &[Change],
) -> Result<()> {
    sql.prepare_cached(
        "INSERT INTO applications (version, change_id, kind, at) VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![number(version), change, kind.word(), at])?;
    let mut insert = sql.prepare_cached(
        "INSERT INTO application_rows (version, position, entity, record_id, before, after)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (position, one) in changes.iter().enumerate() {
        let mut fields = serde_json::to_value(one)?;
        let mut side = |name: &str| match fields.get_mut(name).map(Value::take) {
            None | Some(Value::Null) => None,
            Some(record) => Some(record.to_string()),
        };
        let (before, after) = (side("before"), side("after"));
        insert.execute(params![
            number(version),
            i64::try_from(position).unwrap_or(i64::MAX),
            entity_word(one.entity())?,
            one.id(),
            before,
            after,
        ])?;
    }
    Ok(())
}

/// Marks a change undone or applied again.
pub fn write_state(sql: &Connection, change: Id, applied: bool, version: u64) -> Result<()> {
    sql.prepare_cached("UPDATE changes SET applied = ?2, version = ?3 WHERE id = ?1")?
        .execute(params![change, applied, number(version)])?;
    Ok(())
}

pub(crate) fn entity_word(entity: Entity) -> Result<String> {
    match serde_json::to_value(entity)? {
        Value::String(word) => Ok(word),
        other => Err(StoreError::Unreadable(other.to_string())),
    }
}

fn read_change(entity: &str, before: Option<&str>, after: Option<&str>) -> Result<Change> {
    let side = |text: Option<&str>| text.map_or(Ok(Value::Null), serde_json::from_str);
    Ok(serde_json::from_value(
        json!({ "entity": entity, "before": side(before)?, "after": side(after)? }),
    )?)
}

/// What an application did, in order.
pub fn rows(sql: &Connection, version: u64) -> Result<Vec<Change>> {
    let mut statement = sql.prepare_cached(
        "SELECT entity, before, after FROM application_rows WHERE version = ?1 ORDER BY position",
    )?;
    let mut rows = statement.query([number(version)])?;
    let mut changes = Vec::new();
    while let Some(row) = rows.next()? {
        changes.push(read_change(
            row.get_ref(0)?.as_str().unwrap_or_default(),
            row.get_ref(1)?.as_str_or_null().unwrap_or_default(),
            row.get_ref(2)?.as_str_or_null().unwrap_or_default(),
        )?);
    }
    Ok(changes)
}

/// The columns [`read_head`] expects, of the table of changes.
const HEAD: &str = "c.id, c.at, c.operation, c.area, c.did, c.reason, c.automatic, c.door,
     c.connection_id, c.applied, c.version";

fn read_head(row: &Row<'_>) -> Result<ChangeHead> {
    Ok(ChangeHead {
        id: row.get(0)?,
        at: row.get(1)?,
        operation: row.get(2)?,
        area: Area::read(row.get_ref(3)?.as_str().unwrap_or_default())?,
        did: row.get(4)?,
        reason: row.get(5)?,
        automatic: row.get(6)?,
        door: row.get(7)?,
        connection: row.get(8)?,
        applied: row.get(9)?,
        version: read_version(row, 10)?,
    })
}

/// Changes from the rest of a query, after `FROM changes c`.
pub fn heads(
    sql: &Connection,
    rest: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<ChangeHead>> {
    let mut statement = sql.prepare_cached(&format!("SELECT {HEAD} FROM changes c {rest}"))?;
    let mut rows = statement.query(params)?;
    let mut heads = Vec::new();
    while let Some(row) = rows.next()? {
        heads.push(read_head(row)?);
    }
    Ok(heads)
}

pub fn head(sql: &Connection, change: Id) -> Result<ChangeHead> {
    heads(sql, "WHERE c.id = ?1", [change])?
        .pop()
        .ok_or(StoreError::UnknownChange(change))
}

pub fn by_key(sql: &Connection, key: &str) -> Result<Option<(ChangeHead, String)>> {
    let found: Option<(Id, Option<String>)> = sql
        .prepare_cached("SELECT id, request FROM changes WHERE idempotency_key = ?1")?
        .query_row([key], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    found
        .map(|(id, request)| Ok((head(sql, id)?, request.unwrap_or_default())))
        .transpose()
}

/// The changes that touched one of these records after a version, newest first.
pub fn touched_since(
    sql: &Connection,
    changes: &[Change],
    version: u64,
) -> Result<Vec<ChangeHead>> {
    let mut since = Vec::new();
    for change in changes {
        since.extend(touching(sql, change.entity(), change.id(), version)?);
    }
    newest_first(sql, since)
}

/// The changes that touched a record after a version.
pub fn touching(sql: &Connection, entity: Entity, id: Id, version: u64) -> Result<Vec<Id>> {
    let changes = sql
        .prepare_cached(
            "SELECT a.change_id FROM application_rows r
             JOIN applications a ON a.version = r.version
             WHERE r.entity = ?1 AND r.record_id = ?2 AND r.version > ?3",
        )?
        .query_map(params![entity_word(entity)?, id, number(version)], |row| {
            row.get(0)
        })?
        .collect::<Result<_, _>>()?;
    Ok(changes)
}

pub fn newest_first(sql: &Connection, mut changes: Vec<Id>) -> Result<Vec<ChangeHead>> {
    changes.sort_unstable();
    changes.dedup();
    let mut heads: Vec<_> = changes
        .into_iter()
        .map(|change| head(sql, change))
        .collect::<Result<_>>()?;
    heads.sort_by_key(|head| std::cmp::Reverse(head.version));
    Ok(heads)
}

/// Every application of the log, from the first.
pub fn applications(
    sql: &Connection,
    mut each: impl FnMut(Application) -> Result<()>,
) -> Result<()> {
    let mut statement =
        sql.prepare("SELECT version, change_id FROM applications ORDER BY version")?;
    let mut found = statement.query([])?;
    while let Some(row) = found.next()? {
        let version = read_version(row, 0)?;
        each(Application {
            version,
            change: row.get(1)?,
            changes: rows(sql, version)?,
        })?;
    }
    Ok(())
}
