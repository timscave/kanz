//! `queue.db`: what belongs to this machine, and travels with no budget file (R3 in
//! `docs/architecture/sync.md`). And how a budget file takes the place of the one of this machine
//! (R4).

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use kanz_core::Id;
use rusqlite::{Connection, OptionalExtension, ToSql, params};

use crate::connections::numbers_of;
use crate::error::twice;
use crate::log;
use crate::schema::{
    self, FILE_VERSION, Opening, WITH_IDENTITY, file_version, on_the_disk, open_reader,
};
use crate::sending::sending_file;
use crate::step::step;
use crate::{Numbers, Result, Store, StoreError};

/// Its name, beside the budget file.
pub const MACHINE_FILE: &str = "queue.db";

/// The name of the budget file of a machine. A copy that works by itself serves another one beside it.
pub const BUDGET_FILE: &str = "kanz.db";

/// The file of this machine, open.
pub struct Machine {
    sql: Connection,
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
    /// The highest count it was told of.
    pub seen: i64,
    /// Whether it follows a main server.
    pub is_copy: bool,
}

impl Standing {
    /// Whether another machine took the place of this main server (R41).
    pub fn was_replaced(&self) -> bool {
        !self.is_copy && self.seen > self.replaced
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
    /// For the admin log.
    pub at: i64,
    pub did: &'a str,
}

/// Opens the budget of this machine with its `queue.db`, and makes what is not there. Every way to
/// the file comes through here or through [`open_to_replace`], under the lock of the data directory:
/// it makes `queue.db` before the file is migrated, and finishes a replacement that was cut.
///
/// `when` is for the name of a file that was replaced.
pub fn open_here(path: &Path, when: &str) -> Result<(Machine, Store)> {
    // One that was being sent when Kanz was killed.
    remove_whole(&sending_file(path))?;
    let machine = Machine::open(path, false)?;
    machine.finish(path, when)?;
    let store = machine.budget(path)?;
    Ok((machine, store))
}

/// The same for one that puts another file in its place. It makes no budget, and a file that is
/// damaged is no reason to stop.
pub fn open_to_replace(path: &Path, when: &str) -> Result<(Machine, Here)> {
    remove_whole(&sending_file(path))?;
    let machine = Machine::open(path, true)?;
    machine.finish(path, when)?;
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

/// Whether this machine has a budget file, or one that only has to take its place.
pub fn is_there(path: &Path) -> bool {
    let decided = || {
        let machine = open_reader(&path.with_file_name(MACHINE_FILE)).ok()?;
        let incoming = machine.query_row("SELECT incoming FROM machine", [], |row| row.get(0));
        incoming.ok().filter(|incoming: &bool| *incoming)
    };
    path.exists() || (new_file(path).exists() && decided().is_some())
}

/// Where the file is written that is to take the place of the budget: `kanz.new.db`.
pub fn new_file(path: &Path) -> PathBuf {
    path.with_extension("new.db")
}

pub(crate) fn beside(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

fn remove(path: &Path) -> Result<()> {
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
        let machine = Self { sql };
        let incoming: Option<bool> = machine.with(|sql| {
            Ok(sql
                .query_row("SELECT incoming FROM machine", [], |row| row.get(0))
                .optional()?)
        })?;
        match incoming {
            None => {
                step("queue.db is empty");
                machine.make(budget, damaged)?;
                // Its name is there too before the budget file loses what was moved.
                on_the_disk(&path)?;
                step("queue.db is made");
            }
            Some(false) => machine.take_in(budget, damaged)?,
            // What is there now had its turn, and is about to be replaced.
            Some(true) => {}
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
                "SELECT name, budget, history, replaced, seen, main_address IS NOT NULL
                 FROM machine",
                [],
                |row| {
                    Ok(Standing {
                        name: row.get(0)?,
                        budget: row.get(1)?,
                        history: row.get(2)?,
                        replaced: row.get(3)?,
                        seen: row.get(4)?,
                        is_copy: row.get(5)?,
                    })
                },
            )?)
        })
    }

    /// Notes that another machine has this replacement count for the budget here. The highest one is
    /// kept: once it is above the count of a main server, that one was replaced (R41).
    pub fn heard_of(&self, count: i64) -> Result<()> {
        self.set("seen = max(seen, ?1)", &[&count])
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

    /// Notes that the numbers before these were given. One that was given once is never given again,
    /// so they only go up.
    pub fn given_until(&self, next: Numbers) -> Result<()> {
        self.set(
            "next_record = max(next_record, ?1), next_change = max(next_change, ?2),
             next_version = max(next_version, ?3)",
            &[&next.record, &next.change, &log::number(next.version)],
        )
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
        }
        self.set(
            "history = iif(budget IS NULL, history, lower(hex(randomblob(16)))),
             budget = ?1, replaced = ?2, seen = ?2",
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
        let new = new_file(path);
        if beside(&new, "-wal").exists() {
            return Err(std::io::Error::other("the new file is still open").into());
        }
        on_the_disk(&new)?;
        step("kanz.new.db is ready");
        // From here on it is done: whoever takes the lock next goes on with it.
        let decided = self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            all.execute(
                "UPDATE machine SET budget = ?1, replaced = ?2, seen = max(seen, ?2),
                     history = lower(hex(randomblob(16))), incoming = 1",
                params![by.identity, by.replaced],
            )?;
            all.execute(
                "INSERT INTO admin_log (at, did) VALUES (?1, ?2)",
                params![by.at, by.did],
            )?;
            Ok(all.commit()?)
        });
        if decided.is_err() {
            // A commit that failed may still be found after a crash. Without the file it is nothing.
            let _ = remove_whole(&new);
        }
        decided?;
        step("the replacement is decided");
        self.finish(path, when)
    }

    /// Does what is left of a replacement that was decided, and removes a new file of one that was
    /// not.
    fn finish(&self, path: &Path, when: &str) -> Result<Option<PathBuf>> {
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
                kept = keep(path, when)?;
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
fn keep(path: &Path, when: &str) -> Result<Option<PathBuf>> {
    let log = beside(path, "-wal");
    if !path.exists() && !log.exists() {
        return Ok(None);
    }
    let folder = path.with_file_name("backups");
    fs::create_dir_all(&folder)?;
    let place = already_kept(path, &folder).map_or_else(|| free(&folder, when), Ok)?;
    if fs::metadata(&log).is_ok_and(|log| log.len() > 0) {
        // Only a file that could not be closed as it should still has one.
        let to = beside(&place, "-wal");
        fs::copy(&log, &to)?;
        on_the_disk(&to)?;
    }
    if path.exists() && !place.exists() && fs::hard_link(path, &place).is_err() {
        // Not every file system gives a file two names.
        let making = beside(&place, ".making");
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

/// A name that nothing has: `replaced-2026-12-15-1797325920.db`.
fn free(folder: &Path, when: &str) -> Result<PathBuf> {
    (1..)
        .map(|number| match number {
            1 => folder.join(format!("replaced-{when}.db")),
            _ => folder.join(format!("replaced-{when}-{number}.db")),
        })
        .find(|place| !place.exists() && !beside(place, "-wal").exists())
        .ok_or_else(|| std::io::Error::other("there is no name left").into())
}
