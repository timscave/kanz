//! Two histories of one budget that went apart: the one of the file here, and the one of the file that takes
//! its place (R44 and R45 in `docs/architecture/sync.md`). An old main server that comes back has changes
//! that nobody else has, and so has a copy that was further than a restored backup.
//!
//! **A real number means the same in both up to the last version that both have with the same stamp.** After
//! it each gave the same numbers to other things. So what was made after it here gets temporary numbers, in
//! every change that still can be made, and a change that nobody else has goes into the list of conflicts.

use std::collections::{BTreeMap, BTreeSet};

use kanz_core::{Change, Entity, Id, made};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::conflicts::{last_place, take_out};
use crate::log::{self, ApplicationKind, number, read_version};
use crate::numbers::{Numbered, pair, read_given, real, undo_the_pairs, write_given, write_next};
use crate::queue::read_rows;
use crate::touches::write_touches;
use crate::undo::did_before;
use crate::{
    Asks, Given, Last, Numbers, QueueRow, REAL_NUMBERS_END, Result, RowState, Subject, Touch, Why,
};

/// What a number is the number of. A record has a number of its own among all four kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Of {
    Record,
    Change,
}

/// Other numbers for those in an input.
pub type Renumbered = BTreeMap<(Of, Id), Id>;

/// A change that only the budget has which goes, as its log says it.
pub struct OnlyHere<'a> {
    pub kind: ApplicationKind,
    /// The operation that made the change, also when this is an undo of it.
    pub operation: &'a str,
    pub did: &'a str,
    /// What was asked. Nothing for what is older than this is kept.
    pub asked: Option<&'a log::Asked>,
    /// What it did to each record.
    pub changes: &'a [Change],
    /// What the change did that an undo or a redo is about.
    pub takes_back: &'a [Change],
}

/// The same as the queue has it.
pub struct AsQueued {
    pub operation: String,
    pub did: String,
    /// In the data format of this version, with what it touches. Nothing when it cannot be read.
    pub asks: Option<(Asks, Vec<Touch>)>,
}

/// What an input means. `kanz-commands` knows the operations, and this crate does not.
pub trait Inputs {
    /// The temporary numbers in the input of a row.
    fn uses(&self, row: &QueueRow) -> BTreeSet<Id>;
    fn as_queued(&self, change: &OnlyHere<'_>) -> AsQueued;
    /// Every number in an input. Nothing when it cannot be read.
    fn numbers(&self, asks: &Asks) -> Option<BTreeSet<(Of, Id)>>;
    /// An input with other numbers. One that is not in `now` stays as it is.
    fn renumbered(&self, asks: &Asks, now: &Renumbered) -> Option<String>;
    /// The same for what a change did to the balances.
    fn effect(&self, effect: &str, now: &Renumbered) -> String;
}

/// What made something after the last common version.
struct Maker {
    /// Its place in [`Apart::later`].
    by: usize,
    what: Numbered,
    place: usize,
}

/// What was done at once after the last common version. An undo that takes later changes with it is several
/// applications, and the last one says what was asked.
struct Later {
    /// `old/<stamp>` for what has none: what the budget did by itself, and what is older than the keys of
    /// every write.
    key: String,
    /// The version it has here, and in the file that comes.
    version: u64,
    there: Option<u64>,
    /// What it did, when nobody else has it and a person has to say whether it is wanted.
    only_here: Option<Did>,
}

/// All that the log here has of something that nobody else has.
struct Did {
    head: log::ApplicationHead,
    asked: Option<log::Asked>,
    made_at: i64,
    made_on: String,
    changes: Vec<Change>,
    takes_back: Vec<Change>,
}

/// The moment that somebody made a change, and the day it was then.
fn made_when(sql: &Connection, version: u64) -> Result<(i64, String)> {
    let says = "SELECT coalesce(made_at, at), coalesce(made_on, date(at, 'unixepoch'))
         FROM applications WHERE version = ?1";
    let when = |row: &Row<'_>| Ok((row.get(0)?, row.get(1)?));
    Ok(sql.query_row(says, [number(version)], when)?)
}

impl Did {
    fn read(sql: &Connection, first: u64, version: u64) -> Result<Self> {
        let head = log::application(sql, version)?;
        let (made_at, made_on) = made_when(sql, version)?;
        let mut changes = Vec::new();
        for version in first..=version {
            changes.extend(log::rows(sql, version)?);
        }
        Ok(Self {
            asked: log::origin(sql, version)?.and_then(|origin| origin.asked),
            made_at,
            made_on,
            changes,
            takes_back: match head.kind {
                ApplicationKind::Do => Vec::new(),
                ApplicationKind::Undo | ApplicationKind::Redo => {
                    did_before(sql, head.change.id, version)?
                }
            },
            head,
        })
    }
}

/// The file here beside the one that comes. All of it is read before anything is written.
pub(crate) struct Apart {
    /// The last version that both have with the same stamp, and 0 for none.
    common: u64,
    /// The first numbers that were given after it.
    first_record: Id,
    first_change: Id,
    later: Vec<Later>,
    makers: BTreeMap<(Of, Id), Maker>,
    /// Whether the file here has the last version that `queue.db` knows of.
    has_the_last: bool,
}

fn stamp(sql: &Connection, version: u64) -> Result<Option<String>> {
    Ok(log::origin(sql, version)?.map(|origin| origin.stamp))
}

fn has(sql: &Connection, last: &Last) -> Result<bool> {
    Ok(stamp(sql, last.version)?.as_ref() == Some(&last.stamp))
}

fn last_version(sql: &Connection) -> Result<u64> {
    let last = "SELECT coalesce(max(version), 0) FROM applications";
    Ok(sql.query_row(last, [], |row| read_version(row, 0))?)
}

/// The version at which a file has a key.
pub(crate) fn version_of(sql: &Connection, key: &str) -> Result<Option<u64>> {
    Ok(sql
        .prepare_cached("SELECT version FROM applications WHERE idempotency_key = ?1")?
        .query_row([key], |row| read_version(row, 0))
        .optional()?)
}

/// Two files with the same stamp at a version have the same history up to it (R6), so it is looked for by
/// halves.
fn common(here: &Connection, there: &Connection) -> Result<u64> {
    let (mut same, mut other) = (0, last_version(here)?.min(last_version(there)?) + 1);
    while other - same > 1 {
        let middle = same + (other - same) / 2;
        let one = stamp(here, middle)?;
        match one.is_some() && one == stamp(there, middle)? {
            true => same = middle,
            false => other = middle,
        }
    }
    Ok(same)
}

impl Apart {
    /// Reads the file here. Nothing when it is of another budget. After a restored backup nothing that it took
    /// away comes back by itself (R45), so nothing is said of that then.
    pub(crate) fn read(
        here: &Connection,
        there: &Connection,
        last: Option<&Last>,
        is_a_backup: bool,
    ) -> Result<Option<Self>> {
        let identity = |sql: &Connection| -> Result<String> {
            Ok(sql.query_row("SELECT identity FROM budget", [], |row| row.get(0))?)
        };
        if identity(here)? != identity(there)? {
            return Ok(None);
        }
        let common = common(here, there)?;
        // Numbers only go up, so those after these were given later.
        let next = |says: &str| -> Result<Id> {
            Ok(here.query_row(says, [number(common)], |row| row.get(0))?)
        };
        let mut apart = Self {
            common,
            first_record: next(
                "SELECT coalesce(max(record_id), 0) + 1 FROM application_rows
                 WHERE version <= ?1 AND entity IN ('account', 'group', 'category', 'transaction')",
            )?,
            first_change: next(
                "SELECT coalesce(max(change_id), 0) + 1 FROM applications WHERE version <= ?1",
            )?,
            later: Vec::new(),
            makers: BTreeMap::new(),
            has_the_last: last.map_or(Ok(true), |last| has(here, last))?,
        };
        let mut later = here.prepare(
            "SELECT a.version, a.kind, a.idempotency_key, a.stamp, a.made_on IS NOT NULL, a.change_id,
                 c.automatic
             FROM applications a JOIN changes c ON c.id = a.change_id
             WHERE a.version > ?1 ORDER BY a.version",
        )?;
        let mut rows = later.query([number(common)])?;
        let mut first = None;
        while let Some(row) = rows.next()? {
            let version = read_version(row, 0)?;
            let kind = ApplicationKind::read(row.get_ref(1)?.as_str().unwrap_or_default())?;
            let key: Option<String> = row.get(2)?;
            let (stamp, has_a_day): (String, bool) = (row.get(3)?, row.get(4)?);
            let (change, automatic): (Id, bool) = (row.get(5)?, row.get(6)?);
            if key.is_none() && has_a_day && kind != ApplicationKind::Do {
                // The one that was asked for comes after it.
                first.get_or_insert(version);
                continue;
            }
            let there = match &key {
                Some(key) => version_of(there, key)?,
                None => None,
            };
            let by = apart.later.len();
            for (entity, place, id) in made(&log::rows(here, version)?) {
                let what = Numbered::Record(entity);
                apart.made((Of::Record, id), Maker { by, what, place });
            }
            if kind == ApplicationKind::Do {
                let what = Numbered::Change;
                apart.made((Of::Change, change), Maker { by, what, place: 0 });
            }
            let first = first.take().unwrap_or(version);
            let by_itself = automatic && kind == ApplicationKind::Do;
            let is_wanted = there.is_none() && !by_itself && !is_a_backup;
            apart.later.push(Later {
                key: key.unwrap_or_else(|| format!("old/{stamp}")),
                version,
                there,
                only_here: (is_wanted.then(|| Did::read(here, first, version))).transpose()?,
            });
        }
        Ok(Some(apart))
    }

    /// Notes who gave a number. A record that comes back has the one it had.
    fn made(&mut self, (of, id): (Of, Id), by: Maker) {
        if !self.is_common(of, id) {
            self.makers.entry((of, id)).or_insert(by);
        }
    }

    /// Whether a real number was given by the last common version, so that it means the same in both.
    fn is_common(&self, of: Of, id: Id) -> bool {
        match of {
            Of::Record => id < self.first_record,
            Of::Change => id < self.first_change,
        }
    }
}

/// How the numbers in the queue can be judged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Judged {
    /// The file that comes has all that they were given in.
    AllStand,
    /// By the file here.
    ByTheFile,
    /// By nothing. The file here is lost, or is not the one that they were given in.
    ByNothing,
}

/// What takes the place of the numbers here.
struct Taking<'a> {
    queue: &'a Connection,
    there: &'a Connection,
    /// Nothing when the file here is lost.
    apart: Option<&'a Apart>,
    next: Numbers,
    /// The temporary numbers that were given for each key.
    given: BTreeMap<String, Given>,
}

impl Taking<'_> {
    /// The temporary number of something, which it has already or gets now.
    fn temporary(&mut self, key: &str, what: Numbered, place: usize) -> Result<Id> {
        if !self.given.contains_key(key) {
            let given = read_given(self.queue, key)?;
            self.given.insert(key.to_owned(), given);
        }
        let given = self.given.entry(key.to_owned()).or_default();
        if let Some(number) = given.get(what, place) {
            return Ok(number);
        }
        let next = match what {
            Numbered::Record(_) => &mut self.next.record,
            Numbered::Change => &mut self.next.change,
        };
        let number = *next;
        *next += 1;
        given.give(what, place, number);
        Ok(number)
    }

    /// What a number becomes. Nothing for one that nobody can tell the meaning of.
    fn now(&mut self, of: Of, id: Id) -> Result<Option<Id>> {
        if id > REAL_NUMBERS_END {
            // A group or a category that counted as one of somebody else, which goes too (R28). What is about
            // it is about that one.
            let real = real(self.queue, id)?.filter(|real| real.is_of_another);
            let is_later = |apart: &Apart, id| !apart.is_common(of, id);
            return match (real, self.apart) {
                (Some(real), Some(apart)) if is_later(apart, real.number) => {
                    self.now(of, real.number).map(|now| now.or(Some(id)))
                }
                _ => Ok(Some(id)),
            };
        }
        let Some(apart) = self.apart else {
            // Ready to assign is no record.
            return Ok(Some(id).filter(|id| *id <= 0));
        };
        if apart.is_common(of, id) {
            return Ok(Some(id));
        }
        let Some(maker) = apart.makers.get(&(of, id)) else {
            return Ok(None);
        };
        let by = &apart.later[maker.by];
        match by.there {
            None => self.temporary(&by.key, maker.what, maker.place).map(Some),
            // Both have it, each with a number of its own.
            Some(version) => made_there(self.there, version, maker),
        }
    }

    /// The same for all numbers of a change. Nothing when one of them means nothing.
    fn all(&mut self, numbers: impl IntoIterator<Item = (Of, Id)>) -> Result<Option<Renumbered>> {
        let mut all = Renumbered::new();
        for (of, id) in numbers {
            let Some(now) = self.now(of, id)? else {
                return Ok(None);
            };
            all.insert((of, id), now);
        }
        Ok(Some(all))
    }
}

/// The number that something has in the file that comes, by what made it.
fn made_there(there: &Connection, version: u64, maker: &Maker) -> Result<Option<Id>> {
    let Numbered::Record(entity) = maker.what else {
        let says = "SELECT change_id FROM applications WHERE version = ?1";
        return Ok(Some(
            there.query_row(says, [number(version)], |row| row.get(0))?,
        ));
    };
    let mut all = made(&log::rows(there, version)?).into_iter();
    let is_it = |one: &(Entity, usize, Id)| (one.0, one.1) == (entity, maker.place);
    Ok(all.find(is_it).map(|(.., id)| id))
}

/// Whether something has a number that was given to it. The one of a note is its month, and there is one
/// record of settings.
fn has_a_number(touch: &Touch) -> bool {
    !matches!(
        touch.on,
        Subject::Record(Entity::Note | Entity::Settings, _)
    )
}

fn numbers_of(touches: &[Touch]) -> impl Iterator<Item = (Of, Id)> + '_ {
    let given = touches.iter().filter(|touch| has_a_number(touch));
    given.map(|touch| (Of::Record, touch.on.number()))
}

fn touches_with(touches: &[Touch], now: &Renumbered) -> Vec<Touch> {
    let number = |id| Some(now.get(&(Of::Record, id)).copied().unwrap_or(id));
    let with = |touch: &Touch| match has_a_number(touch) {
        true => Some(Touch {
            on: touch.on.numbered(number)?,
            ..*touch
        }),
        false => Some(*touch),
    };
    touches.iter().filter_map(with).collect()
}

/// The history here is replaced by another one of the same budget. Writes into the queue what that means for
/// each change of it, and those that only this machine has. All of it is a part of the transaction that
/// decides about the new file.
///
/// `apart` is nothing when the file here is lost, and `last` is the last version that `queue.db` knows of.
pub(crate) fn goes_apart(
    queue: &Connection,
    there: &Connection,
    apart: Option<&Apart>,
    last: Option<&Last>,
    inputs: &dyn Inputs,
    (is_a_backup, at): (bool, i64),
) -> Result<()> {
    // An older file may have been put here since, or one from before the last join. Then it does not say what
    // the numbers in the queue stood for.
    let judged = match (apart, last) {
        (Some(apart), _) if apart.has_the_last => Judged::ByTheFile,
        (_, Some(last)) if has(there, last)? => Judged::AllStand,
        _ => Judged::ByNothing,
    };
    let mut changes = Changes {
        taking: Taking {
            queue,
            there,
            apart,
            next: next_numbers(queue)?,
            given: BTreeMap::new(),
        },
        inputs,
        last: last_place(queue)?,
        at,
        out: BTreeSet::new(),
    };
    // What each number stood for is read before any pair is undone.
    let only_here = match apart {
        Some(apart) => changes.only_here(apart)?,
        None => Vec::new(),
    };
    let common = match (judged, apart) {
        (Judged::ByTheFile, Some(apart)) => apart.common,
        _ => 0,
    };
    let rows = match judged {
        Judged::AllStand => Vec::new(),
        Judged::ByTheFile | Judged::ByNothing => read_rows(queue, "ORDER BY position", &[])?,
    };
    let mut waits = Vec::new();
    for row in rows.iter().filter(|row| row.version.is_none()) {
        let now = match row.input {
            Some(_) if !row.has_no_meaning() => changes.judge(row, judged)?,
            _ => None,
        };
        waits.push((row, now));
    }
    match judged {
        Judged::AllStand => {}
        Judged::ByTheFile => undo_the_pairs(queue, number(common))?,
        // Not even those of the first version.
        Judged::ByNothing => undo_the_pairs(queue, -1)?,
    }
    for (row, now) in waits {
        changes.write_what_waits(row, now, common)?;
    }
    let listed: BTreeSet<_> = only_here.iter().map(|one| one.key.as_str()).collect();
    for row in &rows {
        let is_later = |version: u64| judged == Judged::ByNothing || version > common;
        if row.version.is_some_and(is_later) && !listed.contains(row.key.as_str()) {
            changes.write_what_was_saved(row, common, is_a_backup)?;
        }
    }
    let mut after = changes.write_only_here(&only_here)?;
    if let Some(apart) = apart {
        // The first version that nobody here has to know anything about.
        let last = rows.iter().filter(|row| row.version.is_none());
        let last = last.map(|row| row.did.based_on + 1);
        let last = last.chain(only_here.iter().map(|one| one.version)).max();
        after.extend(changes.write_what_both_have(apart, last.unwrap_or(0))?);
    }
    // Each was compared with all that was before it as it was saved (R26).
    for one in &only_here {
        let id = changes.id_of(&one.key)?;
        let before = after.iter().filter(|(_, version)| *version < one.version);
        knows(queue, id, &[], before.map(|(id, _)| *id).collect())?;
    }
    if judged == Judged::ByTheFile {
        let rows_of: BTreeMap<_, _> = rows.iter().map(|row| (row.id, row)).collect();
        for row in rows.iter().filter(|row| row.version.is_none()) {
            let was_there = |(id, version): &(Id, u64)| {
                let own = rows_of.get(id);
                *version <= row.did.based_on || own.is_some_and(|own| row.was_made_with(own))
            };
            let knew = after.iter().filter(|one| was_there(one));
            knows(queue, row.id, &row.knew, knew.map(|(id, _)| *id).collect())?;
        }
    }
    let Changes {
        taking: Taking { next, given, .. },
        out,
        ..
    } = changes;
    for (key, given) in &given {
        write_given(queue, key, &missing(queue, key, given)?)?;
    }
    write_next(queue, next)?;
    take_out(queue, &out, &|row| inputs.uses(row))
}

/// Notes the rows that were in front of whoever made a change, among those of what was made here after the last
/// common version.
fn knows(queue: &Connection, id: Id, had: &[(Id, Id)], knew: BTreeSet<Id>) -> Result<()> {
    let mut runs: Vec<(Id, Id)> = Vec::new();
    for one in knew {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == one => *last = one,
            _ => runs.push((one, one)),
        }
    }
    if runs.is_empty() {
        return Ok(());
    }
    // What was so once stays so.
    runs.extend_from_slice(had);
    queue
        .prepare_cached("UPDATE queue SET knew = ?2 WHERE id = ?1")?
        .execute(params![id, serde_json::to_string(&runs)?])?;
    Ok(())
}

/// Those of the numbers that are not noted yet. Writing one again would undo its pair.
fn missing(queue: &Connection, key: &str, given: &Given) -> Result<Given> {
    let had = read_given(queue, key)?;
    let mut new = Given::default();
    for (what, place, number) in given.each() {
        if had.get(what, place).is_none() {
            new.give(what, place, number);
        }
    }
    Ok(new)
}

fn next_numbers(queue: &Connection) -> Result<Numbers> {
    let says = "SELECT next_record, next_change, next_version FROM machine";
    Ok(queue.query_row(says, [], |row: &Row<'_>| {
        Ok(Numbers {
            record: row.get(0)?,
            change: row.get(1)?,
            version: read_version(row, 2)?,
        })
    })?)
}

/// A change that only the file here has, as its row is going to be.
struct NewRow {
    key: String,
    /// The version it had here.
    version: u64,
    /// The number of the row that this machine has for it already, from when it was a copy.
    row: Option<Id>,
    why: Why,
    format: i64,
    operation: String,
    input: Option<String>,
    request: String,
    reason: Option<String>,
    made_at: i64,
    made_on: String,
    door: String,
    based_on: u64,
    did: String,
    effect: Option<String>,
    touches: Vec<Touch>,
}

/// What a row that waits asks now.
struct Now {
    input: String,
    effect: String,
    touches: Vec<Touch>,
}

/// What is written into the queue.
struct Changes<'a> {
    taking: Taking<'a>,
    inputs: &'a dyn Inputs,
    /// The last place that was given.
    last: i64,
    at: i64,
    /// The rows that go out of the budget here for a reason of their own.
    out: BTreeSet<Id>,
}

impl Changes<'_> {
    fn only_here(&mut self, apart: &Apart) -> Result<Vec<NewRow>> {
        let mut all = Vec::new();
        for one in &apart.later {
            let Some(did) = &one.only_here else { continue };
            let row = "SELECT id, version IS NULL, based_on FROM queue WHERE key = ?1";
            let row: Option<(Id, bool, u64)> = (self.taking.queue)
                .prepare_cached(row)?
                .query_row([&one.key], |row| {
                    Ok((row.get(0)?, row.get(1)?, read_version(row, 2)?))
                })
                .optional()?;
            // It is in the list already, or in the queue, or a person dropped it: somebody put a file here
            // that had been replaced before.
            if row.is_some_and(|(_, waits, _)| waits) {
                continue;
            }
            let row = row.map(|(id, _, based_on)| (id, based_on));
            all.push(self.new_row(apart, one, did, row)?);
        }
        Ok(all)
    }

    /// `row` is the one that this machine has for it already, with what that was based on.
    fn new_row(
        &mut self,
        apart: &Apart,
        one: &Later,
        did: &Did,
        row: Option<(Id, u64)>,
    ) -> Result<NewRow> {
        let key = one.key.as_str();
        let is_new = did.head.kind == ApplicationKind::Do;
        // Whatever it made can be named by a later one.
        for (entity, place, id) in made(&did.changes) {
            if !apart.is_common(Of::Record, id) {
                self.taking
                    .temporary(key, Numbered::Record(entity), place)?;
            }
        }
        if is_new {
            self.taking.temporary(key, Numbered::Change, 0)?;
        }
        let change = &did.head.change;
        let queued = self.inputs.as_queued(&OnlyHere {
            kind: did.head.kind,
            operation: &change.operation,
            did: &change.did,
            asked: did.asked.as_ref(),
            changes: &did.changes,
            takes_back: &did.takes_back,
        });
        let asked = did.asked.as_ref();
        let mut new = NewRow {
            key: key.to_owned(),
            version: one.version,
            row: row.map(|(id, _)| id),
            why: Why::Unreadable,
            format: asked.map_or(0, |asked| asked.format),
            operation: queued.operation,
            input: asked.map(|asked| asked.input.clone()),
            request: did.head.request.clone().unwrap_or_default(),
            reason: change.reason.clone().filter(|_| is_new),
            made_at: did.made_at,
            made_on: did.made_on.clone(),
            door: change.door.clone(),
            based_on: row.map_or(apart.common, |(_, based_on)| based_on.min(apart.common)),
            did: queued.did,
            effect: did.head.effect.clone(),
            touches: Vec::new(),
        };
        let Some((asks, touches)) = queued.asks else {
            return Ok(new);
        };
        let numbers = self.inputs.numbers(&asks).unwrap_or_default();
        let numbers = numbers.into_iter().chain(numbers_of(&touches));
        if let Some(now) = self.taking.all(numbers)?
            && let Some(input) = self.inputs.renumbered(&asks, &now)
        {
            new.why = Why::OnlyHere;
            new.effect = new.effect.map(|effect| self.inputs.effect(&effect, &now));
            new.touches = touches_with(&touches, &now);
            (new.format, new.operation) = (asks.format, asks.operation);
            new.input = Some(input);
        }
        Ok(new)
    }

    /// What a row that waits asks in the history that comes. Nothing when nobody can tell.
    fn judge(&mut self, row: &QueueRow, judged: Judged) -> Result<Option<Now>> {
        let asks = Asks {
            format: row.format,
            operation: row.operation.clone(),
            input: row.input.clone().unwrap_or_default(),
        };
        let Some(numbers) = self.inputs.numbers(&asks) else {
            return Ok(None);
        };
        let apart = self.taking.apart;
        if judged == Judged::ByNothing {
            self.taking.apart = None;
        }
        // On `kanz.db` the number of what it makes itself is a guess, which stays one.
        let guessed = crate::guessed(&row.did.touches);
        let touched = numbers_of(&row.did.touches);
        let touched = touched.filter(|(_, id)| !guessed.contains(id));
        let now = self.taking.all(numbers.into_iter().chain(touched));
        self.taking.apart = apart;
        let Some(now) = now? else { return Ok(None) };
        let input = self.inputs.renumbered(&asks, &now);
        Ok(input.map(|input| Now {
            input,
            effect: self.inputs.effect(&row.did.effect, &now),
            touches: touches_with(&row.did.touches, &now),
        }))
    }

    /// Writes what became of a row that has no version.
    fn write_what_waits(&mut self, row: &QueueRow, now: Option<Now>, common: u64) -> Result<()> {
        let sql = self.taking.queue;
        let based_on = row.did.based_on.min(common);
        let Some(now) = now else {
            if row.input.is_none() || row.has_no_meaning() {
                sql.prepare_cached("UPDATE queue SET based_on = ?2 WHERE id = ?1")?
                    .execute(params![row.id, number(based_on)])?;
                return Ok(());
            }
            sql.prepare_cached(
                "UPDATE queue SET state = iif(state = 'dropped', state, 'conflict'),
                     why = 'unreadable', problem = NULL, for_its_format = 0, waits_for = '[]',
                     based_on = ?2, until = coalesce(until, ?3)
                 WHERE id = ?1",
            )?
            .execute(params![row.id, number(based_on), self.last])?;
            if row.state != RowState::Dropped {
                self.out.insert(row.id);
            }
            return Ok(());
        };
        sql.prepare_cached(
            "UPDATE queue SET input = ?2, effect = ?3, touches = ?4, based_on = ?5 WHERE id = ?1",
        )?
        .execute(params![
            row.id,
            now.input,
            now.effect,
            write_touches(&now.touches),
            number(based_on)
        ])?;
        Ok(())
    }

    /// Writes what became of a row whose change was in the budget that goes, after the last common version.
    fn write_what_was_saved(
        &mut self,
        row: &QueueRow,
        common: u64,
        is_a_backup: bool,
    ) -> Result<()> {
        let sql = self.taking.queue;
        if let Some(version) = version_of(self.taking.there, &row.key)? {
            // Another machine brought it there, perhaps over something that nobody here has seen. So it covers
            // nothing (R14, R25).
            sql.prepare_cached("UPDATE queue SET state = 'dropped', version = ?2 WHERE id = ?1")?
                .execute(params![row.id, number(version)])?;
            return pair(sql, self.taking.there, &row.key, version);
        }
        // It has no input any more, so nobody can make it again from here.
        let (state, why) = match is_a_backup {
            true => (RowState::Dropped, None),
            false => (RowState::Conflict, Some(Why::Unreadable)),
        };
        sql.prepare_cached(
            "UPDATE queue SET state = ?2, why = ?3, version = NULL, problem = NULL, waits_for = '[]',
                 dropped_with = '[]', until = coalesce(until, ?4), ended = ?5, based_on = min(based_on, ?6)
             WHERE id = ?1",
        )?
        .execute(params![
            row.id,
            state.word(),
            why.map(Why::word),
            self.last,
            (state == RowState::Dropped).then_some(self.at),
            number(common),
        ])?;
        Ok(())
    }

    fn id_of(&self, key: &str) -> Result<Id> {
        let id = "SELECT id FROM queue WHERE key = ?1";
        let mut id_of = self.taking.queue.prepare_cached(id)?;
        Ok(id_of.query_row([key], |row| row.get(0))?)
    }

    /// Writes rows for what both files have after the last common version, up to the version `last` here, where
    /// this machine has none. Another machine brought it to the other one (R14). Whoever made something here
    /// after it had it in front of them. Answers with the number of each and the version that it had here.
    fn write_what_both_have(&mut self, apart: &Apart, last: u64) -> Result<Vec<(Id, u64)>> {
        let sql = self.taking.queue;
        let mut written = Vec::new();
        for one in apart.later.iter().filter(|one| one.version < last) {
            let Some(version) = one.there else { continue };
            let there = log::application(self.taking.there, version)?;
            let (made_at, made_on) = made_when(self.taking.there, version)?;
            // It comes into the budget here now, so its place is behind all others.
            sql.prepare_cached(
                "INSERT INTO queue (key, position, seen, format, operation, request, based_on, did, touches,
                     state, version, ended, made_at, made_on, door)
                 VALUES (?1, (SELECT max(coalesce(max(position), 0), 0) + 1 FROM queue), 0, 0, ?2, ?3, ?4,
                     ?5, '[]', 'dropped', ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT (key) DO NOTHING",
            )?
            .execute(params![
                one.key,
                there.change.operation,
                there.request.unwrap_or_default(),
                number(apart.common),
                there.change.did,
                number(version),
                self.at,
                made_at,
                made_on,
                there.change.door,
            ])?;
            written.push((self.id_of(&one.key)?, one.version));
        }
        Ok(written)
    }

    /// Writes those that only the file here has, before all that waits: they were in the budget here before
    /// that. Nobody else has them, so a person says whether they are wanted.
    ///
    /// Answers with the number of each and the version that it had here.
    fn write_only_here(&mut self, all: &[NewRow]) -> Result<Vec<(Id, u64)>> {
        let mut written = Vec::new();
        let sql = self.taking.queue;
        let first = "SELECT min(coalesce(min(position), 1), 1) FROM queue";
        let first: i64 = sql.query_row(first, [], |row| row.get(0))?;
        let count = i64::try_from(all.len()).unwrap_or(0);
        for (place, one) in (first - count..).zip(all) {
            let values = params![
                one.key,
                place,
                one.format,
                one.operation,
                one.input,
                one.reason,
                number(one.based_on),
                one.did,
                one.effect,
                write_touches(&one.touches),
                one.why.word(),
                self.last,
                one.request,
                one.made_at,
                one.made_on,
                one.door,
            ];
            sql.prepare_cached(
                "INSERT INTO queue (key, position, seen, format, operation, input, reason, based_on, did,
                     effect, touches, state, why, until, request, made_at, made_on, door)
                 VALUES (?1, ?2, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'conflict', ?11, ?12, ?13, ?14, ?15,
                     ?16)
                 ON CONFLICT (key) DO UPDATE SET position = ?2, format = ?3, operation = ?4, input = ?5,
                     based_on = ?7, did = ?8, effect = ?9, touches = ?10, state = 'conflict', why = ?11,
                     until = coalesce(until, ?12), version = NULL, problem = NULL, waits_for = '[]',
                     dropped_with = '[]', ended = NULL, for_its_format = 0, was_sent = 0",
            )?
            .execute(values)?;
            let new = sql.last_insert_rowid();
            let id = one.row.unwrap_or(new);
            written.push((id, one.version));
            self.out.insert(id);
        }
        Ok(written)
    }
}
