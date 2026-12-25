//! `queue.db`: what belongs to this machine, and travels with no budget file (R3 in
//! `docs/architecture/sync.md`). And how a budget file takes the place of the one of this machine
//! (R4).

use std::fs::{self, OpenOptions, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use kanz_core::Id;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, ToSql, params, params_from_iter};

use crate::schema::{
    self, FILE_VERSION, Opening, WITH_IDENTITY, file_version, on_the_disk, open_reader,
};
use crate::step::step;
use crate::{Result, Store, StoreError};

/// Its name, beside the budget file.
pub const MACHINE_FILE: &str = "queue.db";

/// No real number is above this one. What a copy makes while its main server is away has temporary
/// ones: records from here on, changes from 5 000 000 000 001 and versions from 6 000 000 000 001
/// (R20).
pub const REAL_NUMBERS_END: Id = 4_000_000_000_000;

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
    let machine = Machine::open(path, false)?;
    machine.finish(path, when)?;
    let store = machine.budget(path)?;
    Ok((machine, store))
}

/// The same for one that puts another file in its place. It makes no budget, and a file that is
/// damaged is no reason to stop.
pub fn open_to_replace(path: &Path, when: &str) -> Result<(Machine, Here)> {
    let machine = Machine::open(path, true)?;
    machine.finish(path, when)?;
    if !path.exists() {
        return Ok((machine, Here::Nothing));
    }
    let here = match machine.budget(path) {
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

fn beside(path: &Path, ending: &str) -> PathBuf {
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

/// What a budget file of 0.2.0 or before has of its machine.
#[derive(Default)]
struct Brought {
    connections: Vec<Vec<Value>>,
    admin_log: Vec<Vec<Value>>,
}

const CONNECTIONS: &str = "connections (id, name, kind, token_hash, created, last_used, revoked)";
const ADMIN_LOG: &str = "admin_log (id, at, did)";

/// The columns of a table that is written as above, and how many they are.
fn columns(table: &str) -> (&str, &str, usize) {
    let (name, columns) = table.split_once(' ').unwrap_or((table, ""));
    let columns = columns.trim_matches(['(', ')']);
    (name, columns, columns.split(',').count())
}

fn read_rows(sql: &Connection, table: &str, found: &mut Vec<Vec<Value>>) -> Result<()> {
    let (name, columns, count) = columns(table);
    let mut statement = sql.prepare(&format!("SELECT {columns} FROM {name} ORDER BY id"))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        found.push((0..count).map(|at| row.get(at)).collect::<Result<_, _>>()?);
    }
    Ok(())
}

fn write_rows(sql: &Connection, table: &str, rows: &[Vec<Value>]) -> Result<()> {
    let (_, _, count) = columns(table);
    let places = vec!["?"; count].join(", ");
    let mut insert = sql.prepare(&format!("INSERT INTO {table} VALUES ({places})"))?;
    for row in rows {
        insert.execute(params_from_iter(row))?;
    }
    Ok(())
}

/// Reads what the file at `path` has of this machine. `damaged` takes what can still be read of a
/// file that is broken.
fn bring(path: &Path, damaged: bool) -> Result<Brought> {
    let mut brought = Brought::default();
    match fs::metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(brought),
        found if !found.as_ref().is_ok_and(fs::Metadata::is_file) => {
            found?;
            return Err(std::io::Error::other("the budget is no file").into());
        }
        _ => {}
    }
    let let_go = |read: Result<()>| match read {
        Err(error) if damaged && error.is_damage() => Ok(()),
        read => read,
    };
    let version = match open_reader(path).and_then(|sql| Ok((file_version(&sql)?, sql))) {
        Ok((version, sql)) if (1..WITH_IDENTITY).contains(&version) => {
            let_go(read_rows(&sql, CONNECTIONS, &mut brought.connections))?;
            let_go(read_rows(&sql, ADMIN_LOG, &mut brought.admin_log))?;
            version
        }
        Ok((version, _)) => version,
        Err(error) => {
            let_go(Err(error))?;
            return Ok(brought);
        }
    };
    if (WITH_IDENTITY..=FILE_VERSION).contains(&version) {
        // Its machine is another one, or lost its `queue.db`. The numbers of the apps mean others
        // from now on.
        let forgotten =
            schema::open_writer(path, Opening::default()).and_then(|sql| forget_connections(&sql));
        let_go(forgotten)?;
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
    /// in `machine`, is made with what the budget file has of this machine.
    fn open(budget: &Path, damaged: bool) -> Result<Self> {
        let path = budget.with_file_name(MACHINE_FILE);
        private(&path)?;
        let sql = schema::open_machine(&path).map_err(StoreError::of_machine)?;
        let machine = Self { sql };
        let made = machine.with(|sql| {
            Ok(sql
                .query_row("SELECT 1 FROM machine", [], |_| Ok(()))
                .optional()?)
        })?;
        if made.is_none() {
            step("queue.db is empty");
            let brought = bring(budget, damaged)?;
            machine.with(|sql| {
                let all = sql.unchecked_transaction()?;
                write_rows(&all, CONNECTIONS, &brought.connections)?;
                write_rows(&all, ADMIN_LOG, &brought.admin_log)?;
                all.execute(
                    "INSERT INTO machine (id, name, history, replaced, seen, version, incoming,
                         next_record, next_change, next_version)
                     VALUES (1, lower(hex(randomblob(8))), lower(hex(randomblob(16))), 0, 0, 0, 0,
                         4000000000001, 5000000000001, 6000000000001)",
                    [],
                )?;
                Ok(all.commit()?)
            })?;
            // Its name is there too before the budget file loses what was moved.
            on_the_disk(&path)?;
            step("queue.db is made");
        }
        Ok(machine)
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
        self.with(|sql| {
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
        })?;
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
