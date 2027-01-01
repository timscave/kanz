//! Runs the operations on one budget: reads side by side, writes one at a time.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

use kanz_core::{Budget, Change, Date, Id, Snapshot};
use kanz_ops::{Code, Context, Effect, LaterChange, PROVISIONAL, Plan, Planned, Problem, effect};
use kanz_store::log::{self, ApplicationHead, Words};
use kanz_store::{
    Act, ApplicationKind, Applied, Asked, ChangeHead, Connected, Entry, Given, How, Keyed, Machine,
    Made, Outcome, Place, Standing, Store, StoreError, device_hashes, find_connection,
    is_connected, leave_offline, open_here, open_reader, step, twice,
};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::compare::unchanged_since;
use crate::damage::Known;
use crate::details::details;
use crate::log::{
    ChangeDetail, Choice, ChoiceView, GetChangeInput, RedoInput, UndoInput, in_two, store_area,
    view,
};
use crate::offline::{self, Offline};
use crate::queue::is_of_the_machine;
use crate::register::Register;
use crate::registry::{Operation, Reading, Run, operation};
use crate::token::random_text;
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
type WhenGone = Box<dyn Fn() + Send + Sync>;

pub struct Commands {
    path: PathBuf,
    /// The history of the budget, as `queue.db` had it when the file was opened (R50).
    history: String,
    /// Which budget it is. A copy of the file has the same.
    identity: String,
    /// The name of this machine, for the keys of what is changed here (R7).
    name: String,
    clock: Arc<Clock>,
    limits: RwLock<Limits>,
    /// Before the store, so that it is the last to close: SQLite then moves its log into the file. Each with
    /// what [`Place::touches`] said when it was opened: one from before may remember other pages.
    pub(crate) readers: Mutex<Vec<(u64, Connection)>>,
    pub(crate) store: Mutex<Store>,
    /// What belongs to this machine: the connected apps and the admin log. Whichever budget is
    /// open, it is the one beside it (R3). An `offline.db` shares it with the budget it was made from,
    /// with all that is in an [`Arc`] here.
    pub(crate) machine: Arc<Mutex<Machine>>,
    /// What the machine is, as `queue.db` says it. It is kept here, since another program may hold up
    /// that file and each write asks.
    role: Arc<RwLock<Role>>,
    /// How many times something that was set aside was queued again. An `offline.db` from before lacks it.
    pub(crate) let_go: Arc<AtomicU64>,
    /// Whether anything ever was in the queue of this machine. A main server that never was a copy need
    /// not look there, so nobody who holds up `queue.db` holds up its writes.
    pub(crate) has_a_queue: Arc<AtomicBool>,
    /// Whether something that waits here could not be made on this main server (R43). It is tried again before
    /// the next write.
    pub(crate) is_unmade: Arc<AtomicBool>,
    /// Why nothing of the budget can be asked: it still has to come to this copy, or another file took its
    /// place (R4). Nothing where it is here.
    pub(crate) missing: RwLock<Option<Problem>>,
    /// The version of the budget that was here before that.
    pub(crate) had: AtomicU64,
    /// Where the file is, and how this program left it.
    pub(crate) place: Arc<Place>,
    /// Whether the file of a copy can still be read. Whoever has this waits for nothing else here.
    pub(crate) known: Mutex<Known>,
    /// The latest version, for reads while a write runs.
    pub(crate) latest: RwLock<Latest>,
    /// What History is searched by.
    words: Mutex<Words>,
    follower: RwLock<Option<Follower>>,
    /// Ends what a connection has open.
    when_revoked: Arc<RwLock<Option<WhenRevoked>>>,
    /// Sends those who follow the budget back to ask for it.
    pub(crate) when_gone: RwLock<Option<WhenGone>>,
    /// The hash of the token of each device, and its number: all that is needed to say no to somebody
    /// on the network. Who is let in is always looked up in the file.
    devices: Arc<RwLock<HashMap<String, Id>>>,
    /// The day interest was last looked at. Whoever has the budget may take this, and never the other
    /// way round: each would wait for the other one.
    pub(crate) looked: Mutex<Option<Date>>,
    /// One backup is made at a time.
    pub(crate) backing_up: Mutex<()>,
    /// And one copy to send.
    pub(crate) sending: Mutex<()>,
    /// What there is more of an `offline.db`. Nothing for the budget of this machine.
    pub(crate) offline: Option<Offline>,
}

/// A write that somebody asked for.
pub(crate) struct Write<'a> {
    pub(crate) operation: &'a Operation,
    /// What was asked, to know a retry from another write with the same key.
    pub(crate) request: String,
    /// The key that the change has everywhere and for good (R7). Nothing for a dry run.
    pub(crate) key: Option<String>,
    pub(crate) envelope: Envelope,
    pub(crate) caller: Caller,
    pub(crate) now: Now,
    /// When it was made. That day is today for it.
    pub(crate) made: Made,
    /// Whether it is counted among the changes of who asks already.
    pub(crate) is_counted: bool,
    /// Whether the caller named the change that is undone or redone.
    pub(crate) names_it: bool,
    /// The numbers it had on an `offline.db` before, which it gets again there (R20).
    pub(crate) had: Given,
    /// The groups and categories in it that its caller has never seen: see [`Commands::as_it_is_here`].
    pub(crate) of_others: BTreeSet<Id>,
}

/// What a write would do to the budget, worked out and not saved.
pub(crate) struct Worked {
    /// In a sentence, as History will say it.
    pub(crate) did: String,
    pub(crate) exact: Value,
    pub(crate) effect: Effect,
    pub(crate) changes: Vec<Change>,
    /// How many versions it takes.
    pub(crate) versions: u64,
    record: Option<Id>,
    pub(crate) way: Way,
    pub(crate) takes_back: TakesBack,
}

/// What an undo or a redo rests on beside the records that it changes (R24). Nothing for any other write.
#[derive(Default)]
pub(crate) struct TakesBack {
    /// What the change did that it is about. A balance leaves those records alone, and is worked out from them.
    pub(crate) did: Vec<Change>,
    /// The other changes that go with it, by the last version of each.
    pub(crate) with: Vec<u64>,
}

/// The interest of one month for one loan, not added yet.
struct Interest {
    /// The account of the loan.
    loan: Id,
    plan: Plan,
}

/// How a write is saved.
pub(crate) enum Way {
    /// As a new change.
    New(kanz_ops::Area),
    /// By taking back one that is there, or putting it back.
    Again(Box<ChangeHead>, ApplicationKind, How),
}

/// What there is of a write that was sent before with the same key (R13).
pub(crate) enum Before {
    /// Its first answer.
    Done(Box<Answered>),
    /// It is in the queue, and the main server may not have it yet.
    Waits(Id),
}

/// The budget and its register at one version.
#[derive(Clone, Default)]
pub(crate) struct Latest {
    budget: Arc<Budget>,
    register: Arc<Register>,
    /// The version it began at, when that one is in no file: that of an `offline.db` (R20).
    began: u64,
}

/// More are opened when more reads run at once, and closed after.
const READERS_KEPT: usize = 4;
/// The most changes a client catches up on one by one.
const MOST_MISSED: u32 = 500;
const HOUR: i64 = 3600;
/// How long a read looks again by itself for what a write is about to have in memory.
const PATIENCE: Duration = Duration::from_secs(1);
/// Beside the budget. The server reads the limits there.
pub const SETTINGS_FILE: &str = "kanz.toml";

pub(crate) fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sql_problem(error: rusqlite::Error) -> Problem {
    problem(error.into())
}

pub(crate) fn to_value(answer: &impl Serialize) -> Result<Value, Problem> {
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
    machine: Arc<Mutex<Machine>>,
    /// Whether the file is still the one that was closed.
    pub place: Arc<Place>,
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
    pub fn machine(&self) -> impl std::ops::Deref<Target = Machine> + '_ {
        held(&self.machine)
    }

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
        crate::formats::bring_the_queue(&machine)?;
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
        let missing = read.is_none().then(|| crate::not_here(None));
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
            role: Arc::new(RwLock::new(Role::of(&standing))),
            history: standing.history,
            name: standing.name,
            identity,
            let_go: Arc::default(),
            has_a_queue: Arc::new(AtomicBool::new(machine.has_a_queue().map_err(problem)?)),
            is_unmade: Arc::default(),
            missing: RwLock::new(missing),
            had: AtomicU64::default(),
            place: Arc::clone(store.place()),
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
            machine: Arc::new(Mutex::new(machine)),
            readers: Mutex::default(),
            follower: RwLock::default(),
            when_revoked: Arc::default(),
            when_gone: RwLock::default(),
            devices: Arc::default(),
            looked: Mutex::default(),
            backing_up: Mutex::default(),
            sending: Mutex::default(),
            offline: None,
        };
        opened.read_machine()?;
        if opened.has_a_budget() {
            opened.look_for_the_queue(&held(&opened.store))?;
            opened.keeps_a_log_from_before();
        }
        Ok(opened)
    }

    /// What it takes to open the budget here once more. An `offline.db` is made of it again (R2).
    pub fn to_open_again(&self) -> Again {
        Again {
            path: self.confirmed().path.clone(),
            clock: Arc::clone(&self.clock),
            limits: self.limits(),
        }
    }

    /// Closes the budget, so that another file can take its place. An `offline.db` is left before that:
    /// see [`Self::leave_offline`].
    pub fn close(self) -> Closed {
        // Whatever became of the file is noted while the machine is here.
        let _ = self.needs_a_budget();
        let again = self.to_open_again();
        let Self {
            readers,
            store,
            machine,
            place,
            ..
        } = self;
        drop(readers);
        // Whatever fails, the file is closed. A log that is left of it is kept with it.
        let _ = store
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .close();
        Closed {
            machine,
            place,
            again,
        }
    }

    /// The budget of an `offline.db` that was just copied from the one here, before anything is made on
    /// it. It has a version of its own, so nobody who has one of `kanz.db` can follow it.
    pub(crate) fn with_offline(&self, store: Store, offline: Offline) -> Self {
        let Latest { register, .. } = self.latest();
        let (budget, place) = (store.budget(), Arc::clone(store.place()));
        Self {
            path: store.path().to_owned(),
            history: self.history.clone(),
            identity: self.identity.clone(),
            name: self.name.clone(),
            clock: Arc::clone(&self.clock),
            limits: RwLock::new(self.limits()),
            readers: Mutex::default(),
            latest: RwLock::new(Latest {
                began: budget.version,
                budget,
                register,
            }),
            store: Mutex::new(store),
            machine: Arc::clone(&self.machine),
            role: Arc::clone(&self.role),
            let_go: Arc::clone(&self.let_go),
            has_a_queue: Arc::clone(&self.has_a_queue),
            is_unmade: Arc::clone(&self.is_unmade),
            missing: RwLock::default(),
            had: AtomicU64::default(),
            place,
            known: Mutex::default(),
            words: Mutex::new(held(&self.words).clone()),
            follower: RwLock::default(),
            when_revoked: Arc::clone(&self.when_revoked),
            when_gone: RwLock::default(),
            devices: Arc::clone(&self.devices),
            looked: Mutex::default(),
            backing_up: Mutex::default(),
            sending: Mutex::default(),
            offline: Some(offline),
        }
    }

    /// Leaves an `offline.db` that nobody has any more, and the budget that it was made from is what there is.
    /// The one of this machine stays as it is.
    pub fn leave_offline(self) -> Arc<Self> {
        let is_one = self.is_offline();
        let confirmed = self.close_offline();
        if is_one {
            confirmed.forget_offline();
            step("offline.db is left");
        }
        confirmed
    }

    /// The same, and the file stays until somebody says what becomes of it: another budget may be about to come.
    pub fn close_offline(mut self) -> Arc<Self> {
        let Some(offline) = self.offline.take() else {
            return Arc::new(self);
        };
        let Self { readers, store, .. } = self;
        drop(readers);
        (store.into_inner().unwrap_or_else(PoisonError::into_inner)).close_offline();
        offline.confirmed
    }

    /// Removes an `offline.db` that was left, once all of the budget here can be read. Otherwise it is the last
    /// whole one, and it is kept (R2). Nobody may have it open.
    pub fn forget_offline(&self) {
        let when = self.clock().now().name();
        // One that stays, as on a disk that fails, is looked at again by the next start.
        let is_here = leave_offline(self.path(), &when, self.has_a_budget());
        if is_here.is_ok_and(|is_here| !is_here) {
            self.has_found_damage();
        }
    }

    pub(crate) fn role(&self) -> Role {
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

    /// Tells once when nothing of the budget can be asked any more, since another file took its place.
    /// There is one who is told, and another takes its place.
    pub fn when_gone(&self, told: impl Fn() + Send + Sync + 'static) {
        let mut when = self
            .when_gone
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *when = Some(Box::new(told));
    }

    /// The store, for something that `who` asked. Whoever waits for it may be revoked meanwhile, and
    /// was let in before that. So the machine is asked again here. One that is revoked a moment later
    /// has this write done before that is answered: see [`Self::cutting`].
    pub(crate) fn store_for(&self, who: Who) -> Result<MutexGuard<'_, Store>, Problem> {
        self.needs_a_budget()?;
        let mut store = self.turn_of(who)?;
        // Another file may have been found while this waited.
        self.is_in_place(&mut store)?;
        Ok(store)
    }

    /// The same on a machine that may be without a budget. What became of the file is not looked at.
    pub(crate) fn turn_of(&self, who: Who) -> Result<MutexGuard<'_, Store>, Problem> {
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

    /// The version of the budget here, or of the one that was here last when it is lost. An `offline.db` that was
    /// made of it goes on, and what is asked there may name it.
    pub(crate) fn last_version(&self) -> u64 {
        self.budget().version.max(self.had.load(Ordering::Acquire))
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

    /// What belongs to this machine: who may connect, and the admin log. For a moment only, since
    /// each write of a connected app asks it. Never take the store while it is held.
    pub fn machine(&self) -> impl std::ops::Deref<Target = Machine> + '_ {
        held(&self.machine)
    }

    /// Everything wrong with the books: the file against its log, and the memory against the file.
    pub fn check(&self) -> Result<Vec<String>, Problem> {
        self.read_in_place(|| self.check_once())
    }

    fn check_once(&self) -> Result<Vec<String>, Problem> {
        let store = self.opened()?;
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
                let input = self.in_numbers_here(operation, input)?;
                // Most reads never look at the file, so they do not wait for it.
                let mut found = self.reading(|reading| answer(input.clone(), &reading.context))?;
                if name == kanz_ops::reads::GET_OVERVIEW.definition.name {
                    self.count_conflicts(&mut found["to_do"])?;
                }
                Ok(Answered::here(found))
            }
            Run::Look(answer) => {
                let input = self.in_numbers_here(operation, input)?;
                self.reading(|reading| answer(input.clone(), reading))
                    .map(Answered::here)
            }
            Run::GetChange => {
                let input = self.in_numbers_here(operation, input)?;
                let input: GetChangeInput = kanz_ops::read_input(input)?;
                let change = self.read_in_place(|| self.change(input.change))?;
                to_value(&change).map(Answered::here)
            }
            Run::Write(_) | Run::Undo | Run::Redo => {
                let answered = self.write(history, operation, input, caller)?;
                answered.ok_or_else(offline::behind)
            }
        }
    }

    /// What was set aside waits for a person as well, and is in no budget.
    fn count_conflicts(&self, to_do: &mut Value) -> Result<(), Problem> {
        let conflicts = self.machine().how_many_wait().map_err(problem)?.conflicts;
        let count = to_do["count"].as_u64().unwrap_or(0) + u64::from(conflicts);
        to_do["conflicts"] = conflicts.into();
        to_do["count"] = count.into();
        Ok(())
    }

    /// Runs a read on the file and the budget of one same version.
    pub(crate) fn reading<T>(
        &self,
        read: impl Fn(&Reading<'_>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let answer = self.read_in_place(|| self.reading_here(&read));
        if (answer.as_ref()).is_err_and(|problem| problem.code == Code::Internal) {
            self.doubts_its_file();
        }
        answer
    }

    fn reading_here<T>(
        &self,
        read: impl FnOnce(&Reading<'_>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let touches = self.place.touches();
        let kept = {
            let mut readers = held(&self.readers);
            readers.retain(|(then, _)| *then == touches);
            readers.pop()
        };
        let sql = match kept {
            Some((_, sql)) => sql,
            None => open_reader(&self.path).map_err(problem)?,
        };
        let answer = self.reading_with(&sql, read);
        if sql.execute_batch("COMMIT").is_ok() {
            let mut readers = held(&self.readers);
            if readers.len() < READERS_KEPT {
                readers.push((touches, sql));
            }
        }
        answer
    }

    fn reading_with<T>(
        &self,
        sql: &Connection,
        read: impl FnOnce(&Reading<'_>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let (began, touches) = (Instant::now(), self.place.touches());
        // Whoever has this knows that no write runs.
        let mut alone = None;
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
            sql.execute_batch("COMMIT").map_err(sql_problem)?;
            let was_alone = alone.take().is_some();
            // It is of another file.
            self.needs_a_budget()?;
            if self.place.touches() != touches {
                return Err(Problem::new(Code::Busy, "kanz.db was opened again."));
            }
            if was_alone {
                return Err(self.is_written_by_another());
            }
            // A write is between the file and the memory. One that takes long is waited for.
            if began.elapsed() > PATIENCE {
                alone = Some(held(&self.store));
            } else {
                std::thread::yield_now();
            }
        };
        drop(alone);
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

    /// What there is of a write that was sent before with the same key, whichever file it was made on
    /// (R13). It is looked for before anything is compared, once the write has the file to itself, and
    /// in the queue first: that one knows it without a budget too. With `has_all` a copy has everything
    /// that its main server has.
    pub(crate) fn before(
        &self,
        store: &Store,
        envelope: &Envelope,
        wanted: &Wanted<'_>,
        has_all: bool,
    ) -> Result<Option<Before>, Problem> {
        let Some(given) = envelope.key() else {
            return Ok(None);
        };
        // One from before `0004` has no name, and the key of a change that a device made has one.
        let keys = match envelope.made_at {
            Some(_) => vec![given.to_owned()],
            None => vec![self.key_here(given), given.to_owned()],
        };
        // What was set aside here can come from another machine, where a person kept it. Then it is made, and
        // the row is over (R14). So for that one only the budget says whether it was made before.
        let is_asked_here = envelope.made_at.is_none();
        for key in keys.iter().filter(|_| is_asked_here && self.has_a_queue()) {
            let row = held(&self.machine).queued_as(key).map_err(problem)?;
            if let Some(row) = row {
                is_the_same(&row.request, &wanted.request)?;
                let became = self.became(store, &row, envelope.patch, has_all);
                return became.map(Some);
            }
        }
        // Whoever has the store looks at the file, before this and after.
        if let Some(why) = self.missing() {
            return Err(why);
        }
        let look = |sql: &Connection| {
            for key in &keys {
                if self.is_in(sql, key, store, envelope, wanted)? {
                    return first_answer(sql, key, envelope.patch);
                }
            }
            Ok(None)
        };
        // What only an `offline.db` has is in the queue.
        let first = match self.in_kanz_db(store, look) {
            Err(failed) if self.is_offline() && is_of_the_machine(&failed) => {
                self.was_in_kanz_db(store, look)?
            }
            first => first?,
        };
        let done = |answer: WriteResult| {
            Ok(Before::Done(Box::new(Answered {
                value: to_value(&answer)?,
                of_this_file: !self.is_offline(),
            })))
        };
        first.map(done).transpose()
    }

    /// Whether a log has a write with this key. It is refused when it was another write, or when nobody can
    /// tell.
    ///
    /// The queue has what the caller asked, and this is for a key that no row has any more. A main server
    /// keeps what a copy sent, and that is exact (R18). So the words of the caller are made exact too.
    fn is_in(
        &self,
        sql: &Connection,
        key: &str,
        store: &Store,
        envelope: &Envelope,
        wanted: &Wanted<'_>,
    ) -> Result<bool, Problem> {
        let Some(done) = log::by_key(sql, key).map_err(problem)? else {
            return Ok(false);
        };
        // What another machine sends is as exact as it gets.
        let is_exact = envelope.made_at.is_some();
        let is_it = done.request.as_ref().is_some_and(|first| {
            let exact = || self.exact(store, wanted, done.change.id);
            *first == wanted.request || !is_exact && exact().as_ref() == Some(first)
        });
        if is_it {
            return Ok(true);
        }
        let did = said(done.kind, &done.change.did);
        Err(Problem::new(
            Code::KeyReused,
            format!("This key was used before, and this was done with it: {did}."),
        )
        .next("If that is what you meant, it is done. For another write, choose a new key."))
    }

    /// The request of a write with nothing left to look up on the budget as it is now. When that one has
    /// it all already, it is looked up as if the change that did it was not there. Nothing when it cannot
    /// be told any more.
    fn exact(&self, store: &Store, wanted: &Wanted<'_>, change: Id) -> Option<String> {
        let Run::Write(plan) = wanted.operation.run else {
            return None;
        };
        let ledger = SqlLedger(store.connection());
        let on = |budget: &Budget| {
            let context = Context {
                budget,
                ledger: &ledger,
                today: self.clock.now().today,
                made_before: false,
                next_id: store.next_id(),
            };
            plan(wanted.input.clone(), &context)
        };
        let planned = match on(&store.budget()) {
            Err(problem) if problem.code == Code::NothingToDo => {
                on(&store.preview_undo(change, How::Alone).ok()?.budget)
            }
            planned => planned,
        };
        Some(request(wanted.operation.name(), &planned.ok()?.exact))
    }

    fn has_a_queue(&self) -> bool {
        self.has_a_queue.load(Ordering::Acquire)
    }

    /// Whether a write of somebody can be one that is in the queue here, or in the list of conflicts. Another
    /// machine may have it too, and send it first (R14).
    pub fn may_have_ended_a_row(&self, who: Who) -> bool {
        who.is_a_device() && self.has_a_queue()
    }

    /// The key of a change that is made on this machine (R7).
    pub(crate) fn key_here(&self, given: &str) -> String {
        format!("{}/{given}", self.name)
    }

    /// The key that a write gets for good. The one of a device has it already, and tells when the
    /// change was made. Whoever sends none gets a random one.
    pub(crate) fn key_of(&self, envelope: &Envelope) -> Option<String> {
        if envelope.dry_run {
            return None;
        }
        match envelope.idempotency_key.as_deref() {
            Some(key) if envelope.made_at.is_some() => Some(key.to_owned()),
            Some(key) => Some(self.key_here(key)),
            None => Some(self.key_here(&random_text())),
        }
    }

    /// Refuses a write for another history than that of this file.
    pub(crate) fn is_for_this(&self, history: &str) -> Result<(), Problem> {
        if history == self.history {
            Ok(())
        } else {
            Err(kanz_ops::replaced())
        }
    }

    /// Refuses a write where the log alone changes the budget, and on a main server that was replaced
    /// (R41). Those of a copy go another way: see [`crate::queue`].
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

    /// Nothing when this is an `offline.db` that has to be made again first: see [`Self::write_here`].
    pub(crate) fn write(
        &self,
        history: &str,
        operation: &Operation,
        mut input: Value,
        caller: Caller,
    ) -> Result<Option<Answered>, Problem> {
        let mut envelope = Envelope::take(&mut input)?;
        made::may_tell(&envelope, caller.who)?;
        let wanted = Wanted::new(operation, &input);
        let mut store = self.store_for(caller.who)?;
        if self.role() == Role::Main && !envelope.dry_run && self.is_unmade.load(Ordering::Acquire)
        {
            // What fails again still waits.
            let _ = self.make_all(&mut store);
        }
        let before = self.steadily(&mut store, |store| {
            Ok(match self.before(store, &envelope, &wanted, false)? {
                Some(Before::Done(answer)) => Some(*answer),
                Some(Before::Waits(row)) => {
                    Some(self.is_queued_in(store.connection(), row, envelope.patch)?)
                }
                None => None,
            })
        })?;
        if before.is_some() {
            return Ok(before);
        }
        self.is_for_this(history)?;
        let request = wanted.request;
        let (input, of_others) = self.as_it_is_here(operation, input, &mut envelope)?;
        if let Some(offline) = &self.offline {
            let input = (input, of_others);
            return self.write_offline(offline, store, operation, request, envelope, input, caller);
        }
        let write = Write {
            of_others,
            ..self.steadily(&mut store, |store| {
                self.may_be_made(store, operation, &request, &envelope, caller)
            })?
        };
        let answer = self.make_in(&mut store, &write, input, |_, _| Ok(()))?;
        if self.ends_its_row(&store, &write, &answer) {
            // Another machine sent what was set aside here. Nobody else makes what waited for it, and one
            // that fails now still waits.
            let _ = self.make_all(&mut store);
        }
        drop(store);
        if !envelope.dry_run && write.made.on.month() < write.now.today.month() {
            // The months since then can have interest now that they had not.
            *held(&self.looked) = None;
            // The change is saved. What fails here is tried again by the next request.
            let _ = self.new_day();
        }
        to_value(&answer).map(Answered::here).map(Some)
    }

    /// Whether a new change may be made here, and what it is made with.
    fn may_be_made<'a>(
        &self,
        store: &Store,
        operation: &'a Operation,
        request: &str,
        envelope: &Envelope,
        caller: Caller,
    ) -> Result<Write<'a>, Problem> {
        self.may_change(envelope)?;
        let now = self.clock.now();
        let made = self.made(store, envelope, now)?;
        // R26: only the copy decides whether what was changed meanwhile is in the way.
        let is_later = |based_on| based_on != store.budget().version;
        if caller.who.is_a_device() && envelope.based_on.is_some_and(is_later) {
            return Err(problem(StoreError::Stale(Vec::new())));
        }
        Ok(Write {
            operation,
            request: request.to_owned(),
            key: self.key_of(envelope),
            envelope: envelope.clone(),
            caller,
            now,
            made,
            is_counted: false,
            names_it: true,
            had: Given::default(),
            of_others: BTreeSet::new(),
        })
    }

    /// When a write was made. What it says of the budget has to be true of this one: no version is
    /// later than the one it has, and no change is older than the budget.
    fn made(&self, store: &Store, envelope: &Envelope, now: Now) -> Result<Made, Problem> {
        kanz_ops::is_a_version(envelope.based_on, store.budget().version)?;
        let began = log::began(store.connection()).map_err(problem)?;
        made::made(envelope, now, began.map(|at| self.clock.date(at)))
    }

    /// Works out what a write does to the budget as it is now. `seen` is the version before anything of
    /// it was written.
    pub(crate) fn work_out(
        &self,
        store: &Store,
        seen: u64,
        write: &Write<'_>,
        input: Value,
    ) -> Result<Worked, Problem> {
        let worked = match write.operation.run {
            Run::Write(plan) => self.planned(store, seen, write, input, plan),
            Run::Undo | Run::Redo => self.reversed(store, seen, write, input),
            Run::Read(_) | Run::Look(_) | Run::GetChange => {
                Err(Problem::new(Code::Internal, "This is no write."))
            }
        };
        self.was_in_place()?;
        worked
    }

    fn planned(
        &self,
        store: &Store,
        seen: u64,
        write: &Write<'_>,
        input: Value,
        plan: impl FnOnce(Value, &Context<'_>) -> Result<Planned, Problem>,
    ) -> Result<Worked, Problem> {
        let before = store.budget();
        let Planned { plan, exact, .. } = {
            let ledger = SqlLedger(store.connection());
            let context = self.context(write, store, &before, &ledger);
            let mut planned = plan(input, &context)?;
            let changes = &mut planned.plan.changes;
            changes.retain(|change| !change.changes_nothing());
            if changes.is_empty() {
                return Err(Problem::nothing_to_do("Nothing changes."));
            }
            self.within_limits(store, write, changes, &context)?;
            if self.is_offline() {
                offline::number(&mut planned.plan, &write.had, store.next_id());
            }
            planned
        };
        let after = store.preview(&plan.changes).map_err(problem)?;
        kanz_ops::writes::fits(&before, &after, &plan.changes)?;
        let effect = effect(&before, &after, plan.month, plan.notes);
        if let Some(based_on) = write.envelope.based_on.filter(|_| !write.envelope.dry_run) {
            unchanged_since(store, &plan.changes, based_on, seen, &write.of_others)?;
        }
        Ok(Worked {
            did: plan.did,
            exact,
            effect,
            changes: plan.changes,
            versions: 1,
            record: plan.record,
            way: Way::New(plan.area),
            takes_back: TakesBack::default(),
        })
    }

    /// Saves what was worked out on the budget as it is.
    pub(crate) fn save(
        &self,
        store: &mut Store,
        write: &Write<'_>,
        worked: Worked,
    ) -> Result<(Vec<Applied>, WriteResult), Problem> {
        let act = self.act(write, &worked)?;
        let patch = write.envelope.patch;
        let (applied, change, undo) = match worked.way {
            Way::New(area) => {
                let entry = Entry {
                    operation: write.operation.name().to_owned(),
                    area: store_area(area),
                    did: worked.did.clone(),
                    reason: write.envelope.reason.clone(),
                    automatic: false,
                    door: write.caller.door.word().to_owned(),
                };
                let applied = store
                    .commit(&entry, &act, worked.changes, None)
                    .map_err(problem)?;
                let undo = NextStep {
                    operation: "undo".to_owned(),
                    change: applied.change,
                };
                let change = applied.change;
                (vec![applied], change, Some(undo))
            }
            Way::Again(head, kind, how) => {
                let applied = match kind {
                    ApplicationKind::Redo => store.redo(head.id, &act),
                    ApplicationKind::Do | ApplicationKind::Undo => store.undo(head.id, how, &act),
                };
                (applied.map_err(problem)?, head.id, back(kind, &head))
            }
        };
        let answer = WriteResult {
            did: worked.did,
            leaves: worked.effect.leaves(),
            effect: worked.effect.into(),
            undo,
            change: Some(change),
            version: applied.last().map_or(0, |last| last.version),
            dry_run: false,
            queued: self.is_offline(),
            record: worked.record,
            patch: patch.then(|| applied.iter().flat_map(|one| one.changes.clone()).collect()),
        };
        Ok((applied, answer))
    }

    /// Makes a change that was compared, and tells about it. It is worked out and saved in one transaction.
    /// `first` is done when it is known what the change does, and before a byte of it is written.
    ///
    /// When it was made in a month that has not begun here, the interest up to that month comes
    /// first (R32), and stays only when the change does.
    pub(crate) fn make_in(
        &self,
        store: &mut Store,
        write: &Write<'_>,
        input: Value,
        mut first: impl FnMut(&mut Store, &Worked) -> Result<(), Problem>,
    ) -> Result<WriteResult, Problem> {
        let &Write { now, made, .. } = write;
        let seen = store.budget().version;
        let works_out = |store: &mut Store| {
            let mut interest = Vec::new();
            if made.on.month() > now.today.month() {
                while let Some(due) = self.interest_due(store, made.on)? {
                    interest.push(self.add_interest(store, now, &due)?);
                }
            }
            if self.is_offline() {
                offline::keep(store, &write.had);
            }
            let worked = self.work_out(store, seen, write, input.clone())?;
            if self.is_offline() {
                offline::is_final(store, write.operation, &worked)?;
            }
            Ok((interest, worked))
        };
        if write.envelope.dry_run {
            let (_, worked) = self.tries(store, works_out)?;
            return Ok(would(worked, seen, write.envelope.patch));
        }
        let ((interest, applied, answer), told) = self.saves(store, |store| {
            let (interest, worked) = works_out(store)?;
            first(store, &worked)?;
            let (applied, answer) = self.save(store, write, worked)?;
            Ok((interest, applied, answer))
        })?;
        if write.caller.who.is_a_device() {
            step("the change of a device is saved");
        }
        for (one, did) in interest {
            self.publish(store.connection(), vec![one], &did);
        }
        self.publish_undo(store, applied, &answer.did);
        told.map(|()| answer)
    }

    /// Notes in the queue that a change was made on this main server (R14), and answers whether others that
    /// waited for it are queued again. It is saved, whatever becomes of its row: the next start looks at
    /// it again.
    pub(crate) fn ends_its_row(
        &self,
        store: &Store,
        write: &Write<'_>,
        answer: &WriteResult,
    ) -> bool {
        let Some(key) = write.key.as_ref().filter(|_| self.has_a_queue()) else {
            return false;
        };
        let (budget, at) = (store.connection(), write.now.at);
        let released = held(&self.machine).is_over(budget, key, answer.version, at);
        released.is_ok_and(|released| released.is_some_and(|released| !released.is_empty()))
    }

    /// Refuses what is over a limit of who asks. The owner has none, and neither has another machine
    /// of the owner's: that one holds its own assistant and scripts to their limits.
    fn within_limits(
        &self,
        store: &Store,
        write: &Write<'_>,
        changes: &[Change],
        context: &Context<'_>,
    ) -> Result<(), Problem> {
        let limits = self.limits();
        let (connection, limit, name, next) = match write.caller.who {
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
        // Counted only where it matters. No change is in both: what went through the queue has no
        // connection in the budget (R34).
        let made = match limit.changes_an_hour {
            Some(_) => {
                let since = write.now.at - HOUR;
                let here = log::made_since(store.connection(), connection, since);
                let queued = match self.has_a_queue() {
                    true => held(&self.machine).queued_since(connection, since),
                    false => Ok(0),
                };
                here.map_err(problem)? + queued.map_err(problem)?
            }
            None => 0,
        };
        let made = made.saturating_sub(u32::from(write.is_counted));
        limit.check(name, &next, changes, made, context)
    }

    /// What undoing or redoing a change does.
    fn reversed(
        &self,
        store: &Store,
        seen: u64,
        write: &Write<'_>,
        input: Value,
    ) -> Result<Worked, Problem> {
        let &Write {
            ref envelope, made, ..
        } = write;
        let undo = matches!(write.operation.run, Run::Undo);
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
                let latest = log::latest(store.connection(), undo).map_err(problem)?;
                let name = write.operation.name();
                latest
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
        // Each record that is touched must be as the caller had seen it, also those of the later changes
        // that go too. What was done with the named change itself is no surprise. When none was named,
        // the latest one has to be one that the caller had seen.
        let as_seen = |touches: &[Change]| {
            let Some(based_on) = envelope.based_on.filter(|_| !envelope.dry_run) else {
                return Ok(());
            };
            let since = log::touched_between(store.connection(), touches, based_on, seen);
            let mut since = since.map_err(problem)?;
            since.retain(|one| !write.names_it || named != Some(one.id));
            if since.is_empty() {
                return Ok(());
            }
            Err(problem(StoreError::Stale(since)))
        };
        let did = store.did(id).map_err(problem)?;
        as_seen(&did)?;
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
            let context = self.context(write, store, &before, &ledger);
            self.within_limits(store, write, &outcome.changes, &context)?;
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
        let (kind, exact) = if undo {
            // Undo with no number is about this change, whatever comes later (R18).
            let exact = UndoInput {
                change: Some(id),
                choice,
            };
            (ApplicationKind::Undo, to_value(&exact)?)
        } else {
            let exact = RedoInput { change: Some(id) };
            (ApplicationKind::Redo, to_value(&exact)?)
        };
        Ok(Worked {
            did: said(kind, &head.did),
            exact,
            effect: effect(&before, &outcome.budget, month, notes),
            changes: outcome.changes,
            versions: outcome.versions,
            record: first.and_then(|first| first.record),
            way: Way::Again(Box::new(head), kind, how),
            takes_back: TakesBack {
                did,
                with: others.iter().map(|other| other.version).collect(),
            },
        })
    }

    /// Makes what was written the budget everyone reads, and tells the follower.
    pub(crate) fn publish(&self, sql: &Connection, applied: Vec<Applied>, did: &str) {
        let all = applied.into_iter().map(|one| (one, did.to_owned()));
        self.publish_all(sql, all.collect());
    }

    /// The same for several that were written together, each with what it did. Everyone reads them at once,
    /// as they came into the file, and the follower is told of one after the other.
    pub(crate) fn publish_all(&self, sql: &Connection, all: Vec<(Applied, String)>) {
        let Some((last, _)) = all.last() else { return };
        {
            let mut latest = self.latest.write().unwrap_or_else(PoisonError::into_inner);
            let register = Arc::make_mut(&mut latest.register);
            for (one, _) in &all {
                register.apply(&one.changes);
            }
            latest.budget = Arc::clone(&last.budget);
        }
        let following = self.follower.read().unwrap_or_else(PoisonError::into_inner);
        let Some(follower) = &*following else { return };
        // They are written by now, and this read is all that could fail.
        let next = Next::read(sql).unwrap_or_default();
        for (one, did) in all {
            follower(Arc::new(Published {
                version: one.version,
                change: one.change,
                kind: one.kind,
                did,
                patch: one.changes,
                next: next.clone(),
            }));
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
    /// brings it, and a main server that was replaced adds none either (R41). An `offline.db` gets its
    /// own, so that loans look right (R33).
    pub fn new_day(&self) -> Result<(), Problem> {
        let now = self.clock.now();
        let is_done = || {
            let adds = self.is_offline() || self.role() == Role::Main;
            !adds || *held(&self.looked) == Some(now.today)
        };
        if is_done() {
            return Ok(());
        }
        let mut store = match self.opened() {
            // It is made again, and gets its interest then.
            Err(_) if self.is_offline() => return Ok(()),
            store => store?,
        };
        // It may have become a copy while this waited.
        if is_done() {
            return Ok(());
        }
        match self.add_all_interest(&mut store, now, now.today) {
            // Nobody has to wait for what is thrown away again, as on a full disk.
            Err(_) if self.is_offline() => return Ok(()),
            added => added?,
        }
        *held(&self.looked) = Some(now.today);
        Ok(())
    }

    /// Adds the interest that is due on a day.
    pub(crate) fn add_all_interest(
        &self,
        store: &mut Store,
        now: Now,
        today: Date,
    ) -> Result<(), Problem> {
        while let Some(due) = self.steadily(store, |store| self.interest_due(store, today))? {
            let ((applied, did), told) =
                self.saves(store, |store| self.add_interest(store, now, &due))?;
            self.publish(store.connection(), vec![applied], &did);
            told?;
        }
        Ok(())
    }

    /// The next interest that is due on a day: that of the earliest month, whatever loan it is on. So several
    /// months that are due at once are added in the order they would have been one after the other, and an
    /// `offline.db` that is made again has the History it had (R20).
    fn interest_due(&self, store: &Store, today: Date) -> Result<Option<Interest>, Problem> {
        let budget = store.budget();
        let ledger = SqlLedger(store.connection());
        let context = Context {
            budget: &budget,
            ledger: &ledger,
            today,
            made_before: false,
            next_id: self.next_id(store),
        };
        let due = budget.loans().filter_map(|loan| {
            let plan = kanz_ops::writes::interest(loan, &context)?;
            let loan = loan.account;
            Some(Interest { loan, plan })
        });
        Ok(due.min_by_key(|due| due.plan.month))
    }

    /// Runs something on the budget that a change is made on by a main server where it is `today`. When the change
    /// is of a month that has not begun there, that is with the interest up to that month (R32), as in
    /// [`Self::make_in`]. Nothing of it stays, so it runs again when the file was only touched.
    pub(crate) fn as_it_is_made_on<T>(
        &self,
        store: &mut Store,
        made: Made,
        today: Date,
        mut run: impl FnMut(&Store) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        if made.on.month() <= today.month() {
            return self.steadily(store, run);
        }
        let now = self.clock.now();
        self.tries(store, |store| {
            while let Some(due) = self.interest_due(store, made.on)? {
                self.add_interest(store, now, &due)?;
            }
            run(store)
        })
    }

    /// Adds the interest of one month to one loan, and says what it did.
    fn add_interest(
        &self,
        store: &mut Store,
        now: Now,
        due: &Interest,
    ) -> Result<(Applied, String), Problem> {
        let budget = store.budget();
        let mut plan = due.plan.clone();
        let at = match &self.offline {
            Some(offline) => self.number_interest(offline, store, due.loan, &mut plan)?,
            None => now.at,
        };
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
            at,
            record: plan.record,
            effect: Some(kept(&effect)?),
            ..Act::default()
        };
        let applied = store
            .commit(&entry, &act, plan.changes, None)
            .map_err(problem)?;
        Ok((applied, entry.did))
    }

    /// Where the numbers of what is planned begin. Those of an `offline.db` are given after.
    fn next_id(&self, store: &Store) -> Id {
        match self.is_offline() {
            true => PROVISIONAL,
            false => store.next_id(),
        }
    }

    /// What a write works from.
    fn context<'a>(
        &self,
        write: &Write<'_>,
        store: &Store,
        before: &'a Budget,
        ledger: &'a SqlLedger<'a>,
    ) -> Context<'a> {
        Context {
            budget: before,
            ledger,
            today: write.made.on,
            made_before: write.made.at.is_some(),
            next_id: self.next_id(store),
        }
    }

    /// What the log keeps about one time a change is applied that somebody asked for: what they wrote,
    /// to know a retry, and what it meant (R18).
    fn act(&self, write: &Write<'_>, worked: &Worked) -> Result<Act, Problem> {
        let is_offline = self.is_offline();
        Ok(Act {
            at: write.now.at,
            // What went through the queue is counted there (R34).
            connection: write.caller.who.connection().filter(|_| !is_offline),
            record: worked.record,
            effect: Some(kept(&worked.effect)?),
            keyed: write.key.clone().map(|key| Keyed {
                key,
                request: write.request.clone(),
            }),
            made: Some(Made {
                // It is saved there as it is made.
                at: write.made.at.filter(|_| !is_offline),
                ..write.made
            }),
            asked: Some(Asked {
                input: worked.exact.to_string(),
                format: DATA_FORMAT,
            }),
        })
    }

    fn change(&self, id: Id) -> Result<ChangeDetail, Problem> {
        let store = self.opened()?;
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

/// The answer to a dry run.
fn would(worked: Worked, version: u64, patch: bool) -> WriteResult {
    WriteResult {
        did: worked.did,
        leaves: worked.effect.leaves(),
        effect: worked.effect.into(),
        undo: None,
        change: None,
        version,
        dry_run: true,
        queued: false,
        record: worked.record,
        patch: patch.then_some(worked.changes),
    }
}

/// What a caller asks for, in their own words.
pub(crate) struct Wanted<'a> {
    operation: &'a Operation,
    input: &'a Value,
    pub(crate) request: String,
}

impl<'a> Wanted<'a> {
    pub(crate) fn new(operation: &'a Operation, input: &'a Value) -> Self {
        Self {
            operation,
            input,
            request: request(operation.name(), input),
        }
    }
}

/// What a write asked, to know a retry from another write with the same key.
pub(crate) fn request(name: &str, input: &Value) -> String {
    format!("{name} {input}")
}

/// An effect as the log keeps it. [`kept_effect`] reads it.
pub(crate) fn kept(effect: &Effect) -> Result<String, Problem> {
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

/// Refuses a key that was used for something else.
fn is_the_same(first: &str, request: &str) -> Result<(), Problem> {
    if first == request {
        return Ok(());
    }
    Err(Problem::new(
        Code::KeyReused,
        "This idempotency key was used for another write.",
    )
    .next("Choose a new key."))
}

/// What a file has as the answer to a write that was sent before with the same key. Whoever asks knows
/// that it is the same.
pub(crate) fn first_answer(
    sql: &Connection,
    key: &str,
    patch: bool,
) -> Result<Option<WriteResult>, Problem> {
    let Some(done) = log::by_key(sql, key).map_err(problem)? else {
        return Ok(None);
    };
    let patch = if patch {
        Some(log::rows_of_all(sql, done.version).map_err(problem)?)
    } else {
        None
    };
    let effect = kept_effect(&done)
        .ok_or_else(|| Problem::new(Code::Internal, "The first result cannot be read."))?;
    Ok(Some(WriteResult {
        did: said(done.kind, &done.change.did),
        leaves: effect.leaves(),
        effect: effect.into(),
        undo: back(done.kind, &done.change),
        change: Some(done.change.id),
        version: done.version,
        dry_run: false,
        queued: false,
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
