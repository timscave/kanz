//! Runs the operations on one budget: reads side by side, writes one at a time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use kanz_core::{Budget, Change, Date, Id, Snapshot};
use kanz_ops::{Code, Context, Effect, LaterChange, Planned, Problem, effect};
use kanz_store::log::{self, ApplicationHead, Words};
use kanz_store::{
    Act, ApplicationKind, Applied, Asked, BUDGET_FILE, ChangeHead, Connected, Entry, How, Keyed,
    Machine, Made, Numbers, Outcome, Standing, Store, StoreError, device_hashes, find_connection,
    is_connected, open_here, open_reader, twice,
};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::damage::Known;
use crate::details::details;
use crate::log::{
    ChangeDetail, Choice, ChoiceView, GetChangeInput, RedoInput, UndoInput, in_two, store_area,
    view,
};
use crate::register::Register;
use crate::registry::{Reading, Run, operation};
use crate::{
    Clock, DATA_FORMAT, Door, Envelope, Limits, NextStep, Now, SqlLedger, WriteResult, made,
    problem,
};

/// Who asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller {
    pub door: Door,
    pub who: Who,
}

/// Whose token it is. This, and not the door a client says it is, decides what it may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Owner,
    /// The assistant on the owner's computer, by the number of its connection.
    Assistant(Id),
    /// Another machine of the owner's, by its number. It comes by the network and by no other way.
    Device(Id),
    /// Any other connected app, by its number.
    Script(Id),
}

/// The kind of a connection that is another machine of the owner's.
pub(crate) const DEVICE: &str = "device";

impl Who {
    /// A connected app. A kind this version does not know may do the least.
    pub fn of(one: &Connected) -> Self {
        match one.kind.as_str() {
            "mcp" => Self::Assistant(one.id),
            DEVICE => Self::Device(one.id),
            _ => Self::Script(one.id),
        }
    }

    /// Whether it may see and revoke connected apps of a kind. A device is none, whoever asks: it
    /// has operations of its own. An assistant has the kinds it knows.
    pub(crate) fn reaches(self, kind: &str) -> bool {
        match kind {
            "mcp" | "token" => true,
            DEVICE => false,
            _ => self == Self::Owner,
        }
    }

    pub fn connection(self) -> Option<Id> {
        match self {
            Self::Owner => None,
            Self::Assistant(id) | Self::Device(id) | Self::Script(id) => Some(id),
        }
    }

    /// Whether it sends changes that were made before, and tells when (R19). Nobody else does.
    pub(crate) fn is_a_device(self) -> bool {
        matches!(self, Self::Device(_))
    }
}

impl Caller {
    pub const OWNER: Self = Self {
        door: Door::App,
        who: Who::Owner,
    };
}

/// A change as the clients that follow get it: what it did to each record.
#[derive(Clone, Debug, Serialize)]
pub struct Published {
    pub version: u64,
    pub change: Id,
    pub kind: ApplicationKind,
    pub did: String,
    pub patch: Vec<Change>,
    #[serde(flatten)]
    pub next: Next,
}

/// What Undo and Redo would do now when no change is named.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Next {
    pub undo: Option<LaterChange>,
    pub redo: Option<LaterChange>,
}

impl Next {
    fn read(sql: &Connection) -> Result<Self, Problem> {
        let latest = |applied| -> Result<_, Problem> {
            Ok(log::latest(sql, applied)
                .map_err(problem)?
                .map(|head| LaterChange {
                    change: head.id,
                    did: head.did,
                }))
        };
        Ok(Self {
            undo: latest(true)?,
            redo: latest(false)?,
        })
    }
}

/// The answer of an operation.
#[derive(Clone, Debug)]
pub struct Answered {
    pub value: Value,
    /// Whether it is of the file that is served. The first answer to a write that is sent again may be
    /// of `kanz.db` while another file is served, and its version is one of `kanz.db` then.
    pub of_this_file: bool,
}

impl Answered {
    pub fn here(value: Value) -> Self {
        Self {
            value,
            of_this_file: true,
        }
    }
}

/// What a client that holds the budget starts from.
#[derive(Clone, Debug, Serialize)]
pub struct Start {
    pub version: u64,
    pub today: Date,
    pub snapshot: Snapshot,
    #[serde(flatten)]
    pub next: Next,
}

type Follower = Box<dyn Fn(Arc<Published>) + Send + Sync>;
type WhenRevoked = Box<dyn Fn(Id) + Send + Sync>;

pub struct Commands {
    path: PathBuf,
    /// The history of the budget, as `queue.db` had it when the file was opened (R50).
    history: String,
    /// Which budget it is. A copy of the file has the same.
    identity: String,
    clock: Arc<Clock>,
    limits: RwLock<Limits>,
    /// Before the store, so that it is the last to close: SQLite then moves its log into the file.
    readers: Mutex<Vec<Connection>>,
    pub(crate) store: Mutex<Store>,
    /// What belongs to this machine: the connected apps and the admin log. Whichever budget is
    /// open, it is the one beside it (R3).
    pub(crate) machine: Mutex<Machine>,
    /// What the machine is, as `queue.db` says it. It is kept here, since another program may hold up
    /// that file and each write asks.
    role: RwLock<Role>,
    /// Why nothing of the budget can be asked, on a copy whose budget still has to come (R4). Nothing
    /// where it is here.
    pub(crate) missing: Option<RwLock<Problem>>,
    /// Whether the file of a copy can still be read. Whoever has this waits for nothing else here.
    pub(crate) known: Mutex<Known>,
    /// The latest version, for reads while a write runs.
    latest: RwLock<Latest>,
    /// What History is searched by.
    words: Mutex<Words>,
    follower: RwLock<Option<Follower>>,
    /// Ends what a connection has open.
    when_revoked: RwLock<Option<WhenRevoked>>,
    /// The hash of the token of each device, and its number: all that is needed to say no to somebody
    /// on the network. Who is let in is always looked up in the file.
    devices: RwLock<HashMap<String, Id>>,
    /// The day interest was last looked at. Whoever has the budget may take this, and never the other
    /// way round: each would wait for the other one.
    looked: Mutex<Option<Date>>,
    /// One backup is made at a time.
    pub(crate) backing_up: Mutex<()>,
    /// And one copy to send.
    pub(crate) sending: Mutex<()>,
}

/// A write that somebody asked for.
struct Write<'a> {
    name: &'a str,
    /// Its input, without what every write takes.
    asked: String,
    envelope: Envelope,
    caller: Caller,
    now: Now,
    /// When it was made. That day is today for it.
    made: Made,
}

/// The budget and its register at one version.
#[derive(Clone)]
struct Latest {
    budget: Arc<Budget>,
    register: Arc<Register>,
    /// The version it began at, when that one is in no file: see [`Commands::number_from`].
    began: u64,
}

/// More are opened when more reads run at once, and closed after.
const READERS_KEPT: usize = 4;
/// The most changes a client catches up on one by one.
const MOST_MISSED: u32 = 500;
const HOUR: i64 = 3600;
/// Beside the budget. The server reads the limits there.
pub const SETTINGS_FILE: &str = "kanz.toml";

pub(crate) fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sql_problem(error: rusqlite::Error) -> Problem {
    problem(error.into())
}

fn to_value(answer: &impl Serialize) -> Result<Value, Problem> {
    serde_json::to_value(answer).map_err(|error| Problem::new(Code::Internal, error.to_string()))
}

/// What a machine is to the others that have its budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Main,
    /// It was the main server until another machine took its place (R41).
    Replaced,
    /// Nothing but the log of its main server changes the budget (R1).
    Copy,
}

impl Role {
    pub(crate) fn of(standing: &Standing) -> Self {
        if standing.is_copy {
            Self::Copy
        } else if standing.was_replaced() {
            Self::Replaced
        } else {
            Self::Main
        }
    }
}

/// What it takes to open the budget of this machine once more.
#[derive(Clone, Debug)]
pub struct Again {
    pub path: PathBuf,
    pub clock: Arc<Clock>,
    limits: Limits,
}

/// What belongs to the machine, while its budget is closed.
pub struct Closed {
    pub machine: Machine,
    pub again: Again,
}

/// A budget that could not be opened, and what it takes to try once more.
#[derive(Debug)]
pub struct Unopened {
    pub problem: Problem,
    pub again: Again,
}

impl Again {
    pub fn open(self) -> Result<Commands, Box<Unopened>> {
        Commands::open(&self.path, Arc::clone(&self.clock), self.limits).map_err(|problem| {
            Box::new(Unopened {
                problem,
                again: self,
            })
        })
    }
}

impl Closed {
    /// Opens the budget that is there now.
    pub fn open(self) -> Result<Commands, Box<Unopened>> {
        // Nobody else may have `queue.db` while it is looked at whether something is left to do.
        drop(self.machine);
        self.again.open()
    }
}

impl Commands {
    /// Opens the budget file of this machine and its `queue.db`, and makes them when there are none.
    /// A copy whose budget is lost is served without one, until it comes.
    pub fn open(
        path: &Path,
        clock: impl Into<Arc<Clock>>,
        limits: Limits,
    ) -> Result<Self, Problem> {
        let clock = clock.into();
        let (machine, store) = open_here(path, &clock.now().name()).map_err(problem)?;
        let standing = machine.standing().map_err(problem)?;
        let read = |store: Store| {
            let read = twice(|| {
                let sql = store.connection();
                Ok((Register::load(sql)?, Words::load(sql)?))
            });
            match read {
                Ok((register, words)) => Ok(Some((store, register, words))),
                // Its main server has the right one (R4).
                Err(error) if standing.is_copy && error.is_damage() => Ok(None),
                Err(error) => Err(error),
            }
        };
        let read = store.map_or(Ok(None), read).map_err(problem)?;
        let missing = read.is_none().then(|| RwLock::new(crate::not_here(None)));
        let (store, register, words) = match read {
            Some(read) => read,
            None => (
                Store::nowhere().map_err(problem)?,
                Register::default(),
                Words::default(),
            ),
        };
        let identity = match &missing {
            Some(_) => standing.budget.clone().unwrap_or_default(),
            None => store.identity().to_owned(),
        };
        let opened = Self {
            path: path.to_owned(),
            role: RwLock::new(Role::of(&standing)),
            history: standing.history,
            identity,
            missing,
            known: Mutex::default(),
            clock,
            limits: RwLock::new(limits),
            latest: RwLock::new(Latest {
                budget: store.budget(),
                register: Arc::new(register),
                began: 0,
            }),
            words: Mutex::new(words),
            store: Mutex::new(store),
            machine: Mutex::new(machine),
            readers: Mutex::new(Vec::new()),
            follower: RwLock::new(None),
            when_revoked: RwLock::new(None),
            devices: RwLock::default(),
            looked: Mutex::new(None),
            backing_up: Mutex::new(()),
            sending: Mutex::new(()),
        };
        opened.read_machine()?;
        Ok(opened)
    }

    /// What it takes to open the budget here once more.
    pub fn to_open_again(&self) -> Again {
        Again {
            path: self.path.clone(),
            clock: Arc::clone(&self.clock),
            limits: self.limits(),
        }
    }

    /// Closes the budget, so that another file can take its place.
    pub fn close(self) -> Closed {
        let again = self.to_open_again();
        let Self {
            readers,
            store,
            machine,
            ..
        } = self;
        drop(readers);
        // Whatever fails, the file is closed. A log that is left of it is kept with it.
        let _ = store
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .close();
        Closed {
            machine: machine.into_inner().unwrap_or_else(PoisonError::into_inner),
            again,
        }
    }

    fn role(&self) -> Role {
        *self.role.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the budget here is one that follows a main server.
    pub fn is_copy(&self) -> bool {
        self.role() == Role::Copy
    }

    pub(crate) fn set_role(&self, role: Role) {
        let mut known = self.role.write().unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut *known, role) != role {
            drop(known);
            // What a main server does by itself is due again, or not any more.
            *held(&self.looked) = None;
        }
    }

    /// Takes over what `queue.db` says of the machine now, after a change of it.
    pub(crate) fn read_role(&self, machine: &Machine) -> Result<(), Problem> {
        self.set_role(Role::of(&machine.standing().map_err(problem)?));
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Another text each time the budget here is replaced by another history. While it is the same, a
    /// number stands for the same record.
    pub fn history(&self) -> &str {
        &self.history
    }

    pub fn identity(&self) -> &str {
        &self.identity
    }

    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    pub fn limits(&self) -> Limits {
        *self.limits.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells about every change once, in the order of their versions. There is one follower, and
    /// another takes its place.
    pub fn follow(&self, follower: impl Fn(Arc<Published>) + Send + Sync + 'static) {
        let mut following = self
            .follower
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *following = Some(Box::new(follower));
    }

    /// Tells the number of each connection that is revoked, whatever its kind and as soon as it is, so
    /// that what it has open can be ended. There is one who is told, and another takes its place.
    pub fn when_revoked(&self, told: impl Fn(Id) + Send + Sync + 'static) {
        let mut when = self
            .when_revoked
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *when = Some(Box::new(told));
    }

    /// The store, for something that `who` asked. Whoever waits for it may be revoked meanwhile, and
    /// was let in before that. So the machine is asked again here. One that is revoked a moment later
    /// has this write done before that is answered: see [`Self::cutting`].
    pub(crate) fn store_for(&self, who: Who) -> Result<MutexGuard<'_, Store>, Problem> {
        self.needs_a_budget()?;
        let store = held(&self.store);
        // The owner has nothing to ask there, and another program may hold up `queue.db`.
        if who.connection().is_some() {
            drop(self.machine_for(who)?);
        }
        Ok(store)
    }

    /// What belongs to the machine, for something that `who` asked and that changes no budget. No
    /// write of the budget holds it up.
    pub(crate) fn machine_for(&self, who: Who) -> Result<MutexGuard<'_, Machine>, Problem> {
        let machine = held(&self.machine);
        if let Some(id) = who.connection()
            && !is_connected(&machine, id).map_err(problem)?
        {
            return Err(Problem::new(Code::Unauthorized, "This token was revoked.")
                .next("Nothing was changed."));
        }
        Ok(machine)
    }

    /// Refuses somebody who was cut off since they were let in, for what is asked of neither the budget
    /// nor the machine.
    pub fn is_let_in(&self, who: Who) -> Result<(), Problem> {
        self.machine_for(who).map(drop)
    }

    /// Runs what cuts somebody off with [`Self::cut`], for something that `who` asked. They are out
    /// when it has run, however busy the budget is. Then it waits for the write that runs, which may
    /// be one of theirs: nothing of them is written once they are said to be out.
    pub(crate) fn cutting<T>(
        &self,
        who: Who,
        run: impl FnOnce(&Machine) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        // The machine is let go before the store is waited for, or two could wait for each other.
        let done = run(&*self.machine_for(who)?);
        drop(held(&self.store));
        done
    }

    /// Cuts a connection off, whatever its kind: the only way to do it while a budget is served. What
    /// it has open ends now, and what it has waiting is refused by [`Self::store_for`]. False when it
    /// was cut off already.
    pub(crate) fn cut(&self, machine: &Machine, id: Id, at: i64) -> Result<bool, Problem> {
        if !machine.revoke_connection(id, at).map_err(problem)? {
            return Ok(false);
        }
        self.devices
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, device| *device != id);
        let when = self
            .when_revoked
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(told) = &*when {
            told(id);
        }
        Ok(true)
    }

    /// Reads who the devices are and what the machine is. A budget that was opened while another one was
    /// served has to ask again when its turn comes.
    pub fn read_machine(&self) -> Result<(), Problem> {
        let machine = self.machine();
        self.read_role(&machine)?;
        let found = device_hashes(&machine).map_err(problem)?;
        let mut devices = self.devices.write().unwrap_or_else(PoisonError::into_inner);
        *devices = found.into_iter().collect();
        Ok(())
    }

    /// Notes the token of a device that was let in.
    pub(crate) fn know_device(&self, token_hash: &str, id: Id) {
        self.devices
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(token_hash.to_owned(), id);
    }

    /// Which device a token may be of, by its hash and without a look into the file.
    pub fn device(&self, token_hash: &str) -> Option<Id> {
        self.devices
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(token_hash)
            .copied()
    }

    /// Does now what the first request would wait for, and finds out whether the file can be read:
    /// for a budget that is about to be served.
    pub fn ready(&self) -> Result<(), Problem> {
        self.new_day()?;
        self.reading(|_| Ok(()))
    }

    pub fn budget(&self) -> Arc<Budget> {
        self.latest().budget
    }

    fn latest(&self) -> Latest {
        self.latest
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The store, for what is no operation: backups and checks. No write runs while it is held.
    pub fn store(&self) -> impl std::ops::DerefMut<Target = Store> + '_ {
        held(&self.store)
    }

    /// Gives what is made from here on these numbers, for an `offline.db` (R20). Its budget has the
    /// version of them from now on, and nobody who has an earlier one can follow it.
    pub fn number_from(&self, first: Numbers) {
        let mut store = held(&self.store);
        store.number_from(first);
        let mut latest = self.latest.write().unwrap_or_else(PoisonError::into_inner);
        latest.budget = store.budget();
        latest.began = latest.budget.version;
    }

    /// What belongs to this machine: who may connect, and the admin log. For a moment only, since
    /// each write of a connected app asks it. Never take the store while it is held.
    pub fn machine(&self) -> impl std::ops::Deref<Target = Machine> + '_ {
        held(&self.machine)
    }

    /// Everything wrong with the books: the file against its log, and the memory against the file.
    pub fn check(&self) -> Result<Vec<String>, Problem> {
        self.needs_a_budget()?;
        let store = held(&self.store);
        let mut problems = store.check().map_err(problem)?.problems;
        if *self.latest().register != Register::load(store.connection()).map_err(problem)? {
            problems.push("The register in memory is not what the file says.".to_owned());
        }
        let mut words = held(&self.words);
        words.catch_up(store.connection()).map_err(problem)?;
        if *words != Words::load(store.connection()).map_err(problem)? {
            problems.push("The words of History in memory are not what the file says.".to_owned());
        }
        Ok(problems)
    }

    /// Whose a token is, by its hash. None for one that was revoked, and for one of somebody who is
    /// not `expected` where it was shown. Notes that it was used, at most once a minute.
    pub fn connected(
        &self,
        token_hash: &str,
        expected: impl FnOnce(Who) -> bool,
    ) -> Result<Option<Who>, Problem> {
        let machine = self.machine();
        let found = find_connection(&machine, token_hash).map_err(problem)?;
        let Some(one) = found.filter(|one| expected(Who::of(one))) else {
            return Ok(None);
        };
        let now = self.clock.now().at;
        if one.last_used.is_none_or(|at| now - at >= 60) {
            // Nobody is shut out because it could not be noted, as on a full disk.
            let _ = machine.use_connection(one.id, now);
        }
        Ok(Some(Who::of(&one)))
    }

    pub fn start(&self) -> Result<Start, Problem> {
        self.new_day()?;
        self.reading(|reading| {
            Ok(Start {
                version: reading.context.budget.version,
                today: reading.context.today,
                snapshot: reading.context.budget.snapshot(),
                next: Next::read(reading.sql)?,
            })
        })
    }

    /// The changes after a version, for a client that lost its connection. Nothing when they are
    /// too many, or when the version is not of this budget.
    pub fn missed(&self, version: u64) -> Result<Option<Vec<Published>>, Problem> {
        self.reading(|reading| {
            if version > reading.context.budget.version || version < self.latest().began {
                return Ok(None);
            }
            let Some(heads) = log::after(reading.sql, version, MOST_MISSED).map_err(problem)?
            else {
                return Ok(None);
            };
            let next = Next::read(reading.sql)?;
            let missed = heads
                .into_iter()
                .map(|head| {
                    Ok(Published {
                        version: head.version,
                        change: head.change.id,
                        kind: head.kind,
                        did: said(head.kind, &head.change.did),
                        patch: log::rows(reading.sql, head.version).map_err(problem)?,
                        next: next.clone(),
                    })
                })
                .collect::<Result<_, Problem>>()?;
            Ok(Some(missed))
        })
    }

    /// Runs an operation. The input holds the fields of the envelope too, for a write.
    pub fn call(&self, name: &str, input: Value, caller: Caller) -> Result<Value, Problem> {
        let answered = self.call_for(&self.history, name, input, caller)?;
        Ok(answered.value)
    }

    /// The same for a write that was made for a history, which may be another one than that of this
    /// file. It is refused then, unless it was done before (R13, R49).
    pub fn call_for(
        &self,
        history: &str,
        name: &str,
        input: Value,
        caller: Caller,
    ) -> Result<Answered, Problem> {
        let operation = operation(name).ok_or_else(|| {
            Problem::new(Code::NotFound, format!("There is no operation {name}."))
        })?;
        self.new_day()?;
        match operation.run {
            Run::Read(answer) => {
                // Most reads never look at the file, so they do not wait for it.
                self.reading(|reading| answer(input, &reading.context))
                    .map(Answered::here)
            }
            Run::Look(answer) => self
                .reading(|reading| answer(input, reading))
                .map(Answered::here),
            Run::GetChange => {
                let input: GetChangeInput = kanz_ops::read_input(input)?;
                to_value(&self.change(input.change)?).map(Answered::here)
            }
            Run::Write(plan) => self.write(history, name, input, caller, plan),
            Run::Undo | Run::Redo => self.undo_or_redo(history, name, input, caller),
        }
    }

    /// Runs a read on the file and the budget of one same version.
    pub(crate) fn reading<T>(
        &self,
        read: impl FnOnce(&Reading<'_>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        self.needs_a_budget()?;
        let kept = held(&self.readers).pop();
        let sql = match kept {
            Some(sql) => sql,
            None => open_reader(&self.path).map_err(problem)?,
        };
        let answer = self.reading_with(&sql, read);
        if sql.execute_batch("COMMIT").is_ok() {
            let mut readers = held(&self.readers);
            if readers.len() < READERS_KEPT {
                readers.push(sql);
            }
        }
        if (answer.as_ref()).is_err_and(|problem| problem.code == Code::Internal) {
            self.doubts_its_file();
        }
        answer
    }

    fn reading_with<T>(
        &self,
        sql: &Connection,
        read: impl FnOnce(&Reading<'_>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let Latest {
            budget, register, ..
        } = loop {
            sql.execute_batch("BEGIN").map_err(sql_problem)?;
            let version: i64 = sql
                .prepare_cached("SELECT coalesce(max(version), 0) FROM applications")
                .and_then(|mut version| version.query_row([], |row| row.get(0)))
                .map_err(sql_problem)?;
            let latest = self.latest();
            let version = u64::try_from(version).unwrap_or(0).max(latest.began);
            if version == latest.budget.version {
                break latest;
            }
            // A write is between the file and the memory.
            sql.execute_batch("COMMIT").map_err(sql_problem)?;
            std::thread::yield_now();
        };
        let ledger = SqlLedger(sql);
        read(&Reading {
            context: Context {
                budget: &budget,
                ledger: &ledger,
                today: self.clock.now().today,
                made_before: false,
                // Reads make nothing.
                next_id: 0,
            },
            sql,
            register: &register,
            words: &self.words,
            clock: &self.clock,
        })
    }

    /// The answer to a write that was sent before with the same key, whichever file it was made on
    /// (R13). It is looked for before anything is compared, once the write has the file to itself.
    ///
    /// The queue of `queue.db` comes first once there is one, with
    /// [#117](https://github.com/timscave/kanz/issues/117).
    fn again(
        &self,
        store: &Store,
        envelope: &Envelope,
        request: &str,
    ) -> Result<Option<Answered>, Problem> {
        let main = self.path.with_file_name(BUDGET_FILE);
        if envelope.key().is_some() && main != self.path && main.exists() {
            let sql = open_reader(&main).map_err(problem)?;
            if let Some(answer) = first_answer(&sql, envelope, request)? {
                return Ok(Some(Answered {
                    value: to_value(&answer)?,
                    of_this_file: false,
                }));
            }
        }
        let answer = first_answer(store.connection(), envelope, request)?;
        answer
            .map(|answer| to_value(&answer).map(Answered::here))
            .transpose()
    }

    /// Refuses a write for another history than that of this file.
    fn is_for_this(&self, history: &str) -> Result<(), Problem> {
        if history == self.history {
            Ok(())
        } else {
            Err(kanz_ops::replaced())
        }
    }

    /// Refuses a write where the log alone changes the budget, and on a main server that was replaced
    /// (R41). The changes of a copy come with [#117](https://github.com/timscave/kanz/issues/117).
    fn may_change(&self, envelope: &Envelope) -> Result<(), Problem> {
        // R35: a dry run is answered here.
        if envelope.dry_run {
            return Ok(());
        }
        match self.role() {
            Role::Main => Ok(()),
            Role::Replaced => Err(Problem::new(
                Code::Replaced,
                "This computer is not the main server any more, so nothing was changed.",
            )
            .next(
                "Make a file with `kanz devices add` on the new main server, and connect with it.",
            )),
            Role::Copy => Err(Problem::refused(
                "This computer has a copy of the budget, so nothing was changed.",
            )
            .next("Make the change on the main server. The copy has it a moment later.")),
        }
    }

    fn write(
        &self,
        history: &str,
        name: &str,
        mut input: Value,
        caller: Caller,
        plan: impl FnOnce(Value, &Context<'_>) -> Result<Planned, Problem>,
    ) -> Result<Answered, Problem> {
        let envelope = Envelope::take(&mut input)?;
        made::may_tell(&envelope, caller.who)?;
        let asked = input.to_string();
        let store = self.store_for(caller.who)?;
        if let Some(answer) = self.again(&store, &envelope, &request(name, &asked))? {
            return Ok(answer);
        }
        self.is_for_this(history)?;
        self.may_change(&envelope)?;
        let now = self.clock.now();
        let made = self.made(&store, &envelope, now)?;
        let write = Write {
            name,
            asked,
            envelope,
            caller,
            now,
            made,
        };
        self.make(store, &write, |store, seen| {
            self.planned(store, seen, &write, input, plan)
        })
    }

    /// When a write was made. What it says of the budget has to be true of this one: no version is
    /// later than the one it has, and no change is older than the budget.
    fn made(&self, store: &Store, envelope: &Envelope, now: Now) -> Result<Made, Problem> {
        kanz_ops::is_a_version(envelope.based_on, store.budget().version)?;
        let began = log::began(store.connection()).map_err(problem)?;
        made::made(envelope, now, began.map(|at| self.clock.date(at)))
    }

    /// Plans a write and saves it, unless it is a dry run.
    fn planned(
        &self,
        store: &mut Store,
        seen: u64,
        write: &Write<'_>,
        input: Value,
        plan: impl FnOnce(Value, &Context<'_>) -> Result<Planned, Problem>,
    ) -> Result<(Vec<Applied>, WriteResult), Problem> {
        let &Write {
            name,
            ref envelope,
            caller,
            now,
            made,
            ..
        } = write;
        let before = store.budget();
        let Planned { plan, exact, .. } = {
            let ledger = SqlLedger(store.connection());
            let context = Context {
                budget: &before,
                ledger: &ledger,
                today: made.on,
                made_before: made.at.is_some(),
                next_id: store.next_id(),
            };
            let mut planned = plan(input, &context)?;
            let changes = &mut planned.plan.changes;
            changes.retain(|change| !change.changes_nothing());
            if changes.is_empty() {
                return Err(Problem::nothing_to_do("Nothing changes."));
            }
            self.within_limits(store, caller, changes, now.at, &context)?;
            planned
        };
        let after = store.preview(&plan.changes).map_err(problem)?;
        kanz_ops::writes::fits(&before, &after, &plan.changes)?;
        let effect = effect(&before, &after, plan.month, plan.notes);
        if envelope.dry_run {
            let answer = WriteResult {
                did: plan.did,
                leaves: effect.leaves(),
                effect,
                undo: None,
                change: None,
                version: seen,
                dry_run: true,
                record: plan.record,
                patch: envelope.patch.then_some(plan.changes),
            };
            return Ok((Vec::new(), answer));
        }
        let entry = Entry {
            operation: name.to_owned(),
            area: store_area(plan.area),
            did: plan.did,
            reason: envelope.reason.clone(),
            automatic: false,
            door: caller.door.word().to_owned(),
        };
        let act = act(write, &exact, plan.record, &effect)?;
        if let Some(based_on) = envelope.based_on {
            let unchanged = store.unchanged_since(&plan.changes, based_on, seen);
            unchanged.map_err(problem)?;
        }
        let applied = store
            .commit(&entry, &act, plan.changes, None)
            .map_err(problem)?;
        let answer = WriteResult {
            did: entry.did,
            leaves: effect.leaves(),
            effect,
            undo: Some(NextStep {
                operation: "undo".to_owned(),
                change: applied.change,
            }),
            change: Some(applied.change),
            version: applied.version,
            dry_run: false,
            record: plan.record,
            patch: envelope.patch.then(|| applied.changes.clone()),
        };
        Ok((vec![applied], answer))
    }

    /// Makes a change and tells about it. `change` gets the version before anything was written.
    ///
    /// When it was made in a month that has not begun here, the interest up to that month comes
    /// first (R32), and stays only when the change does.
    fn make(
        &self,
        mut store: MutexGuard<'_, Store>,
        write: &Write<'_>,
        change: impl FnOnce(&mut Store, u64) -> Result<(Vec<Applied>, WriteResult), Problem>,
    ) -> Result<Answered, Problem> {
        let &Write { now, made, .. } = write;
        let dry_run = write.envelope.dry_run;
        let seen = store.budget().version;
        let mut interest = Vec::new();
        let (applied, answer) = if made.on.month() > now.today.month() {
            let done = store.attempt(!dry_run, |store| {
                while let Some(one) = add_interest(store, now, made.on)? {
                    interest.push(one);
                }
                change(store, seen)
            });
            done.map_err(problem)??
        } else {
            change(&mut store, seen)?
        };
        if !dry_run {
            for (one, did) in interest {
                self.publish(store.connection(), vec![one], &did);
            }
            self.publish_undo(&store, applied, &answer.did);
        }
        drop(store);
        if !dry_run && made.on.month() < now.today.month() {
            // The months since then can have interest now that they had not.
            *held(&self.looked) = None;
            // The change is saved. What fails here is tried again by the next request.
            let _ = self.new_day();
        }
        to_value(&answer).map(Answered::here)
    }

    /// Refuses what is over a limit of who asks. The owner has none, and neither has another machine
    /// of the owner's: that one holds its own assistant and scripts to their limits.
    fn within_limits(
        &self,
        store: &Store,
        caller: Caller,
        changes: &[Change],
        at: i64,
        context: &Context<'_>,
    ) -> Result<(), Problem> {
        let limits = self.limits();
        let (connection, limit, name, next) = match caller.who {
            Who::Owner | Who::Device(_) => return Ok(()),
            Who::Assistant(connection) => {
                let settings = self.path.with_file_name(SETTINGS_FILE);
                let next = format!(
                    "The person can make the change in the app, or change the limit under \
                     [assistant] in {}, which Kanz reads when it starts.",
                    settings.display()
                );
                (connection, limits.assistant, "The assistant", next)
            }
            Who::Script(connection) => {
                let next = "Make the change in the app.".to_owned();
                (connection, limits.scripts, "A connected app", next)
            }
        };
        // Counted only where it matters.
        let made = match limit.changes_an_hour {
            Some(_) => log::made_since(store.connection(), connection, at - HOUR),
            None => Ok(0),
        };
        limit.check(name, &next, changes, made.map_err(problem)?, context)
    }

    fn undo_or_redo(
        &self,
        history: &str,
        name: &str,
        mut input: Value,
        caller: Caller,
    ) -> Result<Answered, Problem> {
        let undo = name == "undo";
        let envelope = Envelope::take(&mut input)?;
        made::may_tell(&envelope, caller.who)?;
        let asked = input.to_string();
        let store = self.store_for(caller.who)?;
        if let Some(answer) = self.again(&store, &envelope, &request(name, &asked))? {
            return Ok(answer);
        }
        self.is_for_this(history)?;
        self.may_change(&envelope)?;
        let now = self.clock.now();
        let made = self.made(&store, &envelope, now)?;
        let (named, choice) = if undo {
            let input: UndoInput = kanz_ops::read_input(input)?;
            (input.change, input.choice)
        } else {
            let input: RedoInput = kanz_ops::read_input(input)?;
            (input.change, None)
        };
        let id = match named {
            Some(id) => id,
            None => {
                log::latest(store.connection(), undo)
                    .map_err(problem)?
                    .ok_or_else(|| Problem::refused(format!("There is nothing to {name}.")))?
                    .id
            }
        };
        let head = log::head(store.connection(), id).map_err(problem)?;
        if head.automatic && head.applied && undo {
            return Err(Problem::refused(format!(
                "The budget made this change itself: {}.",
                head.did
            )));
        }
        let write = Write {
            name,
            asked,
            envelope,
            caller,
            now,
            made,
        };
        self.make(store, &write, |store, seen| {
            self.reversed(store, seen, &write, head, named, choice)
        })
    }

    /// Undoes or redoes a change, unless it is a dry run.
    fn reversed(
        &self,
        store: &mut Store,
        seen: u64,
        write: &Write<'_>,
        head: ChangeHead,
        named: Option<Id>,
        choice: Option<Choice>,
    ) -> Result<(Vec<Applied>, WriteResult), Problem> {
        let &Write {
            name,
            ref envelope,
            caller,
            now,
            made,
            ..
        } = write;
        let undo = name == "undo";
        let id = head.id;
        // Each record that is touched must be as the caller had seen it, also those of the later changes
        // that go too. What was done with the named change itself is no surprise. When none was named,
        // the latest one has to be one that the caller had seen.
        let as_seen = |touches: &[Change]| {
            let Some(based_on) = envelope.based_on.filter(|_| !envelope.dry_run) else {
                return Ok(());
            };
            let since = log::touched_between(store.connection(), touches, based_on, seen);
            let mut since = since.map_err(problem)?;
            since.retain(|one| named != Some(one.id));
            if since.is_empty() {
                return Ok(());
            }
            Err(problem(StoreError::Stale(since)))
        };
        as_seen(&store.did(id).map_err(problem)?)?;
        let how = match choice {
            None => How::Alone,
            Some(Choice::UndoLater) => How::WithLater,
            Some(Choice::Balance) => How::Balance(made.on),
        };
        let outcome = if undo {
            store.preview_undo(id, how)
        } else {
            store.preview_redo(id)
        }
        .map_err(problem)?;
        as_seen(&outcome.changes)?;
        let before = store.budget();
        {
            let ledger = SqlLedger(store.connection());
            let context = Context {
                budget: &before,
                ledger: &ledger,
                today: made.on,
                made_before: made.at.is_some(),
                next_id: store.next_id(),
            };
            self.within_limits(store, caller, &outcome.changes, now.at, &context)?;
        }
        let mut notes = Vec::new();
        let others = &outcome.heads[..outcome.heads.len().saturating_sub(1)];
        for other in others {
            notes.push(format!("Also undone: {}.", other.did));
        }
        if choice == Some(Choice::Balance) {
            notes.push("The money went back with a balancing change.".to_owned());
        }
        let first = first(store, &head)?;
        let month = first
            .as_ref()
            .and_then(kept_effect)
            .map_or(made.on.month(), |effect| effect.month);
        let effect = effect(&before, &outcome.budget, month, notes);
        let kind = if undo {
            ApplicationKind::Undo
        } else {
            ApplicationKind::Redo
        };
        let record = first.and_then(|first| first.record);
        let mut answer = WriteResult {
            did: said(kind, &head.did),
            leaves: effect.leaves(),
            effect,
            undo: None,
            change: None,
            version: seen,
            dry_run: true,
            record,
            patch: None,
        };
        if envelope.dry_run {
            answer.patch = envelope.patch.then_some(outcome.changes);
            return Ok((Vec::new(), answer));
        }
        // Undo with no number is about this change, whatever comes later (R18).
        let exact = if undo {
            to_value(&UndoInput {
                change: Some(id),
                choice,
            })
        } else {
            to_value(&RedoInput { change: Some(id) })
        }?;
        let act = act(write, &exact, record, &answer.effect)?;
        let applied = if undo {
            store.undo(id, how, &act)
        } else {
            store.redo(id, &act)
        }
        .map_err(problem)?;
        answer.change = Some(id);
        answer.version = applied.last().map_or(seen, |last| last.version);
        answer.dry_run = false;
        answer.undo = back(kind, &head);
        answer.patch = envelope
            .patch
            .then(|| applied.iter().flat_map(|one| one.changes.clone()).collect());
        Ok((applied, answer))
    }

    /// Makes what was written the budget everyone reads, and tells the follower.
    pub(crate) fn publish(&self, sql: &Connection, applied: Vec<Applied>, did: &str) {
        for one in applied {
            {
                let mut latest = self.latest.write().unwrap_or_else(PoisonError::into_inner);
                Arc::make_mut(&mut latest.register).apply(&one.changes);
                latest.budget = one.budget;
            }
            let following = self.follower.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(follower) = &*following {
                follower(Arc::new(Published {
                    version: one.version,
                    change: one.change,
                    kind: one.kind,
                    did: did.to_owned(),
                    patch: one.changes,
                    // It is written by now, and this read is all that could fail.
                    next: Next::read(sql).unwrap_or_default(),
                }));
            }
        }
    }

    fn publish_undo(&self, store: &Store, applied: Vec<Applied>, did: &str) {
        let last = applied.last().map(|one| one.change);
        for one in applied {
            let own = (Some(one.change) != last)
                .then(|| log::head(store.connection(), one.change).ok())
                .flatten()
                .map(|head| said(one.kind, &head.did));
            self.publish(store.connection(), vec![one], own.as_deref().unwrap_or(did));
        }
    }

    /// On a new day, adds the interest that is due. The budget does it itself. On a copy the log
    /// brings it, and a main server that was replaced adds none either (R41).
    pub fn new_day(&self) -> Result<(), Problem> {
        let now = self.clock.now();
        let is_done = || self.role() != Role::Main || *held(&self.looked) == Some(now.today);
        if is_done() {
            return Ok(());
        }
        let mut store = held(&self.store);
        // It may have become a copy while this waited.
        if is_done() {
            return Ok(());
        }
        while let Some((applied, did)) = add_interest(&mut store, now, now.today)? {
            self.publish(store.connection(), vec![applied], &did);
        }
        *held(&self.looked) = Some(now.today);
        Ok(())
    }

    fn change(&self, id: Id) -> Result<ChangeDetail, Problem> {
        self.needs_a_budget()?;
        let store = held(&self.store);
        let sql = store.connection();
        let head = log::head(sql, id).map_err(problem)?;
        let first = first(&store, &head)?;
        let now = self.clock.now();
        let budget = store.budget();
        let ledger = SqlLedger(sql);
        let context = Context {
            budget: &budget,
            ledger: &ledger,
            today: now.today,
            made_before: false,
            next_id: 0,
        };
        let rows = match &first {
            Some(first) => log::rows(sql, first.version).map_err(problem)?,
            None => Vec::new(),
        };
        let effect = first.as_ref().and_then(kept_effect);
        let month = effect
            .as_ref()
            .map_or(now.today.month(), |effect| effect.month);
        let (outcome, depends) = if head.applied {
            let depends = store.dependents(id).map_err(problem)?;
            (store.preview_undo(id, How::Alone).ok(), depends)
        } else {
            (store.preview_redo(id).ok(), Vec::new())
        };
        let taking_back = taking_back(&head, &budget, outcome.as_ref(), &depends, month);
        let choices = if depends.is_empty() {
            Vec::new()
        } else {
            choices(&store, id, month, now.today)
        };
        let change = view(head, &self.clock, now.today);
        let (title, rest) = in_two(&change.did);
        let when = match &change.made {
            Some(made) => format!("{} at {}. {}.", change.day, change.time, made.text),
            None => format!("{} at {}.", change.day, change.time),
        };
        let stayed = effect.as_ref().and_then(|effect| {
            let ready = &effect.ready_to_assign;
            let text = || format!("Ready to assign stayed at {}.", ready.after.text);
            (ready.before == ready.after).then(text)
        });
        Ok(ChangeDetail {
            title: title.to_owned(),
            words: rest.map_or(when.clone(), |rest| format!("{rest} {when}")),
            stayed,
            choices,
            effect,
            details: details(&rows, &context),
            taking_back,
            depends: depends
                .into_iter()
                .map(|later| LaterChange {
                    change: later.id,
                    did: later.did,
                })
                .collect(),
            change,
        })
    }
}

/// Adds the interest of one month to one loan, when some is due on a day, and says what it did.
fn add_interest(
    store: &mut Store,
    now: Now,
    today: Date,
) -> Result<Option<(Applied, String)>, Problem> {
    let budget = store.budget();
    let plan = {
        let ledger = SqlLedger(store.connection());
        let context = Context {
            budget: &budget,
            ledger: &ledger,
            today,
            made_before: false,
            next_id: store.next_id(),
        };
        budget
            .loans()
            .find_map(|loan| kanz_ops::writes::interest(loan, &context))
    };
    let Some(plan) = plan else { return Ok(None) };
    let after = store.preview(&plan.changes).map_err(problem)?;
    let effect = effect(&budget, &after, plan.month, plan.notes);
    let entry = Entry {
        operation: "interest".to_owned(),
        area: store_area(plan.area),
        did: plan.did,
        reason: None,
        automatic: true,
        door: Door::Budget.word().to_owned(),
    };
    let act = Act {
        at: now.at,
        record: plan.record,
        effect: Some(kept(&effect)?),
        ..Act::default()
    };
    let applied = store
        .commit(&entry, &act, plan.changes, None)
        .map_err(problem)?;
    Ok(Some((applied, entry.did)))
}

/// What a write asked, to know a retry from another write with the same key.
fn request(name: &str, input: &str) -> String {
    format!("{name} {input}")
}

/// What the log keeps about one time a change is applied that somebody asked for: what they wrote,
/// to know a retry, and what it meant (R18).
fn act(
    write: &Write<'_>,
    exact: &Value,
    record: Option<Id>,
    effect: &Effect,
) -> Result<Act, Problem> {
    let key = write.envelope.idempotency_key.clone();
    Ok(Act {
        at: write.now.at,
        connection: write.caller.who.connection(),
        record,
        effect: Some(kept(effect)?),
        keyed: key.map(|key| Keyed {
            key,
            request: request(write.name, &write.asked),
        }),
        made: Some(write.made),
        asked: Some(Asked {
            input: exact.to_string(),
            format: DATA_FORMAT,
        }),
    })
}

/// An effect as the log keeps it. [`kept_effect`] reads it.
fn kept(effect: &Effect) -> Result<String, Problem> {
    serde_json::to_string(effect).map_err(|error| Problem::new(Code::Internal, error.to_string()))
}

/// A change in a sentence, by what is done with it.
pub(crate) fn said(kind: ApplicationKind, did: &str) -> String {
    match kind {
        ApplicationKind::Do => did.to_owned(),
        ApplicationKind::Undo => format!("Undone: {did}"),
        ApplicationKind::Redo => format!("Redone: {did}"),
    }
}

/// How to reverse what was just done with a change. What the budget made itself is not undone.
fn back(kind: ApplicationKind, head: &ChangeHead) -> Option<NextStep> {
    let operation = match kind {
        ApplicationKind::Undo => "redo",
        _ if head.automatic => return None,
        _ => "undo",
    };
    Some(NextStep {
        operation: operation.to_owned(),
        change: head.id,
    })
}

fn kept_effect(head: &ApplicationHead) -> Option<Effect> {
    serde_json::from_str(head.effect.as_deref()?).ok()
}

/// The first time a change was applied.
fn first(store: &Store, head: &ChangeHead) -> Result<Option<ApplicationHead>, Problem> {
    log::first_of(store.connection(), head.id).map_err(problem)
}

/// What a file has as the answer to a write that was sent before with the same key.
fn first_answer(
    sql: &Connection,
    envelope: &Envelope,
    request: &str,
) -> Result<Option<WriteResult>, Problem> {
    let Some(key) = envelope.key() else {
        return Ok(None);
    };
    let Some(done) = log::by_key(sql, key).map_err(problem)? else {
        return Ok(None);
    };
    if done.request.as_deref() != Some(request) {
        return Err(Problem::new(
            Code::KeyReused,
            "This idempotency key was used for another write.",
        )
        .next("Choose a new key."));
    }
    let patch = if envelope.patch {
        Some(log::rows(sql, done.version).map_err(problem)?)
    } else {
        None
    };
    let effect = kept_effect(&done)
        .ok_or_else(|| Problem::new(Code::Internal, "The first result cannot be read."))?;
    Ok(Some(WriteResult {
        did: said(done.kind, &done.change.did),
        leaves: effect.leaves(),
        effect,
        undo: back(done.kind, &done.change),
        change: Some(done.change.id),
        version: done.version,
        dry_run: false,
        record: done.record,
        patch,
    }))
}

/// What a step from one budget to another does: "puts 300.00 back in Eating out".
fn moves(before: &Budget, after: &Budget, month: kanz_core::Month) -> String {
    let effect = effect(before, after, month, Vec::new());
    let difference =
        |one: &kanz_ops::Moved| (one.after.money() - one.before.money(), one.name.clone());
    let moved: Vec<_> = effect
        .categories
        .iter()
        .chain(&effect.accounts)
        .map(difference)
        .collect();
    let more = moved
        .iter()
        .filter(|(by, _)| by.is_positive())
        .max_by_key(|(by, _)| *by);
    let less = moved.iter().min_by_key(|(by, _)| *by);
    let format = before.format();
    match (more, less) {
        (Some((by, name)), _) => format!("puts {} back in {name}", format.money(*by)),
        (None, Some((by, name))) => format!("takes {} out of {name}", format.money(by.abs())),
        (None, None) => "moves no money".to_owned(),
    }
}

/// The most changes that are tried out to say what undoing them would do.
const TRIED: usize = 25;

/// What can be done about the later changes that depend on one, and what each would do.
fn choices(store: &Store, change: Id, month: kanz_core::Month, today: Date) -> Vec<ChoiceView> {
    let budget = store.budget();
    let try_out = |how| store.preview_undo_of(change, how, TRIED);
    let mut choices = Vec::new();
    let later = match try_out(How::WithLater) {
        Ok(outcome) => {
            let moves = moves(&budget, &outcome.budget, month);
            Some(match outcome.heads.len().saturating_sub(1) {
                1 => format!("One later change goes too. It {moves}."),
                several => format!("{several} later changes go too. It {moves}."),
            })
        }
        Err(StoreError::TooMany) => {
            Some("Every later change that depends on it goes too.".to_owned())
        }
        Err(_) => None,
    };
    choices.extend(later.map(|would| ChoiceView {
        choice: Choice::UndoLater,
        would,
    }));
    if let Ok(outcome) = try_out(How::Balance(today)) {
        let moves = moves(&budget, &outcome.budget, month);
        choices.push(ChoiceView {
            choice: Choice::Balance,
            would: format!("The later changes stay. A new entry of today {moves}."),
        });
    }
    choices
}

/// "Undoing puts 300.00 back in Eating out. Nothing after it depends on it."
fn taking_back(
    head: &ChangeHead,
    budget: &Budget,
    outcome: Option<&Outcome>,
    depends: &[ChangeHead],
    month: kanz_core::Month,
) -> String {
    let word = if head.applied { "Undoing" } else { "Redoing" };
    if head.automatic && head.applied {
        return "The budget made this change itself.".to_owned();
    }
    let first = outcome.map(|outcome| format!("{word} {}.", moves(budget, &outcome.budget, month)));
    let second = match depends.len() {
        0 if outcome.is_none() => "It cannot go back as things are.".to_owned(),
        0 => "Nothing after it depends on it.".to_owned(),
        1 => "A later change depends on it.".to_owned(),
        several => format!("{several} later changes depend on it."),
    };
    first.map_or(second.clone(), |first| format!("{first} {second}"))
}
