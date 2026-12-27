//! `queue.db`: what belongs to this machine, and travels with no budget file (R3 in
//! `docs/architecture/sync.md`). And how a budget file takes the place of the one of this machine
//! (R4).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use kanz_core::Id;
use rusqlite::{Connection, OptionalExtension, ToSql, params};

use crate::apart::{self, Apart, goes_apart};
use crate::connections::numbers_of;
use crate::error::twice;
use crate::log;
use crate::numbers::{undo_the_pairs, write_next};
use crate::offline::{keep_offline, leave_offline, offline_file};
use crate::queue::{self, PutOff};
use crate::schema::{
    self, FILE_VERSION, Opening, WITH_IDENTITY, file_version, has_a_journal, on_the_disk,
    open_reader, take_back,
};
use crate::sending::remove_sending;
use crate::step::step;
use crate::{Found, Inputs, Numbers, Place, Result, Store, StoreError, can_be_read};

/// Its name, beside the budget file.
pub const MACHINE_FILE: &str = "queue.db";

/// The name of the budget file of a machine. A copy that works by itself serves another one beside it.
pub const BUDGET_FILE: &str = "kanz.db";

/// How the name of what is kept in `backups/` begins, when another file takes its place.
const REPLACED: &str = "replaced-";
/// The ending of a queue that is kept beside one.
const QUEUE: &str = "queue.db";
/// What such a name has beside that until the file is whole.
const MAKING: &str = ".making";

/// The file of this machine, open.
pub struct Machine {
    sql: Connection,
    pub(crate) put_off: RefCell<PutOff>,
}

impl Drop for Machine {
    /// What fails now is found again at the next start (R14).
    fn drop(&mut self) {
        let _ = self.catch_up();
    }
}

/// What `queue.db` says of this machine and of the budget here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// Random, made with the file. No budget file has it.
    pub name: String,
    /// The identity of the budget here. Nothing while there is none.
    pub budget: Option<String>,
    /// Another text each time the history here was replaced by another.
    pub history: String,
    /// The replacement count this machine knows.
    pub replaced: i64,
    /// The highest count it was told of. Both counts are of the budget here, and start again with
    /// another one.
    pub seen: i64,
    /// The highest count that another machine told this one, 0 for none. So it says what whoever made this
    /// machine the main server knew of (R40).
    pub heard: i64,
    /// Whether it follows a main server.
    pub is_copy: bool,
}

/// The main server that a copy follows, and the token that lets it in there.
#[derive(Clone, PartialEq, Eq)]
pub struct MainServer {
    /// `http://100.64.0.10:4765`.
    pub address: String,
    pub token: String,
}

/// The token is in no log and in no message, whoever prints this.
impl fmt::Debug for MainServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MainServer")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

/// The main server that this machine took the place of, for as long as that one may not know it (R41).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldMain {
    pub main: MainServer,
    /// The name of that machine. Nothing when it never said hello to this one: another machine may have
    /// the address by now, and nobody could tell.
    pub name: Option<String>,
}

/// A version of a budget and its stamp. Two files that have the same stamp at a version have the same
/// history up to there (R6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Last {
    pub version: u64,
    pub stamp: String,
}

/// What a copy knows of the main server it follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Follows {
    pub main: MainServer,
    /// The last version it had, which it knows also when `kanz.db` is lost. Nothing for a budget that
    /// was not started.
    pub last: Option<Last>,
}

impl Standing {
    /// Whether another machine took the place of this main server (R41).
    pub fn was_replaced(&self) -> bool {
        !self.is_copy && self.seen > self.replaced
    }

    /// The highest count that is known here, whoever told it.
    pub fn count(&self) -> i64 {
        self.replaced.max(self.seen)
    }
}

/// What there is in the place of the budget, for one that is going to replace it.
pub enum Here {
    Nothing,
    Budget(Box<Store>),
    /// A file that cannot be read as a budget.
    Damaged,
}

/// A budget that takes the place of the one here, as `queue.db` is to know it.
pub struct Replacement<'a> {
    pub identity: &'a str,
    pub replaced: i64,
    /// Reads what waits here, to be brought to a history that goes apart from the one here (R44). Nothing
    /// when the new file has all of the history that this machine had, so that a number stands for the same
    /// record in both (R50).
    pub apart: Option<&'a dyn Inputs>,
    /// Of the budget that was closed for this. Another file may have come there since, or before that. Nothing
    /// of that one is taken for what this machine had. Without it nobody had the budget open.
    pub here: Option<&'a Place>,
    /// For a copy: whom it follows from now on, and what the new file is at. Nothing changes about
    /// that without it.
    pub follows: Option<&'a Follows>,
    /// Where [`Machine::keep_a_copy`] kept `queue.db` for this. The old budget gets the same name.
    pub queue: Option<&'a Path>,
    /// For the admin log.
    pub at: i64,
    pub did: &'a str,
}

impl Replacement<'_> {
    fn is_still_here(&self) -> bool {
        (self.here).is_none_or(|here| here.look() == Found::AsLeft)
    }
}

/// Opens the budget of this machine with its `queue.db`, and makes what is not there. Every way to
/// the file comes through here or through [`open_to_replace`], under the lock of the data directory:
/// it makes `queue.db` before the file is migrated, and finishes a replacement that was cut.
///
/// `when` is for the name of a file that was replaced.
///
/// There is no store on a copy whose budget is gone or cannot be read. An empty one would not be the
/// budget of its main server, which has the right one: it is downloaded again (R4).
pub fn open_here(path: &Path, when: &str) -> Result<(Machine, Option<Store>)> {
    remove_left(path)?;
    let machine = Machine::open(path, false)?;
    machine.finish(path, when, None)?;
    let standing = machine.standing()?;
    if !standing.is_copy {
        let store = machine.budget(path)?;
        leave_offline(path, when, true)?;
        return Ok((machine, Some(store)));
    }
    if !path.exists() {
        leave_offline(path, when, false)?;
        return Ok((machine, None));
    }
    let store = match twice(|| machine.budget(path)) {
        Ok(store) => {
            Some(store).filter(|store| standing.budget.as_deref() == Some(store.identity()))
        }
        Err(error) if error.is_damage() => None,
        Err(error) => return Err(error),
    };
    // The one that is left is made again of the budget here and of what is in `queue.db` (R2).
    let is_here = leave_offline(path, when, store.is_some())?;
    Ok((machine, store.filter(|_| is_here)))
}

/// Removes what Kanz was sending, getting or keeping when it was killed.
fn remove_left(path: &Path) -> Result<()> {
    remove_sending(path)?;
    remove_whole(&coming_file(path))?;
    // What was to be kept of `queue.db` has the token of the main server until it is done (R3). It may be
    // of another version of Kanz, so it goes whether this one has something to copy or not.
    let of_a_format = format!("{MACHINE_FILE}{}", schema::OF_A_FORMAT);
    for (folder, begins) in [
        (path.with_file_name("backups"), REPLACED),
        (path.with_file_name("."), &*of_a_format),
    ] {
        for one in fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = one.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(begins) && name.contains(MAKING) {
                remove(&one.path())?;
            }
        }
    }
    Ok(())
}

/// The same for one that puts another file in its place. It makes no budget, and a file that is
/// damaged is no reason to stop.
pub fn open_to_replace(path: &Path, when: &str) -> Result<(Machine, Here)> {
    remove_left(path)?;
    let machine = Machine::open(path, true)?;
    machine.finish(path, when, None)?;
    if !path.exists() {
        return Ok((machine, Here::Nothing));
    }
    let here = match twice(|| machine.budget(path)) {
        Ok(store) => Here::Budget(Box::new(store)),
        Err(error) if error.is_damage() => Here::Damaged,
        Err(error) => return Err(error),
    };
    Ok((machine, here))
}

/// Whether this machine has a budget file, one that only has to take its place, or a main server that
/// it gets one from.
pub fn is_there(path: &Path) -> bool {
    let says = || {
        let machine = open_reader(&path.with_file_name(MACHINE_FILE)).ok()?;
        let says = "SELECT incoming, main_address IS NOT NULL FROM machine";
        machine
            .query_row(says, [], |row| Ok((row.get(0)?, row.get(1)?)))
            .ok()
    };
    let is_decided = |(incoming, is_copy)| (incoming && new_file(path).exists()) || is_copy;
    path.exists() || says().is_some_and(is_decided)
}

/// Where the file is written that is to take the place of the budget: `kanz.new.db`.
pub fn new_file(path: &Path) -> PathBuf {
    path.with_extension("new.db")
}

/// Where a budget is written while it comes from the main server: `kanz.db.coming`. It becomes
/// `kanz.new.db` once it is whole and checked, while nothing is served.
pub fn coming_file(path: &Path) -> PathBuf {
    beside(path, ".coming")
}

pub(crate) fn beside(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

pub(crate) fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Removes a file with what SQLite keeps beside it.
pub fn remove_whole(path: &Path) -> Result<()> {
    for ending in ["", "-wal", "-shm", "-journal"] {
        remove(&beside(path, ending))?;
    }
    Ok(())
}

/// Has a file that is whole take the place of another one. SQLite would put what is left beside that one,
/// such as after a cut, into the file that comes.
pub fn take_the_place(whole: &Path, of: &Path) -> Result<()> {
    // First, so that a crash in between leaves the old one as good as it can be.
    take_back(of);
    for ending in ["-wal", "-shm", "-journal"] {
        remove(&beside(of, ending))?;
    }
    Ok(fs::rename(whole, of)?)
}

/// A connected app as either file has it, with the hash of its token.
#[derive(Clone, Debug)]
struct App {
    id: Id,
    name: String,
    kind: String,
    hash: Option<String>,
    created: i64,
    last_used: Option<i64>,
    revoked: Option<i64>,
}

/// What a budget file of 0.2.0 or before has of its machine.
#[derive(Default)]
struct Brought {
    /// Whether the file is one of 0.2.0 or before.
    is_old: bool,
    apps: Vec<App>,
    /// The number, the moment and what was done.
    log: Vec<(i64, i64, String)>,
    /// Something of it could not be read.
    skipped: bool,
}

fn read_apps(sql: &Connection, found: &mut Vec<App>) -> Result<()> {
    let mut statement = sql.prepare(
        "SELECT id, name, kind, token_hash, created, last_used, revoked FROM connections
         ORDER BY id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        found.push(App {
            id: row.get(0)?,
            name: row.get(1)?,
            kind: row.get(2)?,
            hash: row.get(3)?,
            created: row.get(4)?,
            last_used: row.get(5)?,
            revoked: row.get(6)?,
        });
    }
    Ok(())
}

fn read_log(sql: &Connection, found: &mut Vec<(i64, i64, String)>) -> Result<()> {
    let mut statement = sql.prepare("SELECT id, at, did FROM admin_log ORDER BY id")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        found.push((row.get(0)?, row.get(1)?, row.get(2)?));
    }
    Ok(())
}

fn write_app(sql: &Connection, app: &App, id: Id) -> Result<()> {
    sql.prepare_cached(
        "INSERT INTO connections (id, name, kind, token_hash, created, last_used, revoked)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        id,
        app.name,
        app.kind,
        app.hash,
        app.created,
        app.last_used,
        app.revoked
    ])?;
    Ok(())
}

/// The same app among those of this machine. A number alone does not tell: after going back to 0.2.0
/// it may have been given again.
fn known<'a>(here: &'a [App], one: &App) -> Option<&'a App> {
    let by_token = |app: &&App| app.hash.is_some() && app.hash == one.hash;
    let by_number = |app: &&App| {
        let other_token = app.hash.is_some() && one.hash.is_some() && app.hash != one.hash;
        (app.id, app.created) == (one.id, one.created) && !other_token
    };
    // One that came from a damaged file, where its number could not be changed.
    let by_its_end = |app: &&App| {
        app.revoked.is_some()
            && (&app.name, &app.kind, app.created, app.revoked)
                == (&one.name, &one.kind, one.created, one.revoked)
    };
    let mut all = here.iter();
    all.find(by_token)
        .or_else(|| here.iter().find(by_number))
        .or_else(|| here.iter().find(by_its_end))
}

/// The number each of these apps gets here: that of the same app, its own when it is free, or a new
/// one that nothing has. `used` has more numbers that something has.
fn numbers(here: &[App], brought: &[App], used: &[Id]) -> Vec<Id> {
    let all = here.iter().chain(brought).map(|app| app.id);
    let mut all: Vec<_> = all.chain(used.iter().copied()).collect();
    let mut give = |one: &App| match known(here, one) {
        Some(app) => app.id,
        None if here.iter().all(|app| app.id != one.id) => one.id,
        None => {
            // A device has another series, and no app may get a number there.
            let series = numbers_of(&one.kind);
            let last = all.iter().filter(|id| series.contains(id)).max();
            let next = last.map_or(*series.start(), |last| last + 1);
            all.push(next);
            next
        }
    };
    brought.iter().map(&mut give).collect()
}

/// Which app a change in an old file was made by, by the numbers of this machine. The file has
/// `connection` for it, which may be the number of one app here and of another one there. Nothing
/// when it cannot be known.
fn made_by(connection: Id, at: i64, here: &[App], brought: &[App], numbers: &[Id]) -> Option<Id> {
    let ours = here.iter().find(|app| app.id == connection);
    let ours = ours.filter(|app| app.created <= at);
    let place = brought.iter().position(|app| app.id == connection);
    let Some((theirs, number)) = place.map(|place| (&brought[place], numbers[place])) else {
        return ours.map(|app| app.id);
    };
    if number == connection {
        return Some(connection);
    }
    match ours {
        None => Some(number),
        // What the app here made before the file went back to 0.2.0, or the one there since.
        Some(_) if at > theirs.created => Some(number),
        Some(_) if at < theirs.created => Some(connection),
        Some(_) => None,
    }
}

/// Gives the apps in an old file the numbers they get here, and the changes with them. The file is
/// still one of its version. Answers with the apps as they are now.
fn renumber(path: &Path, here: &[App], brought: &[App]) -> Result<Vec<App>> {
    let mut sql = schema::connect(path)?;
    let all = sql.transaction()?;
    let used: Vec<Id> = all
        .prepare(
            "SELECT connection_id FROM changes WHERE connection_id IS NOT NULL
             UNION SELECT connection_id FROM applications WHERE connection_id IS NOT NULL",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let numbers = numbers(here, brought, &used);
    for (table, key) in [("changes", "id"), ("applications", "version")] {
        let mut moved = Vec::new();
        {
            let mut statement = all.prepare(&format!(
                "SELECT {key}, connection_id, at FROM {table} WHERE connection_id IS NOT NULL"
            ))?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let (key, connection): (i64, Id) = (row.get(0)?, row.get(1)?);
                let by = made_by(connection, row.get(2)?, here, brought, &numbers);
                if by != Some(connection) {
                    moved.push((key, by));
                }
            }
        }
        let change = format!("UPDATE {table} SET connection_id = ?2 WHERE {key} = ?1");
        let mut change = all.prepare(&change)?;
        for (key, by) in moved {
            change.execute(params![key, by])?;
        }
    }
    let mut apps = brought.to_vec();
    if apps
        .iter()
        .zip(&numbers)
        .any(|(app, number)| app.id != *number)
    {
        all.execute("DELETE FROM connections", [])?;
        for (app, number) in apps.iter_mut().zip(numbers) {
            app.id = number;
            write_app(&all, app, number)?;
        }
    }
    all.commit()?;
    Ok(apps)
}

/// Goes on without what is damaged, and notes that something was left out.
fn let_go(read: Result<()>, damaged: bool, skipped: &mut bool) -> Result<()> {
    match read {
        Err(error) if damaged && error.is_damage() => {
            *skipped = true;
            Ok(())
        }
        read => read,
    }
}

/// The version of the budget file at `path`. Nothing when there is none.
fn version_of(path: &Path) -> Result<Option<(usize, Connection)>> {
    match fs::metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        found if !found.as_ref().is_ok_and(fs::Metadata::is_file) => {
            found?;
            return Err(std::io::Error::other("the budget is no file").into());
        }
        _ => {}
    }
    let sql = open_reader(path)?;
    Ok(Some((file_version(&sql)?, sql)))
}

/// Reads what the file at `path` has of this machine. `damaged` takes what can still be read of a
/// file that is broken. `is_new` is a machine that has no `queue.db` yet.
fn bring(path: &Path, damaged: bool, is_new: bool) -> Result<Brought> {
    let first = bring_once(path, damaged, is_new)?;
    if first.skipped {
        return bring_once(path, damaged, is_new);
    }
    Ok(first)
}

fn bring_once(path: &Path, damaged: bool, is_new: bool) -> Result<Brought> {
    let mut brought = Brought::default();
    let (version, sql) = match version_of(path) {
        Ok(Some(found)) => found,
        Ok(None) => return Ok(brought),
        Err(error) => {
            let_go(Err(error), damaged, &mut brought.skipped)?;
            return Ok(brought);
        }
    };
    if (1..WITH_IDENTITY).contains(&version) {
        brought.is_old = true;
        let apps = read_apps(&sql, &mut brought.apps);
        let_go(apps, damaged, &mut brought.skipped)?;
        let log = read_log(&sql, &mut brought.log);
        let_go(log, damaged, &mut brought.skipped)?;
    } else if is_new && (WITH_IDENTITY..=FILE_VERSION).contains(&version) {
        // Its machine is another one, or lost its `queue.db`. The numbers of the apps mean others
        // from now on.
        let forgotten =
            schema::open_writer(path, Opening::default()).and_then(|sql| forget_connections(&sql));
        let_go(forgotten, damaged, &mut brought.skipped)?;
    }
    Ok(brought)
}

/// Takes the numbers of the connected apps out of the change log: they are numbers in the list of
/// the machine where the changes were made.
pub(crate) fn forget_connections(sql: &Connection) -> Result<()> {
    for table in ["changes", "applications"] {
        let forget =
            format!("UPDATE {table} SET connection_id = NULL WHERE connection_id IS NOT NULL");
        sql.execute(&forget, [])?;
    }
    Ok(())
}

impl Machine {
    /// Opens the `queue.db` beside the budget file at `budget`. One that is not there, or has no row
    /// in `machine`, is made with what the budget file has of this machine. One that is there gets
    /// what is new in a file that went back to 0.2.0.
    fn open(budget: &Path, damaged: bool) -> Result<Self> {
        let path = budget.with_file_name(MACHINE_FILE);
        private(&path)?;
        let sql = schema::open_machine(&path).map_err(StoreError::of_machine)?;
        let machine = Self {
            sql,
            put_off: RefCell::default(),
        };
        let says: Option<(bool, bool)> = machine.with(|sql| {
            let says = "SELECT incoming, main_address IS NOT NULL FROM machine";
            Ok(sql
                .query_row(says, [], |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?)
        })?;
        match says {
            None => {
                step("queue.db is empty");
                machine.make(budget, damaged)?;
                // Its name is there too before the budget file loses what was moved.
                on_the_disk(&path)?;
                step("queue.db is made");
            }
            // What is there now had its turn, and is about to be replaced.
            Some((true, _)) => {}
            // A budget that a copy cannot read comes from its main server again.
            Some((false, is_copy)) => machine.take_in(budget, damaged || is_copy)?,
        }
        Ok(machine)
    }

    fn make(&self, budget: &Path, damaged: bool) -> Result<()> {
        let brought = bring(budget, damaged, true)?;
        if brought.skipped && schema::would_open(budget)? {
            return Err(StoreError::AppsUnread);
        }
        self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            for app in &brought.apps {
                write_app(&all, app, app.id)?;
            }
            for (id, at, did) in &brought.log {
                let insert = "INSERT INTO admin_log (id, at, did) VALUES (?1, ?2, ?3)";
                all.prepare_cached(insert)?.execute(params![id, at, did])?;
            }
            let first = Numbers::TEMPORARY;
            all.execute(
                "INSERT INTO machine (id, name, history, replaced, seen, version, incoming,
                     next_record, next_change, next_version)
                 VALUES (1, lower(hex(randomblob(8))), lower(hex(randomblob(16))), 0, 0, 0, 0,
                     ?1, ?2, ?3)",
                params![first.record, first.change, log::number(first.version)],
            )?;
            Ok(all.commit()?)
        })
    }

    /// Someone went back to 0.2.0, with a file it could read, and now comes again. An app that was
    /// let in there gets in here, and one that was revoked in either stays out (R3).
    ///
    /// The apps get their numbers in the old file first. From then on an app has the same one in
    /// both, so this can be cut at any point and done again.
    fn take_in(&self, budget: &Path, damaged: bool) -> Result<()> {
        let mut brought = bring(budget, damaged, false)?;
        let mut here = Vec::new();
        self.with(|sql| read_apps(sql, &mut here))?;
        if brought.is_old && !brought.skipped {
            match twice(|| renumber(budget, &here, &brought.apps)) {
                Ok(apps) => brought.apps = apps,
                failed => let_go(failed.map(drop), damaged, &mut brought.skipped)?,
            }
        }
        if brought.skipped && schema::would_open(budget)? {
            return Err(StoreError::AppsUnread);
        }
        if !brought.is_old {
            return Ok(());
        }
        step("the old numbers are free");
        let numbers = numbers(&here, &brought.apps, &[]);
        self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            for (app, number) in brought.apps.iter().zip(numbers) {
                if known(&here, app).is_none() {
                    write_app(&all, app, number)?;
                    continue;
                }
                all.execute(
                    "UPDATE connections SET last_used = coalesce(max(last_used, ?2), last_used, ?2)
                     WHERE id = ?1",
                    params![number, app.last_used],
                )?;
                if app.revoked.is_some() {
                    all.execute(
                        "UPDATE connections SET revoked = ?2, token_hash = NULL
                         WHERE id = ?1 AND revoked IS NULL",
                        params![number, app.revoked],
                    )?;
                }
            }
            // Two lines can be the same, so they are counted.
            let mut lines: BTreeMap<(i64, &str), i64> = BTreeMap::new();
            for (_, at, did) in &brought.log {
                let count = lines.entry((*at, did)).or_default();
                *count += 1;
                all.prepare_cached(
                    "INSERT INTO admin_log (at, did) SELECT ?1, ?2
                     WHERE (SELECT count(*) FROM admin_log WHERE at = ?1 AND did = ?2) < ?3",
                )?
                .execute(params![at, did, *count])?;
            }
            // What was made in 0.2.0 is not what the clients of this machine have seen.
            all.execute(
                "UPDATE machine SET history = lower(hex(randomblob(16))) WHERE budget IS NOT NULL",
                [],
            )?;
            Ok(all.commit()?)
        })?;
        step("the old apps are in queue.db");
        Ok(())
    }

    /// Runs something on the file, and says of an error which file it is about.
    pub(crate) fn with<T>(&self, run: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        run(&self.sql).map_err(StoreError::of_machine)
    }

    fn set(&self, what: &str, params: &[&dyn ToSql]) -> Result<()> {
        self.with(|sql| {
            sql.execute(&format!("UPDATE machine SET {what}"), params)?;
            Ok(())
        })
    }

    pub fn standing(&self) -> Result<Standing> {
        self.with(|sql| {
            Ok(sql.query_row(
                "SELECT name, budget, history, replaced, seen, main_address IS NOT NULL,
                     heard
                 FROM machine",
                [],
                |row| {
                    Ok(Standing {
                        name: row.get(0)?,
                        budget: row.get(1)?,
                        history: row.get(2)?,
                        replaced: row.get(3)?,
                        seen: row.get(4)?,
                        heard: row.get(6)?,
                        is_copy: row.get(5)?,
                    })
                },
            )?)
        })
    }

    /// Notes that another machine has this replacement count for the budget here. The highest one is
    /// kept: once it is above the count of a main server, that one was replaced (R41).
    pub fn heard_of(&self, count: i64) -> Result<()> {
        self.set("seen = max(seen, ?1), heard = max(heard, ?1)", &[&count])
    }

    /// What a copy knows of its main server. Nothing on a machine that is no copy.
    pub fn follows(&self) -> Result<Option<Follows>> {
        self.with(|sql| {
            let row = "SELECT main_address, main_token, version, stamp FROM machine";
            Ok(sql.query_row(row, [], |row| {
                let (address, token) = (row.get(0)?, row.get(1)?);
                let version = log::read_version(row, 2)?;
                let stamp: Option<String> = row.get(3)?;
                let main = Option::zip(address, token);
                Ok(main.map(|(address, token)| Follows {
                    main: MainServer { address, token },
                    last: stamp.map(|stamp| Last { version, stamp }),
                }))
            })?)
        })
    }

    /// When a copy last had everything the main server had.
    pub fn synced_at(&self) -> Result<Option<i64>> {
        if let Some((joined, at)) = &self.put_off.borrow().synced
            && self.joined()?.as_ref() == Some(joined)
        {
            return Ok(Some(*at));
        }
        let row = "SELECT synced_at FROM machine";
        self.with(|sql| Ok(sql.query_row(row, [], |row| row.get(0))?))
    }

    /// The name of the join: another text each time this machine became a copy. Nothing on one that is
    /// none. What a main server says is noted only with the join it was asked for.
    pub fn joined(&self) -> Result<Option<String>> {
        let row = "SELECT joined FROM machine WHERE main_address IS NOT NULL";
        self.with(|sql| {
            Ok(sql
                .query_row(row, [], |row| row.get(0))
                .optional()?
                .flatten())
        })
    }

    /// Notes something that a main server said, when this machine still follows it by the join that it was
    /// asked for. That is looked at in the statement that writes, so nothing can come between the two.
    fn set_for(&self, joined: &str, what: &str, params: &[&dyn ToSql]) -> Result<()> {
        let changed = self.with(|sql| {
            let update = format!(
                "UPDATE machine SET {what} WHERE main_address IS NOT NULL AND joined = ?{}",
                params.len() + 1
            );
            let all: Vec<_> = params.iter().copied().chain([&joined as _]).collect();
            Ok(sql.execute(&update, &*all)?)
        })?;
        match changed {
            0 => Err(StoreError::NotFollowed),
            _ => Ok(()),
        }
    }

    /// Notes the name of the main server that said hello. When it is the one that this machine once took the
    /// place of, there is nothing left to tell it.
    pub fn main_is_named(&self, joined: &str, name: &str) -> Result<()> {
        let is_known = self.with(|sql| {
            let same = "SELECT 1 FROM machine WHERE joined = ?1 AND main_name = ?2";
            Ok(sql.query_row(same, [joined, name], |_| Ok(())).optional()?)
        })?;
        if is_known.is_some() {
            return Ok(());
        }
        self.set_for(
            joined,
            "main_name = ?1,
             old_address = iif(old_name IS ?1, NULL, old_address),
             old_token = iif(old_name IS ?1, NULL, old_token),
             old_name = iif(old_name IS ?1, NULL, old_name)",
            &[&name],
        )
    }

    pub fn set_synced_at(&self, joined: &str, at: i64) -> Result<()> {
        self.set_for(joined, "synced_at = ?1", &[&at])
    }

    /// The same for the eye alone: it is written with [`Self::catch_up`], and nobody waits for that.
    pub fn is_synced_at(&self, joined: &str, at: i64) {
        self.put_off.borrow_mut().synced = Some((joined.to_owned(), at));
    }

    /// Notes the last version that a copy is about to have, before `kanz.db` gets it. So it is known
    /// when that file is lost, and what the main server says of it (R10). A later one stays: an older
    /// `kanz.db` gets from the log what this machine had before, and what waits here was made on that.
    pub fn comes_to(&self, joined: &str, last: &Last) -> Result<()> {
        self.set_for(
            joined,
            "stamp = iif(version > ?1, stamp, ?2), version = max(version, ?1)",
            &[&log::number(last.version), &last.stamp],
        )?;
        step("the last version is in queue.db");
        Ok(())
    }

    /// Takes over the count of the main server, on a copy (R42).
    pub fn takes_the_count(&self, joined: &str, count: i64) -> Result<()> {
        self.set_for(
            joined,
            "replaced = max(replaced, ?1), seen = max(seen, ?1), heard = max(heard, ?1)",
            &[&count],
        )
    }

    /// Makes this machine a copy of a main server that has all of the history here, so the budget stays
    /// as it is. Nothing may write a change meanwhile. `did` is for the admin log.
    pub fn follow(&self, follows: &Follows, count: i64, at: i64, did: &str) -> Result<()> {
        self.catch_up()?;
        self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            all.execute(
                "UPDATE machine SET replaced = max(replaced, ?1), seen = max(seen, ?1),
                     heard = max(heard, ?1)",
                [count],
            )?;
            write_follows(&all, follows)?;
            write_line(&all, at, did)?;
            Ok(all.commit()?)
        })?;
        step("the machine is a copy");
        Ok(())
    }

    /// Makes a copy a main server of its own, with the budget it has. Nothing may write a change
    /// meanwhile.
    pub fn leave(&self, store: &mut Store, at: i64, did: &str) -> Result<()> {
        self.catch_up()?;
        let version = log::number(store.budget().version);
        self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            // An older file never gets the rest now, and gives those numbers to something else.
            queue::lose_the_numbers(&all, version)?;
            undo_the_pairs(&all, version)?;
            all.execute(
                "UPDATE machine SET main_address = NULL, main_token = NULL, joined = NULL,
                     main_name = NULL, version = 0, stamp = NULL, synced_at = NULL",
                [],
            )?;
            write_line(&all, at, did)?;
            Ok(all.commit()?)
        })?;
        step("the machine is no copy");
        self.settle(store)
    }

    /// Makes this machine the main server of the budget it has, in one transaction. The count goes to one
    /// above every count that is known of this budget, `above` included (R40). The main server that a copy
    /// followed is the old one from then on. Nothing may write a change meanwhile. What was made on a later
    /// version than the budget has is set aside, as in [`Self::leave`].
    pub fn take_over(&self, store: &mut Store, above: i64, at: i64, did: &str) -> Result<()> {
        self.catch_up()?;
        let version = log::number(store.budget().version);
        let above = above.max(store.replaced());
        self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            let known: i64 =
                all.query_row("SELECT max(replaced, seen) FROM machine", [], |row| {
                    row.get(0)
                })?;
            queue::lose_the_numbers(&all, version)?;
            undo_the_pairs(&all, version)?;
            // The right sides see the row from before. One that followed nobody keeps the old one it has.
            all.execute(
                "UPDATE machine SET replaced = ?1, seen = ?1, heard = max(heard, ?2),
                     old_address = coalesce(main_address, old_address),
                     old_token = coalesce(main_token, old_token),
                     old_name = iif(main_address IS NULL, old_name, main_name),
                     main_address = NULL, main_token = NULL, main_name = NULL, joined = NULL,
                     version = 0, stamp = NULL, synced_at = NULL",
                [known.max(above).saturating_add(1), above],
            )?;
            write_line(&all, at, did)?;
            Ok(all.commit()?)
        })?;
        step("the machine is the main server");
        self.settle(store)
    }

    /// Gives a main server a count that is one above its own and above the one that another machine has, since
    /// it is the one that stays (R40).
    pub fn raise(&self, store: &mut Store, above: i64, at: i64, did: &str) -> Result<()> {
        self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            all.execute(
                "UPDATE machine SET replaced = max(replaced, seen, ?1) + 1,
                     seen = max(replaced, seen, ?1) + 1, heard = max(heard, ?1)",
                [above],
            )?;
            write_line(&all, at, did)?;
            Ok(all.commit()?)
        })?;
        self.settle(store)
    }

    /// The main server that this machine took the place of, when it may not know it yet.
    pub fn old_main(&self) -> Result<Option<OldMain>> {
        let row = "SELECT old_address, old_token, old_name FROM machine";
        self.with(|sql| {
            Ok(sql.query_row(row, [], |row| {
                let main = Option::zip(row.get(0)?, row.get(1)?);
                let name = row.get(2)?;
                Ok(main.map(|(address, token)| OldMain {
                    main: MainServer { address, token },
                    name,
                }))
            })?)
        })
    }

    /// The old main server knows it, or is nobody's any more. Another one that was noted since stays.
    pub fn forget_the_old_main(&self, old: &OldMain) -> Result<()> {
        self.with(|sql| {
            sql.execute(
                "UPDATE machine SET old_address = NULL, old_token = NULL, old_name = NULL
                 WHERE old_address = ?1 AND old_token = ?2",
                [&old.main.address, &old.main.token],
            )?;
            Ok(())
        })
    }

    /// The machine with this name follows this one now. If it is the old main server, it knows.
    pub fn is_followed_by(&self, name: &str) -> Result<()> {
        if self
            .old_main()?
            .is_none_or(|old| old.name.as_deref() != Some(name))
        {
            return Ok(());
        }
        self.with(|sql| {
            sql.execute(
                "UPDATE machine SET old_address = NULL, old_token = NULL, old_name = NULL
                 WHERE old_name = ?1",
                [name],
            )?;
            Ok(())
        })
    }

    /// Copies this file into `backups/` beside a budget that is about to be replaced by another one,
    /// for its owner alone. The tokens for other main servers are not in it.
    pub fn keep_a_copy(&self, path: &Path, when: &str) -> Result<PathBuf> {
        let folder = path.with_file_name("backups");
        fs::create_dir_all(&folder)?;
        let place = free(&folder, when)?.with_extension(QUEUE);
        self.copy_without(&place, "")?;
        Ok(place)
    }

    /// Copies this file to `place`, which nothing has, for its owner alone and without the tokens for
    /// other main servers. `more` is SQL that takes out something else. The copy has its name only when
    /// it is whole and on the disk, and the next start removes what is left of one that was cut.
    pub(crate) fn copy_without(&self, place: &Path, more: &str) -> Result<()> {
        self.catch_up()?;
        let making = beside(place, MAKING);
        let clean = beside(&making, "-clean");
        for left in [&making, &clean] {
            remove_whole(left)?;
        }
        // Twice, since SQLite leaves parts of what it deletes in the pages of a file.
        let copied = self
            .with(|sql| schema::copy_whole(sql, &making))
            .and_then(|()| {
                step("the queue is copied");
                let copy = Connection::open(&making)?;
                copy.pragma_update_and_check(None, "journal_mode", "off", |_| Ok(()))?;
                copy.execute(
                    "UPDATE machine SET main_address = NULL, main_token = NULL, joined = NULL,
                     main_name = NULL, old_address = NULL, old_token = NULL, old_name = NULL",
                    [],
                )?;
                copy.execute_batch(more)?;
                schema::copy_whole(&copy, &clean)?;
                step("the copy of the queue has no token");
                Ok(())
            });
        let removed = remove_whole(&making);
        if let Err(error) = copied.and(removed) {
            let _ = remove_whole(&clean);
            return Err(error);
        }
        fs::rename(&clean, place)?;
        on_the_disk(place)?;
        step("the queue is kept");
        Ok(())
    }

    /// The temporary numbers that nothing on this machine ever had.
    pub fn next_numbers(&self) -> Result<Numbers> {
        self.with(|sql| {
            Ok(sql.query_row(
                "SELECT next_record, next_change, next_version FROM machine",
                [],
                |row| {
                    Ok(Numbers {
                        record: row.get(0)?,
                        change: row.get(1)?,
                        version: log::read_version(row, 2)?,
                    })
                },
            )?)
        })
    }

    /// Notes that the numbers before these were given.
    pub fn given_until(&self, next: Numbers) -> Result<()> {
        self.with(|sql| write_next(sql, next))
    }

    /// Opens the budget file, and brings it and `queue.db` to say the same of it.
    fn budget(&self, path: &Path) -> Result<Store> {
        let identity = self.standing()?.budget;
        let opening = Opening {
            back_up: true,
            identity: identity.as_deref(),
        };
        let mut store = Store::open_with(path, opening)?;
        self.settle(&mut store)?;
        Ok(store)
    }

    /// Gives both files of a main server the higher count (R40), and notes whose budget is here. A
    /// copy goes by `queue.db` alone, and nothing but the log writes its budget (R1).
    fn settle(&self, store: &mut Store) -> Result<()> {
        let now = self.standing()?;
        if now.is_copy {
            return Ok(());
        }
        if now.budget.as_deref() == Some(store.identity()) {
            let count = now.replaced.max(store.replaced());
            if count > now.replaced {
                self.set("replaced = ?1, seen = max(seen, ?1)", &[&count])?;
            }
            step("the count is in queue.db");
            if count > store.replaced() {
                store.set_replaced(count)?;
            }
            return Ok(());
        }
        if now.budget.is_some() {
            // Someone put the file of another budget here by hand.
            store.forget_connections()?;
            self.with(queue::empty)?;
        }
        self.set(
            "history = iif(budget IS NULL, history, lower(hex(randomblob(16)))),
             budget = ?1, replaced = ?2, seen = ?2, heard = 0,
             old_address = NULL, old_token = NULL, old_name = NULL",
            &[&store.identity(), &store.replaced()],
        )
    }

    /// Puts `kanz.new.db`, which is whole, checked and closed, in the place of the budget at `path`,
    /// which nothing may have open. Answers with where the old one is kept.
    pub fn replace(
        &self,
        path: &Path,
        by: &Replacement<'_>,
        when: &str,
    ) -> Result<Option<PathBuf>> {
        self.catch_up()?;
        let new = new_file(path);
        if beside(&new, "-wal").exists() {
            return Err(std::io::Error::other("the new file is still open").into());
        }
        // What comes does not have all of the history here. When that is lost, the `offline.db` made of it is
        // the last whole one, and after this nobody could tell.
        let is_lost =
            || !by.is_still_here() || !path.exists() || !can_be_read(path).unwrap_or(false);
        if by.apart.is_some() && offline_file(path).exists() && is_lost() {
            keep_offline(path, when)?;
        }
        on_the_disk(&new)?;
        step("kanz.new.db is ready");
        let there = open_reader(&new)?;
        let is_the_same = self.standing()?.budget.as_deref() == Some(by.identity);
        let apart = match by.apart.filter(|_| is_the_same) {
            Some(inputs) => Some((inputs, self.went_apart(path, &there, by)?)),
            None => None,
        };
        let last = self.follows()?.and_then(|follows| follows.last);
        // From here on it is done: whoever takes the lock next goes on with it.
        let decided = self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            let same_budget: bool =
                all.query_row("SELECT budget IS ?1 FROM machine", [by.identity], |row| {
                    row.get(0)
                })?;
            if !same_budget {
                queue::empty(&all)?;
            } else if let Some((inputs, apart)) = &apart {
                let how = (by.follows.is_none(), by.at);
                goes_apart(&all, &there, apart.as_ref(), last.as_ref(), *inputs, how)?;
            }
            // Without a main server it is a backup, whose count nobody told.
            let told = by.follows.map_or(0, |_| by.replaced);
            // The right sides see the row from before: `budget` there is the one that goes.
            all.execute(
                "UPDATE machine SET budget = ?1, replaced = ?2,
                     seen = iif(budget IS ?1, max(seen, ?2), ?2),
                     heard = max(iif(budget IS ?1, heard, 0), ?4),
                     old_address = iif(budget IS ?1, old_address, NULL),
                     old_token = iif(budget IS ?1, old_token, NULL),
                     old_name = iif(budget IS ?1, old_name, NULL),
                     history = iif(?3, history, lower(hex(randomblob(16)))), incoming = 1",
                params![by.identity, by.replaced, by.apart.is_none(), told],
            )?;
            if let Some(follows) = by.follows {
                write_follows(&all, follows)?;
            }
            write_line(&all, by.at, by.did)?;
            Ok(all.commit()?)
        });
        drop(there);
        if decided.is_err() {
            // A commit that failed may still be found after a crash. Without the file it is nothing.
            let _ = remove_whole(&new);
        }
        decided?;
        step("the replacement is decided");
        self.finish(path, when, by.queue)
    }

    /// What the budget here has that the new file has not. Both are closed, and nobody else has them. Nothing
    /// when the one here is lost.
    fn went_apart(
        &self,
        path: &Path,
        there: &Connection,
        by: &Replacement<'_>,
    ) -> Result<Option<Apart>> {
        let follows = self.follows()?;
        // The file of a copy is often replaced because it is damaged. One of a main server that cannot be read
        // may have changes that nobody else has, and nobody would hear of them.
        let may_be_damaged = by.follows.is_none() || follows.is_some();
        let last = follows.and_then(|follows| follows.last);
        // The same goes for another file in its place.
        let another = || match may_be_damaged {
            true => Ok(None),
            false => Err(StoreError::NotTheSame),
        };
        if !by.is_still_here() {
            return another();
        }
        if !path.exists() {
            return Ok(None);
        }
        let read = || {
            let here = open_reader(path)?;
            let apart = Apart::read(&here, there, last.as_ref(), by.follows.is_none())?;
            Ok(apart.map(|apart| (apart, here)))
        };
        let read = twice(read);
        // It may have come there in the middle of that.
        if !by.is_still_here() {
            return another();
        }
        match read {
            Ok(None) => Ok(None),
            Ok(Some((apart, here))) => {
                self.ends_what_is_there(&here, by.at)?;
                Ok(Some(apart))
            }
            Err(error) if error.is_damage() => match may_be_damaged {
                true => Ok(None),
                false => Err(StoreError::HistoryUnread(Box::new(error))),
            },
            Err(error) => Err(error),
        }
    }

    /// R14: a change that the file here has does not wait any more, whatever its row says. Kanz may have been
    /// ended between the two files, or could not write this one. After the file is gone nobody could tell, and it
    /// would be made again.
    fn ends_what_is_there(&self, here: &Connection, at: i64) -> Result<()> {
        #[cfg(debug_assertions)]
        if crate::is_left_out(crate::Rule::MadeIsOver) {
            return Ok(());
        }
        for key in self.keys_without_a_version()? {
            if let Some(version) = apart::version_of(here, &key)? {
                self.is_over(here, &key, version, at)?;
            }
        }
        Ok(())
    }

    /// Does what is left of a replacement that was decided, and removes a new file of one that was
    /// not. After a crash nobody knows any more where the queue was kept, and the old file gets a name
    /// of its own.
    fn finish(&self, path: &Path, when: &str, queue: Option<&Path>) -> Result<Option<PathBuf>> {
        let new = new_file(path);
        let incoming: bool = self
            .with(|sql| Ok(sql.query_row("SELECT incoming FROM machine", [], |row| row.get(0))?))?;
        if !incoming {
            remove_whole(&new)?;
            return Ok(None);
        }
        let put = || {
            let mut kept = None;
            if new.exists() {
                kept = keep(path, when, queue)?;
                step("the old file is kept");
                fs::rename(&new, path)?;
                on_the_disk(path)?;
                step("the new file is in its place");
            }
            self.set("incoming = 0", &[])?;
            Ok(kept)
        };
        put().map_err(|error| StoreError::Decided(Box::new(error)))
    }
}

fn write_follows(sql: &Connection, follows: &Follows) -> Result<()> {
    let last = follows.last.as_ref();
    // The right sides see the row from before. Whoever joins the machine it took the place of has nothing to
    // tell it any more.
    sql.execute(
        "UPDATE machine SET main_address = ?1, main_token = ?2, version = ?3, stamp = ?4,
             synced_at = NULL, joined = lower(hex(randomblob(16))),
             main_name = iif(main_address IS ?1 AND main_token IS ?2, main_name, NULL),
             old_address = iif(old_address IS ?1, NULL, old_address),
             old_token = iif(old_address IS ?1, NULL, old_token),
             old_name = iif(old_address IS ?1, NULL, old_name)",
        params![
            follows.main.address,
            follows.main.token,
            log::number(last.map_or(0, |last| last.version)),
            last.map(|last| &last.stamp)
        ],
    )?;
    Ok(())
}

fn write_line(sql: &Connection, at: i64, did: &str) -> Result<()> {
    sql.execute(
        "INSERT INTO admin_log (at, did) VALUES (?1, ?2)",
        params![at, did],
    )?;
    Ok(())
}

/// Makes `queue.db` for its owner alone before SQLite opens it: what SQLite keeps beside it gets the
/// same mode.
fn private(path: &Path) -> Result<()> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    if file.metadata()?.mode() & 0o077 != 0 {
        file.set_permissions(Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Keeps the budget at `path` in `backups/`, whatever state it is in, and leaves nothing beside it
/// that SQLite would take for a part of the next file. It may have been cut before.
fn keep(path: &Path, when: &str, queue: Option<&Path>) -> Result<Option<PathBuf>> {
    // A write that was cut is taken back while its `-journal` is beside the file: that one is about to go.
    take_back(path);
    let log = beside(path, "-wal");
    if !path.exists() && !log.exists() {
        // SQLite would put what is left of a file that is gone into the one that comes.
        remove_whole(path)?;
        return Ok(None);
    }
    let folder = path.with_file_name("backups");
    fs::create_dir_all(&folder)?;
    let beside_it = || queue.map(|queue| queue.with_extension("").with_extension("db"));
    let place = already_kept(path, &folder).or_else(beside_it);
    let place = place.map_or_else(|| free(&folder, when), Ok)?;
    if fs::metadata(&log).is_ok_and(|log| log.len() > 0) {
        // Only a file that could not be closed as it should still has one.
        let to = beside(&place, "-wal");
        fs::copy(&log, &to)?;
        on_the_disk(&to)?;
    }
    if has_a_journal(path) {
        // It could not be taken back. Without this the file would be half of something for good.
        let to = beside(&place, "-journal");
        fs::copy(beside(path, "-journal"), &to)?;
        on_the_disk(&to)?;
    }
    if path.exists() && !place.exists() && fs::hard_link(path, &place).is_err() {
        // Not every file system gives a file two names.
        let making = beside(&place, MAKING);
        fs::copy(path, &making)?;
        on_the_disk(&making)?;
        fs::rename(&making, &place)?;
    }
    if place.exists() {
        on_the_disk(&place)?;
    }
    step("the old log is kept");
    for ending in ["-wal", "-shm", "-journal"] {
        remove(&beside(path, ending))?;
    }
    Ok(place.exists().then_some(place))
}

/// Writes what a connection has open to `backups/`, for a budget whose file has lost its name.
pub(crate) fn keep_open(open: &Connection, path: &Path, when: &str) -> Result<PathBuf> {
    let place = free_beside(path, when)?;
    let making = beside(&place, MAKING);
    // One that was cut is in the way of nobody, and has no room of its own.
    remove(&making)?;
    schema::copy_whole(open, &making)?;
    fs::rename(&making, &place)?;
    if let Some(folder) = place.parent() {
        on_the_disk(folder)?;
    }
    Ok(place)
}

/// A name in `backups/` for something that is kept of the budget at `path`.
pub(crate) fn free_beside(path: &Path, when: &str) -> Result<PathBuf> {
    let folder = path.with_file_name("backups");
    fs::create_dir_all(&folder)?;
    free(&folder, when)
}

/// Where a log goes that has to be taken away from the file at `path`. Without `backups/` it stays beside
/// that, under a name which SQLite does not look for.
pub(crate) fn free_for_a_log(path: &Path, when: &str) -> PathBuf {
    let place = free_beside(path, when)
        .unwrap_or_else(|_| path.with_file_name(format!("{REPLACED}{when}.db")));
    beside(&place, "-wal")
}

/// The second name of the file at `path`, when it has one from before.
fn already_kept(path: &Path, folder: &Path) -> Option<PathBuf> {
    let file = |path: &Path| fs::metadata(path).ok().map(|file| (file.dev(), file.ino()));
    let own = file(path)?;
    fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|one| one.path())
        .find(|one| file(one) == Some(own))
}

/// Whether nothing has a name, and nothing is left of a file that had it.
pub(crate) fn is_free(place: &Path) -> bool {
    let mut all = ["", "-wal", "-journal"].into_iter();
    all.all(|ending| !beside(place, ending).exists())
}

/// A name that nothing has: `replaced-2026-12-15-1797325920.db`. No queue has it either, since one that is
/// kept beside a budget has the name of that one, and may be there without it.
fn free(folder: &Path, when: &str) -> Result<PathBuf> {
    (1..)
        .map(|number| match number {
            1 => folder.join(format!("{REPLACED}{when}.db")),
            _ => folder.join(format!("{REPLACED}{when}-{number}.db")),
        })
        .find(|place| is_free(place) && is_free(&place.with_extension(QUEUE)))
        .ok_or_else(|| std::io::Error::other("there is no name left").into())
}
