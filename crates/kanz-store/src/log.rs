//! The change log: what was done, when, by which door, and what it did to each record.

use kanz_core::{Change, Date, Entity, Id, Transaction, fold};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::numbers::REAL_NUMBERS_END;
use crate::schema::{WITH_IDENTITY, file_version};
use crate::{Last, Result, StoreError, Subject};

/// What History can be filtered by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

    pub(crate) fn read(word: &str) -> Result<Self> {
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
    pub operation: String,
    pub area: Area,
    pub did: String,
    pub reason: Option<String>,
    pub automatic: bool,
    /// Which way it came: app, api, mcp, cli.
    pub door: String,
}

/// One time a change is applied, undone or redone.
#[derive(Clone, Debug, Default)]
pub struct Act {
    /// Seconds since 1970.
    pub at: i64,
    /// The connected app that asked for it.
    pub connection: Option<Id>,
    /// The record it made or changed.
    pub record: Option<Id>,
    /// What it did to the balances, as JSON.
    pub effect: Option<String>,
    pub keyed: Option<Keyed>,
    /// Nothing for what the budget does itself.
    pub made: Option<Made>,
    pub asked: Option<Asked>,
}

/// When a person made a change, and which day it was then where they were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    /// Seconds since 1970, for a change that another device says the time of. Nothing for one that was
    /// saved as it was made: that is the moment it was saved.
    pub at: Option<i64>,
    pub on: Date,
}

/// What a write was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// As JSON.
    pub input: String,
    /// The data format of the input. 0 for one that is as the caller wrote it, with names and amounts
    /// as texts, and not exact (R18): the log had those once.
    pub format: i64,
}

/// The key of a write that may be sent again, and what the write asked, to know a retry from
/// another write with the same key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keyed {
    pub key: String,
    pub request: String,
}

/// An application as it was logged, without what it did to each record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplicationHead {
    pub version: u64,
    pub kind: ApplicationKind,
    pub at: i64,
    pub record: Option<Id>,
    pub effect: Option<String>,
    pub request: Option<String>,
    pub change: ChangeHead,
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
    /// When it was made, where it was made. Nothing for what the budget did itself, and for what is
    /// older than this is kept.
    pub made: Option<Made>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

    pub(crate) fn read(word: &str) -> Result<Self> {
        match word {
            "do" => Ok(Self::Do),
            "undo" => Ok(Self::Undo),
            "redo" => Ok(Self::Redo),
            other => Err(StoreError::Unreadable(format!("the application {other}"))),
        }
    }
}

/// One application of a change, with what it did.
#[derive(Clone, Debug)]
pub struct Application {
    pub version: u64,
    pub change: Id,
    pub kind: ApplicationKind,
    pub changes: Vec<Change>,
}

pub(crate) fn number(version: u64) -> i64 {
    i64::try_from(version).unwrap_or(i64::MAX)
}

pub(crate) fn read_version(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    row.get::<_, i64>(index)
        .map(|version| u64::try_from(version).unwrap_or(0))
}

/// `id` is the number it gets, the one after the highest when it is left out.
pub(crate) fn write_entry(
    sql: &Connection,
    entry: &Entry,
    act: &Act,
    version: u64,
    id: Option<Id>,
) -> Result<Id> {
    let search = match &entry.reason {
        Some(reason) => fold(&format!("{} {reason}", entry.did)),
        None => fold(&entry.did),
    };
    sql.prepare_cached(
        "INSERT INTO changes (at, operation, area, did, reason, automatic, door, connection_id,
             search, applied, version, id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, ?10, ?11)",
    )?
    .execute(params![
        act.at,
        entry.operation,
        entry.area.word(),
        entry.did,
        entry.reason,
        entry.automatic,
        entry.door,
        act.connection,
        search,
        number(version),
        id,
    ])?;
    Ok(sql.last_insert_rowid())
}

/// What was done, as a new application: it gets a stamp of its own.
pub fn write_application(
    sql: &Connection,
    version: u64,
    change: Id,
    kind: ApplicationKind,
    act: &Act,
    changes: &[Change],
) -> Result<()> {
    write_act(sql, version, change, kind, act, None)?;
    for (position, one) in changes.iter().enumerate() {
        let mut fields = serde_json::to_value(one)?;
        let mut side = |name: &str| match fields.get_mut(name).map(Value::take) {
            None | Some(Value::Null) => None,
            Some(record) => Some(record.to_string()),
        };
        write_row(sql, version, position, one, (side("before"), side("after")))?;
    }
    Ok(())
}

/// An application without its rows. `stamp` is the one another machine gave it, and a random one
/// without it.
pub(crate) fn write_act(
    sql: &Connection,
    version: u64,
    change: Id,
    kind: ApplicationKind,
    act: &Act,
    stamp: Option<&str>,
) -> Result<()> {
    sql.prepare_cached(
        "INSERT INTO applications (version, change_id, kind, at, connection_id, record_id, effect,
             idempotency_key, request, made_at, made_on, input, format, stamp)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
             coalesce(?14, lower(hex(randomblob(16)))))",
    )?
    .execute(params![
        number(version),
        change,
        kind.word(),
        act.at,
        act.connection,
        act.record,
        act.effect,
        act.keyed.as_ref().map(|keyed| &keyed.key),
        act.keyed.as_ref().map(|keyed| &keyed.request),
        act.made.and_then(|made| made.at),
        act.made.map(|made| made.on.to_string()),
        act.asked.as_ref().map(|asked| &asked.input),
        act.asked.as_ref().map(|asked| asked.format),
        stamp,
    ])?;
    Ok(())
}

/// What an application did to one record: the record before and after it, as JSON.
pub(crate) fn write_row(
    sql: &Connection,
    version: u64,
    position: usize,
    change: &Change,
    (before, after): (Option<String>, Option<String>),
) -> Result<()> {
    sql.prepare_cached(
        "INSERT INTO application_rows (version, position, entity, record_id, before, after)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        number(version),
        i64::try_from(position).unwrap_or(i64::MAX),
        entity_word(change.entity())?,
        change.id(),
        before,
        after,
    ])?;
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

pub(crate) fn read_change(
    entity: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> Result<Change> {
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

/// What an application did to one record.
pub(crate) fn row(
    sql: &Connection,
    version: u64,
    entity: Entity,
    id: Id,
) -> Result<Option<Change>> {
    let word = entity_word(entity)?;
    let mut statement = sql.prepare_cached(
        "SELECT before, after FROM application_rows
         WHERE entity = ?1 AND record_id = ?2 AND version = ?3",
    )?;
    let mut rows = statement.query(params![word, id, number(version)])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let before = row.get_ref(0)?.as_str_or_null().unwrap_or_default();
    let after = row.get_ref(1)?.as_str_or_null().unwrap_or_default();
    read_change(&word, before, after).map(Some)
}

/// What was done at once with the application at a version, in order. An undo that takes later changes
/// with it is several applications.
pub fn rows_of_all(sql: &Connection, version: u64) -> Result<Vec<Change>> {
    let mut first = version;
    let mut with_the_next = sql.prepare_cached(
        "SELECT 1 FROM applications a JOIN applications n ON n.version = a.version + 1
         WHERE a.version = ?1 AND a.kind = 'undo' AND n.kind = 'undo' AND a.at = n.at
             AND a.idempotency_key IS NULL",
    )?;
    while first > 1 && with_the_next.exists([number(first - 1)])? {
        first -= 1;
    }
    let mut changes = Vec::new();
    for version in first..=version {
        changes.extend(rows(sql, version)?);
    }
    Ok(changes)
}

/// A transaction as the budget added it by itself, whatever was done to it since. Nothing when a
/// person entered it.
pub fn added_by_itself(sql: &Connection, transaction: Id) -> Result<Option<Transaction>> {
    let after: Option<String> = sql
        .prepare_cached(
            "SELECT r.after FROM application_rows r
             JOIN applications a ON a.version = r.version
             JOIN changes c ON c.id = a.change_id
             WHERE r.entity = 'transaction' AND r.record_id = ?1 AND r.before IS NULL
                 AND c.automatic AND a.kind = 'do'",
        )?
        .query_row([transaction], |row| row.get(0))
        .optional()?;
    Ok(after.as_deref().map(serde_json::from_str).transpose()?)
}

/// The columns [`read_head`] expects, of the table of changes.
const HEAD: &str = "c.id, c.at, c.operation, c.area, c.did, c.reason, c.automatic, c.door,
     c.connection_id, c.applied, c.version,
     (SELECT f.made_at FROM applications f WHERE f.change_id = c.id ORDER BY f.version LIMIT 1),
     (SELECT f.made_on FROM applications f WHERE f.change_id = c.id ORDER BY f.version LIMIT 1)";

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
        made: read_made(row, 11, 12)?,
    })
}

pub(crate) fn read_made(row: &Row<'_>, at: usize, on: usize) -> Result<Option<Made>> {
    let day: Option<String> = row.get(on)?;
    let day = day.map(|day| {
        let unreadable = |_| StoreError::Unreadable(format!("the day {day}"));
        day.parse().map_err(unreadable)
    });
    let at = row.get(at)?;
    Ok(day.transpose()?.map(|on| Made { at, on }))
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

/// Applications from the rest of a query, after `FROM applications a`.
fn application_heads(
    sql: &Connection,
    rest: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<ApplicationHead>> {
    let mut statement = sql.prepare_cached(&format!(
        "SELECT {HEAD}, a.version, a.kind, a.at, a.record_id, a.effect, a.request
         FROM applications a JOIN changes c ON c.id = a.change_id {rest}"
    ))?;
    let mut rows = statement.query(params)?;
    let mut heads = Vec::new();
    while let Some(row) = rows.next()? {
        heads.push(ApplicationHead {
            change: read_head(row)?,
            version: read_version(row, 13)?,
            kind: ApplicationKind::read(row.get_ref(14)?.as_str().unwrap_or_default())?,
            at: row.get(15)?,
            record: row.get(16)?,
            effect: row.get(17)?,
            request: row.get(18)?,
        });
    }
    Ok(heads)
}

/// What was done at a version.
pub fn application(sql: &Connection, version: u64) -> Result<ApplicationHead> {
    application_heads(sql, "WHERE a.version = ?1", [number(version)])?
        .pop()
        .ok_or_else(|| StoreError::Unreadable(format!("the version {version}")))
}

/// What was done with a key, for a write that is sent again.
pub fn by_key(sql: &Connection, key: &str) -> Result<Option<ApplicationHead>> {
    Ok(application_heads(sql, "WHERE a.idempotency_key = ?1", [key])?.pop())
}

/// The first time a change was applied.
pub fn first_of(sql: &Connection, change: Id) -> Result<Option<ApplicationHead>> {
    Ok(application_heads(
        sql,
        "WHERE a.change_id = ?1 ORDER BY a.version LIMIT 1",
        [change],
    )?
    .pop())
}

/// The applications after a version, oldest first, as far as there are at most `limit`. `None`
/// when there are more.
pub fn after(sql: &Connection, version: u64, limit: u32) -> Result<Option<Vec<ApplicationHead>>> {
    let heads = application_heads(
        sql,
        "WHERE a.version > ?1 ORDER BY a.version LIMIT ?2",
        params![number(version), limit + 1],
    )?;
    let fits = u32::try_from(heads.len()).is_ok_and(|count| count <= limit);
    Ok(fits.then_some(heads))
}

/// What is kept of an application for another machine that has the same budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// Two files that have the same one at a version have the same history up to it (R6).
    pub stamp: String,
    pub made: Option<Made>,
    pub asked: Option<Asked>,
}

/// Nothing when there is no such version.
pub fn origin(sql: &Connection, version: u64) -> Result<Option<Origin>> {
    let mut statement = sql.prepare_cached(
        "SELECT stamp, made_at, made_on, input, format FROM applications WHERE version = ?1",
    )?;
    let mut rows = statement.query([number(version)])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    Ok(Some(Origin {
        stamp: row.get(0)?,
        made: read_made(row, 1, 2)?,
        asked: Option::zip(row.get(3)?, row.get(4)?).map(|(input, format)| Asked { input, format }),
    }))
}

/// The last version that a file has, for one that is not open as a budget. Nothing when none was started.
pub(crate) fn last(sql: &Connection) -> Result<Option<Last>> {
    let last = "SELECT version, stamp FROM applications ORDER BY version DESC LIMIT 1";
    let last = sql.query_row(last, [], |row| {
        Ok(Last {
            version: read_version(row, 0)?,
            stamp: row.get(1)?,
        })
    });
    Ok(last.optional()?)
}

/// The stamp of the first version in a budget file of any version, as this version of Kanz has it.
/// Two files with another one are of two budgets (R6). Nothing when no budget was started in it.
pub fn first_stamp(sql: &Connection) -> Result<Option<String>> {
    let stamp = if file_version(sql)? < WITH_IDENTITY {
        // What `0004` makes of it.
        "version || '-' || at"
    } else {
        "stamp"
    };
    let first = format!("SELECT {stamp} FROM applications WHERE version = 1");
    Ok(sql.query_row(&first, [], |row| row.get(0)).optional()?)
}

/// How many changes a connected app made since a moment.
pub fn made_since(sql: &Connection, connection: Id, at: i64) -> Result<u32> {
    Ok(sql
        .prepare_cached("SELECT count(*) FROM applications WHERE connection_id = ?1 AND at > ?2")?
        .query_row(params![connection, at], |row| row.get(0))?)
}

/// Which changes to list.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub area: Option<Area>,
    /// Words of the sentence or the reason.
    pub text: String,
    /// From this moment on and before that one, in seconds since 1970.
    pub between: Option<(i64, i64)>,
    pub limit: u32,
    pub offset: u32,
}

/// How many changes there are of each area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AreaCounts {
    pub transactions: u32,
    pub budget: u32,
    pub accounts: u32,
}

impl AreaCounts {
    fn add(&mut self, area: Area, count: u32) {
        *match area {
            Area::Transactions => &mut self.transactions,
            Area::Budget => &mut self.budget,
            Area::Accounts => &mut self.accounts,
        } += count;
    }
}

/// What a change is found by.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Word {
    id: Id,
    at: i64,
    area: Area,
    /// What it did and why, folded.
    search: Box<str>,
}

/// The words of every change, in memory, in the order of their numbers. A change keeps its words for
/// good, undone or not, so there are only new ones to read from the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words(Vec<Word>);

impl Words {
    pub fn load(sql: &Connection) -> Result<Self> {
        let mut words = Self::default();
        words.catch_up(sql)?;
        Ok(words)
    }

    /// Reads the changes made since the last time.
    pub fn catch_up(&mut self, sql: &Connection) -> Result<()> {
        let last = self.0.last().map_or(0, |word| word.id);
        let mut statement = sql
            .prepare_cached("SELECT id, at, area, search FROM changes WHERE id > ?1 ORDER BY id")?;
        let mut rows = statement.query([last])?;
        while let Some(row) = rows.next()? {
            self.0.push(Word {
                id: row.get(0)?,
                at: row.get(1)?,
                area: Area::read(row.get_ref(2)?.as_str().unwrap_or_default())?,
                search: row.get(3)?,
            });
        }
        Ok(())
    }

    /// Those the file has at the version this connection reads. Another one may have read later
    /// ones.
    fn of(&mut self, sql: &Connection) -> Result<&[Word]> {
        self.catch_up(sql)?;
        let newest: Option<Id> = sql
            .prepare_cached("SELECT max(id) FROM changes")?
            .query_row([], |row| row.get(0))?;
        let end = self.0.partition_point(|word| Some(word.id) <= newest);
        Ok(&self.0[..end])
    }
}

/// Where a change was made first.
const FIRST: &str =
    "(SELECT f.version FROM applications f WHERE f.change_id = c.id ORDER BY f.version LIMIT 1)";

/// The changes that only an `offline.db` has, the last one first, and none in `kanz.db`. They go by the order in
/// which they are made there: one that a person kept is made last, and has the number that it had before (R20 in
/// `docs/architecture/sync.md`). Every other change has a number that is higher than all before it.
fn made_here(sql: &Connection, area: Option<Area>, (from, to): (i64, i64)) -> Result<Vec<Id>> {
    let ids = sql
        .prepare_cached(&format!(
            "SELECT c.id FROM changes c
             WHERE c.id > ?1 AND (?2 IS NULL OR c.area = ?2) AND c.at >= ?3 AND c.at < ?4
             ORDER BY {FIRST} DESC"
        ))?
        .query_map(
            params![REAL_NUMBERS_END, area.map(Area::word), from, to],
            |row| row.get(0),
        )?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

/// These changes, in this order.
fn in_order(sql: &Connection, ids: &[Id]) -> Result<Vec<ChangeHead>> {
    let ids = serde_json::to_string(ids).unwrap_or_default();
    let rest = "JOIN json_each(?1) j ON j.value = c.id ORDER BY j.key";
    heads(sql, rest, [ids])
}

/// Changes, newest first, with how many of each area the rest of the listing leaves.
pub fn list(
    sql: &Connection,
    words: &mut Words,
    listing: &Listing,
) -> Result<(Vec<ChangeHead>, AreaCounts)> {
    let mut counts = AreaCounts::default();
    let text = fold(&listing.text);
    let (from, to) = listing.between.unwrap_or((i64::MIN, i64::MAX));
    if text.is_empty() {
        // The index alone answers this, when there is no time in it.
        let within = match listing.between {
            Some(_) => "WHERE at >= ?1 AND at < ?2",
            None => "WHERE ?1 < ?2",
        };
        let mut statement = sql.prepare_cached(&format!(
            "SELECT area, count(*) FROM changes {within} GROUP BY area"
        ))?;
        let mut rows = statement.query([from, to])?;
        while let Some(row) = rows.next()? {
            let area = Area::read(row.get_ref(0)?.as_str().unwrap_or_default())?;
            counts.add(area, row.get(1)?);
        }
        let here = made_here(sql, listing.area, (from, to))?;
        let of_here = here.iter().skip(listing.offset as usize);
        let of_here: Vec<_> = of_here.take(listing.limit as usize).copied().collect();
        let mut found = match of_here.is_empty() {
            true => Vec::new(),
            false => in_order(sql, &of_here)?,
        };
        let skipped = u32::try_from(here.len()).unwrap_or(u32::MAX);
        found.extend(heads(
            sql,
            "WHERE (?1 IS NULL OR c.area = ?1) AND c.at >= ?4 AND c.at < ?5 AND c.id <= ?6
             ORDER BY c.id DESC LIMIT ?2 OFFSET ?3",
            params![
                listing.area.map(Area::word),
                listing.limit - u32::try_from(of_here.len()).unwrap_or(listing.limit),
                listing.offset.saturating_sub(skipped),
                from,
                to,
                REAL_NUMBERS_END
            ],
        )?);
        return Ok((found, counts));
    }
    // Once over the words, for the counts and the page together.
    let looked_for = memchr::memmem::Finder::new(&text);
    let shown = listing.offset..listing.offset.saturating_add(listing.limit);
    let (mut seen, mut page) = (0, Vec::<Id>::new());
    let here = made_here(sql, None, (i64::MIN, i64::MAX))?;
    let words = words.of(sql)?;
    let (before, _) = words.split_at(words.partition_point(|word| word.id <= REAL_NUMBERS_END));
    let of_here = here.iter().filter_map(|id| {
        let at = words.binary_search_by_key(id, |word| word.id);
        at.ok().map(|at| &words[at])
    });
    for word in of_here.chain(before.iter().rev()) {
        let within = word.at >= from && word.at < to;
        if !within || looked_for.find(word.search.as_bytes()).is_none() {
            continue;
        }
        counts.add(word.area, 1);
        if listing.area.is_none_or(|wanted| wanted == word.area) {
            if shown.contains(&seen) {
                page.push(word.id);
            }
            seen += 1;
        }
    }
    Ok((in_order(sql, &page)?, counts))
}

/// When the first change was made.
pub fn began(sql: &Connection) -> Result<Option<i64>> {
    Ok(sql
        .prepare_cached("SELECT at FROM changes ORDER BY id LIMIT 1")?
        .query_row([], |row| row.get(0))
        .optional()?)
}

/// When the last version was saved.
pub fn last_saved(sql: &Connection) -> Result<Option<i64>> {
    Ok(sql
        .prepare_cached("SELECT at FROM applications ORDER BY version DESC LIMIT 1")?
        .query_row([], |row| row.get(0))
        .optional()?)
}

/// The change an undo takes back when none is named, or the one a redo puts back. An undo takes back what was
/// made last: see [`made_here`].
pub fn latest(sql: &Connection, applied: bool) -> Result<Option<ChangeHead>> {
    if applied {
        let rest = format!(
            "WHERE c.id > ?1 AND c.applied = 1 AND c.automatic = 0 ORDER BY {FIRST} DESC LIMIT 1"
        );
        let here = heads(sql, &rest, [REAL_NUMBERS_END])?.pop();
        if here.is_some() {
            return Ok(here);
        }
    }
    let rest = if applied {
        "WHERE c.applied = 1 AND c.automatic = 0 ORDER BY c.id DESC LIMIT 1"
    } else {
        "WHERE c.applied = 0 ORDER BY c.version DESC LIMIT 1"
    };
    Ok(heads(sql, rest, [])?.pop())
}

/// The versions at which a change was done, undone and redone, in order.
pub fn versions(sql: &Connection, change: Id) -> Result<Vec<u64>> {
    let versions = sql
        .prepare_cached("SELECT version FROM applications WHERE change_id = ?1 ORDER BY version")?
        .query_map([change], |row| read_version(row, 0))?
        .collect::<Result<_, _>>()?;
    Ok(versions)
}

/// Whether a change stood at a version: made by then, and not undone.
pub fn stood_at(sql: &Connection, change: Id, version: u64) -> Result<bool> {
    let stood = sql
        .prepare_cached(
            "SELECT kind <> 'undo' FROM applications WHERE change_id = ?1 AND version <= ?2
             ORDER BY version DESC LIMIT 1",
        )?
        .query_row(params![change, number(version)], |row| row.get(0))
        .optional()?;
    Ok(stood.unwrap_or(false))
}

/// The changes that touched one of these records after a version and up to another, newest first.
pub fn touched_between(
    sql: &Connection,
    changes: &[Change],
    after: u64,
    until: u64,
) -> Result<Vec<ChangeHead>> {
    let mut since = Vec::new();
    for change in changes {
        let (entity, id) = (change.entity(), change.id());
        since.extend(touching_between(sql, entity, id, after, until)?);
    }
    newest_first(sql, since)
}

/// Which change touched a record first, at which version, and whether it did so when it was made, undone or
/// redone.
pub(crate) fn first_touch(
    sql: &Connection,
    entity: Entity,
    id: Id,
) -> Result<Option<(Id, u64, ApplicationKind)>> {
    touch(
        sql,
        entity,
        id,
        "SELECT a.change_id, a.version, a.kind FROM application_rows r
         JOIN applications a ON a.version = r.version
         WHERE r.entity = ?1 AND r.record_id = ?2 ORDER BY r.version LIMIT 1",
    )
}

/// The same for the change that touched a record last.
pub(crate) fn last_touch(
    sql: &Connection,
    entity: Entity,
    id: Id,
) -> Result<Option<(Id, u64, ApplicationKind)>> {
    touch(
        sql,
        entity,
        id,
        "SELECT a.change_id, a.version, a.kind FROM application_rows r
         JOIN applications a ON a.version = r.version
         WHERE r.entity = ?1 AND r.record_id = ?2 ORDER BY r.version DESC LIMIT 1",
    )
}

fn touch(
    sql: &Connection,
    entity: Entity,
    id: Id,
    query: &str,
) -> Result<Option<(Id, u64, ApplicationKind)>> {
    let touch = sql
        .prepare_cached(query)?
        .query_row(params![entity_word(entity)?, id], |row| {
            Ok((row.get(0)?, read_version(row, 1)?, row.get::<_, String>(2)?))
        })
        .optional()?;
    touch
        .map(|(change, version, kind)| Ok((change, version, ApplicationKind::read(&kind)?)))
        .transpose()
}

/// The changes that touched a record after a version.
pub fn touching(sql: &Connection, entity: Entity, id: Id, version: u64) -> Result<Vec<Id>> {
    touching_between(sql, entity, id, version, u64::MAX)
}

fn touching_between(
    sql: &Connection,
    entity: Entity,
    id: Id,
    after: u64,
    until: u64,
) -> Result<Vec<Id>> {
    let (after, until) = (number(after), number(until));
    let changes = sql
        .prepare_cached(
            "SELECT a.change_id FROM application_rows r
             JOIN applications a ON a.version = r.version
             WHERE r.entity = ?1 AND r.record_id = ?2 AND r.version > ?3 AND r.version <= ?4",
        )?
        .query_map(params![entity_word(entity)?, id, after, until], |row| {
            row.get(0)
        })?
        .collect::<Result<_, _>>()?;
    Ok(changes)
}

/// One time somebody did something to a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Later {
    pub version: u64,
    pub change: Id,
    /// The key it was sent with. An undo that takes later changes with it is several applications, and
    /// all have the key of the last one here. Nothing for what is older than the keys of every write.
    pub key: Option<String>,
}

/// What was done after a version to records that `which` finds in the rows `r`. What the budget did by
/// itself is left out (R25).
fn later(sql: &Connection, which: &str, params: impl rusqlite::Params) -> Result<Vec<Later>> {
    let later = sql
        .prepare_cached(&format!(
            "SELECT DISTINCT a.version, a.change_id, coalesce(a.idempotency_key, (
                 SELECT n.idempotency_key FROM applications n
                 WHERE n.version > a.version AND n.idempotency_key IS NOT NULL
                 ORDER BY n.version LIMIT 1))
             FROM application_rows r
             JOIN applications a ON a.version = r.version
             JOIN changes c ON c.id = a.change_id
             WHERE r.version > ?1 AND {which} AND NOT (c.automatic AND a.kind = 'do')"
        ))?
        .query_map(params, |row| {
            Ok(Later {
                version: read_version(row, 0)?,
                change: row.get(1)?,
                key: row.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(later)
}

/// What somebody did to something after a version.
pub fn done_to(sql: &Connection, on: Subject, after: u64) -> Result<Vec<Later>> {
    if let Some((entity, id)) = on.record() {
        let which = "r.entity = ?2 AND r.record_id = ?3";
        return later(sql, which, params![number(after), entity_word(entity)?, id]);
    }
    let which = "r.entity = 'transaction' AND ?2 IN (json_extract(r.before, '$.account'),
         json_extract(r.after, '$.account'))";
    later(sql, which, params![number(after), on.number()])
}

/// The same by its version. Nothing when the budget did it by itself.
pub fn done_at(sql: &Connection, version: u64) -> Result<Option<Later>> {
    let which = "r.version = ?1 + 1";
    Ok(later(sql, which, [number(version) - 1])?.pop())
}

/// These changes as they are now, each of them once.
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
        sql.prepare("SELECT version, change_id, kind FROM applications ORDER BY version")?;
    let mut found = statement.query([])?;
    while let Some(row) = found.next()? {
        let version = read_version(row, 0)?;
        each(Application {
            version,
            change: row.get(1)?,
            kind: ApplicationKind::read(row.get_ref(2)?.as_str().unwrap_or_default())?,
            changes: rows(sql, version)?,
        })?;
    }
    Ok(())
}
