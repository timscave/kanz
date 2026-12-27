//! What is around the three machines: the connections between them, which end as the steps say, and the
//! work on their files, which can be cut in the middle. Everything is on one thread and on the clock of
//! the runtime, which stands still while anybody has something to do.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::Duration;

use kanz_api::ForDevices;
use kanz_commands::Clock;
use kanz_core::Date;
use kanz_ops::Code;
use kanz_store::{Numbers, OFFLINE_FILE};
use kanz_sync::states::{Event, Reason, State};
use kanz_sync::{Address, Around, Connects, Stream};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, DuplexStream, duplex, split};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until};

use crate::broken::Without;
use crate::judge::{
    Came, End, Ended, Had, Why, has_the_stamp, of_another_history, rows_in, version_of, what_is_on,
    what_is_replaced,
};
use crate::ledger::Failure;
use crate::machine::{Answer, Knows};
use crate::runs::How;
use crate::settles::Record;
use crate::steps::{Dice, Fate, Kind, MACHINES, Way};
use crate::unknown::holds_nothing;

pub const NAMES: [&str; MACHINES] = ["main", "one", "two", "other"];

const PORT: u16 = 4765;

/// Where a machine is on the network.
pub fn ip(who: usize) -> IpAddr {
    let last = 10 + u8::try_from(who).unwrap();
    Ipv4Addr::new(100, 64, 0, last).into()
}

pub fn address(who: usize) -> String {
    format!("http://{}:{PORT}", ip(who))
}

/// One start of a machine, up to its end. What belongs to one that was killed does nothing any more that
/// anybody could see.
pub struct Life {
    pub who: usize,
    pub folder: PathBuf,
    clock: Arc<Clock>,
    /// Whether it is no server, and only restores a backup.
    pub restores: AtomicBool,
    /// Whether it makes an `offline.db` just now. What waits is compared with that one then.
    makes_another: AtomicBool,
    is_over: AtomicBool,
    over: watch::Sender<bool>,
    /// Its connections, which have its budget open.
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl Life {
    pub fn new(who: usize, folder: &Path, clock: &Arc<Clock>) -> Arc<Self> {
        Arc::new(Self {
            who,
            folder: folder.to_owned(),
            clock: Arc::clone(clock),
            restores: AtomicBool::new(false),
            makes_another: AtomicBool::new(false),
            is_over: AtomicBool::new(false),
            over: watch::Sender::new(false),
            tasks: Mutex::default(),
        })
    }

    pub fn is_over(&self) -> bool {
        self.is_over.load(Ordering::Relaxed)
    }

    pub fn ends(&self) {
        self.is_over.store(true, Ordering::Relaxed);
        self.over.send_replace(true);
    }

    pub fn tasks(&self) -> Vec<JoinHandle<()>> {
        std::mem::take(&mut *self.tasks.lock().unwrap())
    }

    async fn has_ended(&self) {
        let mut over = self.over.subscribe();
        let _ = over.wait_for(|over| *over).await;
    }
}

thread_local! {
    /// The machine whose files are worked on just now.
    static WORKS: RefCell<Option<Arc<Life>>> = const { RefCell::new(None) };
}

tokio::task_local! {
    /// The dice of the one who goes on just now. Those who wait for one thing are woken in an order that
    /// nobody can repeat, so nobody may take a number that is meant for somebody else.
    static DICE: RefCell<Dice>;
}

/// Dice for what somebody begins: from their own, or from `else_from` when they have none.
fn the_next(else_from: &Mutex<Dice>) -> Dice {
    let own = DICE.try_with(|dice| dice.borrow_mut().next());
    Dice::new(own.unwrap_or_else(|_| else_from.lock().unwrap().next()))
}

/// Something that goes on with dice of its own, and gives some to all that it begins.
async fn with<T>(dice: Option<Dice>, what: impl Future<Output = T>) -> T {
    match dice {
        Some(dice) => DICE.scope(RefCell::new(dice), what).await,
        None => what.await,
    }
}

/// Waits as long as others go first, and now and then for a moment more.
async fn lets_others_go(mut dice: Dice) {
    while dice.rarely(2) {
        tokio::task::yield_now().await;
    }
    if dice.rarely(6) {
        sleep(Duration::from_millis(dice.one_of(&[1, 4, 11]))).await;
    }
}

/// Does something on files that belong to no machine.
fn nobodys<T>(work: impl FnOnce() -> T) -> T {
    let before = WORKS.replace(None);
    let done = work();
    WORKS.set(before);
    done
}

/// Does something on the files of a machine.
pub fn as_one<T>(life: &Arc<Life>, work: impl FnOnce() -> T) -> T {
    let before = WORKS.replace(Some(Arc::clone(life)));
    life.makes_another.store(false, Ordering::Relaxed);
    let done = work();
    WORKS.set(before);
    done
}

/// One copy and its way to the main server.
struct Line {
    /// The way, and how often all was cut.
    way: watch::Sender<(Way, u32)>,
    faults: Vec<(Kind, Fate)>,
}

/// From a state, by an event, to a state, in the words of the table. A machine that is no copy has none.
pub type Move = (&'static str, &'static str, &'static str);

/// The word for a machine that is no copy.
pub const NONE: &str = "none";

/// The files that a machine has served, and the last version of each history that anybody saw. The versions of an
/// `offline.db` go up from one to the next, and on the way back it is a real one again.
#[derive(Clone, Default)]
pub struct Shown {
    /// By their `Kanz-Opened`, in the order that they were first heard. Two of them can be heard the other way
    /// round than they were opened.
    files: Vec<File>,
    /// Each pair of which it is known that the second one was opened later.
    pairs: BTreeSet<(usize, usize)>,
    versions: BTreeMap<(String, bool), u64>,
    /// How often an `offline.db` was made here.
    swaps: u32,
}

#[derive(Clone)]
struct File {
    opened: String,
    /// Whether it is an `offline.db`, once something of it says so.
    is_offline: Option<bool>,
    /// How often one was made by the time that it was first heard.
    swaps: u32,
}

impl Shown {
    fn at(&self, opened: &str) -> Option<usize> {
        self.files.iter().position(|one| one.opened == opened)
    }

    /// Whether a file was opened after another one, as far as that is known.
    fn is_later(&self, one: usize, other: usize) -> bool {
        let mut later = BTreeSet::from([other]);
        let mut next = vec![other];
        while let Some(at) = next.pop() {
            let after = self.pairs.iter().filter(|(before, _)| *before == at);
            next.extend(
                after
                    .map(|(_, after)| *after)
                    .filter(|after| later.insert(*after)),
            );
        }
        one != other && later.contains(&one)
    }

    /// Somebody who asked when others were heard got this file, so it is later than each of those. Says which one
    /// was opened after it all the same.
    fn is_after(&mut self, at: usize, heard: usize) -> Option<usize> {
        let others = (0..heard).filter(|other| *other != at);
        let wrong = others.clone().find(|other| self.is_later(*other, at));
        if wrong.is_none() {
            self.pairs.extend(others.map(|other| (other, at)));
        }
        wrong
    }

    /// Somebody who asked a while ago got a file. A swap leaves them on it, and that is from a `kanz.db` to its
    /// `offline.db` or back. While a file takes the name of another one nothing is served, and nobody has the old
    /// one after that. Gives that other one.
    fn took_its_name(&self, at: usize) -> Option<usize> {
        let later: Vec<_> = (0..self.files.len())
            .filter(|other| self.is_later(*other, at))
            .collect();
        // The one that came next. Which of them that is may not be known.
        let mut first = later.iter().filter(|one| {
            let mut others = later.iter().filter(|other| other != one);
            others.all(|other| self.is_later(*other, **one))
        });
        let Some(next) = first.next().copied() else {
            if !later.is_empty() {
                holds_nothing("which of two files was opened first is not known");
            }
            return None;
        };
        let (one, other) = (&self.files[at], &self.files[next]);
        match (one.is_offline, other.is_offline) {
            (Some(one), Some(other)) if one != other => self.took_its_name(next),
            (Some(false), Some(false)) if one.swaps == other.swaps => Some(next),
            (Some(true), Some(true)) => Some(next),
            _ => {
                holds_nothing("a file may have been swapped for one that nobody heard of");
                None
            }
        }
    }
}

#[derive(Default)]
struct Inner {
    here: BTreeMap<usize, (Arc<Life>, ForDevices)>,
    lines: Vec<Line>,
    trace: Vec<String>,
    moves: BTreeMap<Move, u32>,
    faults: BTreeMap<String, u32>,
    cut_at: BTreeMap<String, u32>,
    /// Why a person had to look.
    reasons: BTreeMap<String, u32>,
    /// Which version each change was made on that went to a queue, by its key.
    made_on: BTreeMap<String, u64>,
    /// The rows of the queues that were noted, by their machine, key and number.
    rows: BTreeSet<(usize, String, i64)>,
    /// What was in front of whoever made each of them, and what a person chose about it.
    noted: Record,
    /// Whose next change cannot be read any more.
    damages: Option<usize>,
    /// What a main server cannot read any more: the version and what was there.
    damaged: Option<(i64, String)>,
    /// Who is killed at which step.
    trap: Option<(usize, &'static str)>,
    /// The folders of those that were killed, as they were then.
    killed: Vec<(usize, tempfile::TempDir)>,
    /// What each machine has shown so far.
    shown: BTreeMap<usize, Shown>,
    /// The state of each copy that runs, and since when.
    states: BTreeMap<usize, (State, Instant)>,
    wrong: Option<Failure>,
    /// What somebody asks for just now and has no answer to, and of which machine.
    asks: BTreeMap<u32, (usize, What)>,
    /// The changes that were not made since the last step, with the budget as it was just then.
    ended: Vec<Ended>,
    /// The ends of rows that were looked at.
    known: BTreeSet<End>,
    /// The changes that a main server refused, as their copy was told, and nobody has to look at again.
    by_main: BTreeSet<String>,
    settled: BTreeSet<(String, Why)>,
    /// What a machine had when another budget was ready, and what it had when that one took the place.
    has: BTreeMap<usize, Had>,
    went: BTreeMap<usize, Had>,
    /// What each main server was when it last said hello to a copy.
    hellos: BTreeMap<(usize, usize), Greeted>,
    /// Who was told that a disk is full, whose log lost a change on its way, and whether a main server ever
    /// had something damaged.
    full: BTreeSet<usize>,
    skipped: BTreeSet<usize>,
    was_damaged: bool,
    /// Each time that somebody was told to look after the main server.
    alarms: Vec<Alarm>,
    /// Who looks while a machine does something by itself, and how often still.
    lookers: BTreeMap<usize, (Looker, u32)>,
    /// Those who opened the budget and have no answer yet.
    looking: Vec<JoinHandle<Option<Answer>>>,
    /// What went on at the same time.
    meets: BTreeMap<&'static str, u32>,
    /// What the machines said by themselves and was found to be true.
    judged: BTreeMap<String, u32>,
    /// Which copy heard which day at its main server, each time that one said hello, and when. No time goes
    /// by in a run while the days do, so a copy cannot know better.
    heard_days: Vec<(usize, u32, Date)>,
    /// The highest count that a main server gave each budget.
    given: BTreeMap<String, i64>,
    /// How often a step did what it says.
    done: BTreeMap<&'static str, u32>,
    /// The first answers.
    told: BTreeMap<String, u32>,
    /// When the last of the late requests arrives.
    late: Option<Instant>,
    connections: u32,
}

/// More than any run has to do. The clock stands still while somebody works, so one that goes round and
/// round would never come to the end of any time.
const MOST: u32 = 60_000;

pub struct Net {
    began: Instant,
    inner: Mutex<Inner>,
    /// How often a machine worked on its files or asked for something.
    works: AtomicU32,
    too_much: Notify,
    /// Goes up with each thing that happens.
    ticks: AtomicU32,
    /// Whether each note is printed at once.
    is_told: bool,
    /// The rule that is left out.
    without: Option<Without>,
    /// The dice for what goes first, when that is random.
    order: Option<Mutex<Dice>>,
}

/// Two things that go on at the same time. The runs in any order are there for these.
pub const MEETS: [&str; 6] = [
    TWO_HERE,
    TWO_THERE,
    A_RETRY,
    A_FILE_AND_A_READ,
    A_FILE_AND_A_WRITE,
    A_SWAP_AND_A_READ,
];
const TWO_HERE: &str = "two changes of one machine";
const TWO_THERE: &str = "a change of the main server and one of a copy";
const A_RETRY: &str = "a retry and its first try";
const A_FILE_AND_A_READ: &str =
    "a file that takes the place of another one, and somebody who looks";
const A_FILE_AND_A_WRITE: &str = "a file that takes the place of another one, and a change";
/// A change always waits for the first of these.
const A_SWAP_AND_A_READ: &str = "an `offline.db` that is made or left, and somebody who looks";

/// What somebody asks a machine for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// The budget.
    Look,
    /// A write, with its key.
    Write(String),
    /// To join, how it is, and what else there is.
    Else,
}

/// Asks a machine for its budget.
pub type Looker = Box<dyn Fn() -> ByTurns<Option<Answer>> + Send>;

/// What was so of a main server when it answered hello, whatever it said.
#[derive(Clone, Copy, Debug, Default)]
pub struct Greeted {
    /// It has another budget than the copy.
    pub has_another: bool,
    /// It is none any more: another one took its place, or it follows somebody itself.
    pub is_over: bool,
    /// Its log does not have the last version of the copy (R42).
    pub lacks_the_last: bool,
}

/// A copy says that a person has to look, for a reason that lies with the main server.
#[derive(Clone, Debug)]
pub struct Alarm {
    pub who: usize,
    pub reason: Reason,
    /// The address of the main server that it follows.
    pub main: Option<String>,
    /// What was so when the main server last said hello to it.
    pub hello: Greeted,
    pub at: u32,
}

/// Somebody waits for an answer.
pub struct Asks {
    net: Arc<Net>,
    which: u32,
}

impl Drop for Asks {
    fn drop(&mut self) {
        self.net.inner().asks.remove(&self.which);
    }
}

/// What a run has reached.
#[derive(Debug, Default)]
pub struct Reached {
    pub moves: BTreeMap<Move, u32>,
    pub faults: BTreeMap<String, u32>,
    pub cut_at: BTreeMap<String, u32>,
    pub reasons: BTreeMap<String, u32>,
    pub meets: BTreeMap<&'static str, u32>,
    pub judged: BTreeMap<String, u32>,
    pub done: BTreeMap<&'static str, u32>,
    pub told: BTreeMap<String, u32>,
    pub connections: u32,
}

/// A folder in memory, since each run writes and flushes files all the time.
pub fn folder() -> tempfile::TempDir {
    let memory = Path::new("/dev/shm");
    let made = match memory.is_dir() {
        true => tempfile::Builder::new()
            .prefix("kanz-three-")
            .tempdir_in(memory),
        false => tempfile::tempdir(),
    };
    made.unwrap()
}

/// Copies what is on the disk. The `-shm` of SQLite is only in memory, so a power cut or a kill leaves
/// nothing of worth in it.
pub fn copy_folder(from: &Path, to: &Path) {
    for one in std::fs::read_dir(from).unwrap() {
        let one = one.unwrap();
        let to = to.join(one.file_name());
        if one.file_type().unwrap().is_dir() {
            std::fs::create_dir(&to).unwrap();
            copy_folder(&one.path(), &to);
        } else if !one.file_name().to_string_lossy().ends_with("-shm") {
            std::fs::copy(one.path(), &to).unwrap();
        }
    }
}

fn state(state: Option<State>) -> &'static str {
    state.map_or(NONE, |state| state.place().word())
}

impl Net {
    pub fn new(how: How) -> Arc<Self> {
        let line = || Line {
            way: watch::Sender::new((Way::Open, 0)),
            faults: Vec::new(),
        };
        Arc::new(Self {
            began: Instant::now(),
            works: AtomicU32::new(0),
            too_much: Notify::new(),
            ticks: AtomicU32::new(1),
            is_told: std::env::var_os("KANZ_SEED").is_some(),
            without: how.without,
            order: how.order.map(|seed| Mutex::new(Dice::new(!seed))),
            inner: Mutex::new(Inner {
                lines: (0..MACHINES).map(|_| line()).collect(),
                ..Inner::default()
            }),
        })
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    fn works(&self) {
        if self.works.fetch_add(1, Ordering::Relaxed) == MOST {
            self.too_much.notify_one();
        }
    }

    /// A number that is higher than all before.
    pub fn tick(&self) -> u32 {
        self.ticks.fetch_add(1, Ordering::Relaxed)
    }

    /// Ends when the machines have done more than any run needs.
    pub async fn is_too_much(&self) {
        self.too_much.notified().await;
    }

    /// Leaves the rule out that a machine can break by itself.
    pub fn breaks(&self, queue: &Path) {
        if let Some(without) = self.without {
            without.breaks(queue);
        }
    }

    /// The dice of the next one who goes on in any order, from those of whoever begins it.
    fn dice(&self) -> Option<Dice> {
        self.order.as_ref().map(the_next)
    }

    /// Somebody asks a machine for something, until they let go of what this gives.
    pub fn is_asked(self: &Arc<Self>, who: usize, what: What) -> Asks {
        let which = self.tick();
        let mut inner = self.inner();
        let is_write = |what: &What| matches!(what, What::Write(_));
        if is_write(&what) {
            let writes = inner.asks.values().filter(|(_, what)| is_write(what));
            let meets = writes.map(|(other, first)| match (*other == who, *first == what) {
                (true, true) => A_RETRY,
                (true, false) => TWO_HERE,
                (false, _) => TWO_THERE,
            });
            let meets: BTreeSet<_> = meets.collect();
            for one in meets {
                *inner.meets.entry(one).or_default() += 1;
            }
        }
        inner.asks.insert(which, (who, what));
        drop(inner);
        let net = Arc::clone(self);
        Asks { net, which }
    }

    fn has_somebody_look(&self, who: usize) {
        let mut inner = self.inner();
        let Some((looker, times)) = inner.lookers.get_mut(&who).filter(|(_, times)| *times > 0)
        else {
            return;
        };
        *times -= 1;
        let looks = tokio::spawn(looker());
        inner.looking.push(looks);
    }

    pub fn is_in_any_order(&self) -> bool {
        self.order.is_some()
    }

    /// What a machine has shown by now, for a request that begins.
    pub fn has_shown(&self, who: usize) -> Shown {
        let shown = &self.inner().shown;
        shown.get(&who).cloned().unwrap_or_default()
    }

    /// R4 and R47: nobody goes on with a file that another one took the place of, and whoever looks after
    /// a change was saved sees it. `before` is what was shown when it was asked.
    pub fn shows(&self, who: usize, before: &Shown, what: &str, answer: &Answer) {
        let mut inner = self.inner();
        let shown = inner.shown.entry(who).or_default();
        let opened = &answer.opened;
        // A refusal is of none, and names the one that the request came to.
        if opened.is_empty() || answer.status != 200 {
            return;
        }
        let mut wrong = None;
        let is_temporary = |version: u64| version >= Numbers::TEMPORARY.version;
        let version = &answer.body["snapshot"]["version"];
        let version = version.as_u64().or(answer.body["version"].as_u64());
        // The answer to a retry, which `kanz.db` has under the `offline.db` that is shown. It names no file.
        if !opened.ends_with("-before") {
            let at = shown.at(opened).unwrap_or_else(|| {
                shown.files.push(File {
                    opened: opened.clone(),
                    is_offline: None,
                    swaps: shown.swaps,
                });
                shown.files.len() - 1
            });
            // A change that is saved there can have a real version while an `offline.db` is shown.
            let looked = answer.body["snapshot"]["version"].is_u64();
            if let Some(version) = version.filter(|version| looked || is_temporary(*version)) {
                shown.files[at].is_offline = Some(is_temporary(version));
            }
            let later = shown.is_after(at, before.files.len());
            // What a person chooses from says which file it was read from, also when another one took its place
            // before the answer went (R49).
            let is_a_list = what.contains("/v1/sync/conflicts");
            if later.is_some() || (!is_a_list && shown.took_its_name(at).is_some()) {
                wrong = Some(format!(
                    "{} answered {what} with a file that another one took the place of",
                    NAMES[who]
                ));
            }
        }
        let which = |version: u64| (answer.history.clone(), is_temporary(version));
        let looked = answer.body["snapshot"]["version"].as_u64();
        let seen = looked.and_then(|version| before.versions.get(&which(version)));
        let seen = seen.copied().unwrap_or(0);
        if let Some(version) = looked.filter(|version| *version < seen) {
            wrong = Some(format!(
                "{} shows version {version} to {what}, which came after version {seen} was shown",
                NAMES[who]
            ));
        }
        // One that waits has a number when it is in the budget that is shown.
        let is_in_it = answer.body["queued"] != true || answer.body["change"].is_i64();
        // The version of a list says more than one of the budget.
        let is_a_list = what.contains("/v1/sync/conflicts");
        let made = answer.body["version"].as_u64();
        let made = made.filter(|_| is_in_it && !is_a_list);
        if let Some(version) = looked.or(made) {
            let last = shown.versions.entry(which(version)).or_default();
            *last = version.max(*last);
        }
        if let Some(what) = wrong {
            let failure = Failure::of("no request goes on with a file that was replaced", what);
            inner.wrong.get_or_insert(failure);
        }
    }

    /// Somebody puts an older file there by hand.
    pub fn may_go_back(&self, who: usize) {
        if let Some(shown) = self.inner().shown.get_mut(&who) {
            shown.versions.clear();
        }
    }

    /// Something is wrong that is found where nobody can end the run.
    pub fn fails(&self, failure: Failure) {
        self.inner().wrong.get_or_insert(failure);
    }

    pub fn is_wrong(&self) -> Option<Failure> {
        self.inner().wrong.take()
    }

    /// Waits as long as others go first, and now and then for a moment more.
    pub async fn turn(&self) {
        if let Some(dice) = self.dice() {
            lets_others_go(dice).await;
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.began.elapsed()
    }

    /// Notes what happened. Two runs of one seed have the same notes, so nothing random is in them.
    pub fn note(&self, what: impl AsRef<str>) {
        let at = self.elapsed().as_millis();
        let line = format!("{at:>8} {}", what.as_ref());
        if self.is_told {
            println!("{line}");
        }
        self.inner().trace.push(line);
    }

    pub fn trace(&self) -> Vec<String> {
        self.inner().trace.clone()
    }

    pub fn reached(&self) -> Reached {
        let inner = self.inner();
        Reached {
            moves: inner.moves.clone(),
            faults: inner.faults.clone(),
            cut_at: inner.cut_at.clone(),
            reasons: inner.reasons.clone(),
            meets: inner.meets.clone(),
            judged: inner.judged.clone(),
            done: inner.done.clone(),
            told: inner.told.clone(),
            connections: inner.connections,
        }
    }

    pub fn is_at(&self, life: &Arc<Life>, door: ForDevices) {
        let mut inner = self.inner();
        inner.states.remove(&life.who);
        inner.here.insert(life.who, (Arc::clone(life), door));
    }

    /// Since when a copy goes on without its main server, whatever the reason.
    pub fn is_alone_since(&self, who: usize) -> Option<Instant> {
        let inner = self.inner();
        let (state, since) = inner.states.get(&who)?;
        matches!(state, State::Offline | State::NeedsAttention(_)).then_some(*since)
    }

    /// The run is over. The machines have the network and it has them, so nobody would let go.
    pub fn is_over(&self) {
        let mut inner = self.inner();
        let all = (
            std::mem::take(&mut inner.here),
            std::mem::take(&mut inner.killed),
            std::mem::take(&mut inner.lookers),
        );
        drop(inner);
        drop(all);
    }

    pub fn is_gone(&self, who: usize) {
        let mut inner = self.inner();
        let gone = (inner.here.remove(&who), inner.lookers.remove(&who));
        drop(inner);
        drop(gone);
    }

    /// Somebody looks each time that a machine does something on its files by itself, so many times. What
    /// it does by itself is to join, and to put another file in the place of the one before.
    pub fn looks_along(&self, who: usize, looker: Looker, times: u32) {
        self.inner().lookers.insert(who, (looker, times));
    }

    pub fn is_looking(&self, one: JoinHandle<Option<Answer>>) {
        self.inner().looking.push(one);
    }

    pub fn looking(&self) -> Vec<JoinHandle<Option<Answer>>> {
        std::mem::take(&mut self.inner().looking)
    }

    /// The changes that were not made since somebody asked, and the keys of those that a main server
    /// refused.
    pub fn ended(&self) -> (Vec<Ended>, BTreeSet<(String, Why)>) {
        let mut inner = self.inner();
        let (ended, settled) = (&mut inner.ended, BTreeSet::new());
        let ended = std::mem::take(ended);
        (ended, std::mem::replace(&mut inner.settled, settled))
    }

    /// What a machine had when another budget last took the place of the one there.
    pub fn went(&self, who: usize) -> Had {
        self.inner().went.remove(&who).unwrap_or_default()
    }

    pub fn heard_days(&self) -> Vec<(usize, u32, Date)> {
        self.inner().heard_days.clone()
    }

    /// The highest count that a main server gave each budget so far (R40).
    pub fn given(&self) -> BTreeMap<String, i64> {
        self.inner().given.clone()
    }

    /// A step did what it says.
    pub fn is_done(&self, what: &'static str) {
        *self.inner().done.entry(what).or_default() += 1;
    }

    /// What somebody heard of a change that they asked for the first time.
    pub fn is_told(&self, what: String) {
        *self.inner().told.entry(what).or_default() += 1;
    }

    pub fn is_true(&self, what: String) {
        *self.inner().judged.entry(what).or_default() += 1;
    }

    /// Whether a copy was ever told that the disk of its main server is full.
    pub fn was_full(&self, who: usize) -> bool {
        self.inner().full.contains(&who)
    }

    /// Whether what came to a copy ever did not add up.
    pub fn was_damaged(&self, who: usize) -> bool {
        let inner = self.inner();
        inner.was_damaged || inner.skipped.contains(&who)
    }

    pub fn alarms(&self) -> Vec<Alarm> {
        std::mem::take(&mut self.inner().alarms)
    }

    pub fn fault(&self, on: usize, kind: Kind, fate: Fate) {
        self.inner().lines[on].faults.push((kind, fate));
    }

    pub fn way(&self, on: usize, way: Way) {
        self.inner().lines[on].way.send_modify(|now| now.0 = way);
    }

    pub fn cut(&self, on: usize) {
        self.inner().lines[on].way.send_modify(|now| now.1 += 1);
    }

    pub fn sets_a_trap(&self, who: usize, step: &'static str) {
        self.inner().trap = Some((who, step));
    }

    /// From here on everything that is sent arrives, once.
    pub fn is_good(&self) {
        let mut inner = self.inner();
        inner.trap = None;
        for line in &mut inner.lines {
            line.faults.clear();
            line.way.send_modify(|now| now.0 = Way::Open);
        }
    }

    fn something_is_late(&self) -> bool {
        self.inner().late.is_some_and(|late| late > Instant::now())
    }

    /// Waits until no request is on its way any more that was sent long ago.
    pub async fn nothing_is_late(&self) {
        loop {
            let late = self.inner().late.filter(|late| *late > Instant::now());
            let Some(late) = late else { return };
            sleep_until(late + Duration::from_secs(1)).await;
        }
    }

    /// The next change that a device sends to this one cannot be read once it is saved.
    pub fn damages_the_next(&self, who: usize) {
        self.inner().damages = Some(who);
    }

    pub fn is_damaged(&self, what: (i64, String)) {
        let mut inner = self.inner();
        (inner.damaged, inner.was_damaged) = (Some(what), true);
    }

    /// Gives what has to be put back.
    pub fn is_mended(&self) -> Option<(i64, String)> {
        let mut inner = self.inner();
        inner.damages = None;
        inner.damaged.take()
    }

    /// Which version each change was made on that went to a queue, by its key.
    pub fn made_on(&self) -> BTreeMap<String, u64> {
        self.inner().made_on.clone()
    }

    /// What was noted of the changes in the queues.
    pub fn noted(&self) -> Record {
        self.inner().noted.clone()
    }

    /// Notes more of them, at a moment when no machine does anything.
    pub fn record(&self, notes: impl FnOnce(&mut Record)) {
        let mut noted = std::mem::take(&mut self.inner().noted);
        nobodys(|| notes(&mut noted));
        self.inner().noted = noted;
    }

    pub fn killed(&self) -> Vec<(usize, tempfile::TempDir)> {
        std::mem::take(&mut self.inner().killed)
    }

    /// Ends a machine as it is: what is on the disk stays, and nothing else does.
    pub fn kill(&self, life: &Life) {
        let folder = folder();
        copy_folder(&life.folder, folder.path());
        if self.without == Some(Without::Queueing) {
            forget_what_waits(&folder.path().join("queue.db"));
        }
        life.ends();
        self.note(format!("{} is killed", NAMES[life.who]));
        let mut inner = self.inner();
        inner.killed.push((life.who, folder));
        let gone = (
            inner.here.remove(&life.who),
            inner.lookers.remove(&life.who),
        );
        drop(inner);
        drop(gone);
    }

    /// The work of a machine comes to a step.
    fn comes_to(&self, life: &Life, step: &str) {
        if life.is_over() {
            return;
        }
        // One that goes at once is `sent` from the start. When an older one is marked, the last row is known
        // already, and what was in front of its maker is not what is there now.
        if ["the change is queued", "the change is marked as sent"].contains(&step) {
            let sql = kanz_store::open_reader(&life.folder.join("queue.db")).unwrap();
            let last = "SELECT id, key, based_on FROM queue ORDER BY id DESC LIMIT 1";
            let last = sql.query_row(last, [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)?))
            });
            let (id, key, version): (i64, String, i64) = last.unwrap();
            let version = u64::try_from(version).unwrap();
            let is_new = self.inner().rows.insert((life.who, key.clone(), id));
            if is_new {
                let mut noted = std::mem::take(&mut self.inner().noted);
                let waits = nobodys(|| noted.is_queued(&life.folder, &key));
                let mut inner = self.inner();
                inner.noted = noted;
                inner.made_on.entry(key).or_insert(version);
                drop(inner);
                if waits > 0 {
                    self.is_done("a change waits behind another one");
                }
            }
        }
        if let Some(at) = (kanz_store::STEPS_OF_A_CHOICE.iter()).position(|one| *one == step) {
            let mut noted = std::mem::take(&mut self.inner().noted);
            let anew = nobodys(|| noted.is_settled(life.who, &life.folder, at == 0));
            let mut inner = self.inner();
            inner.noted = noted;
            inner.known.retain(|(key, ..)| !anew.contains(key));
        }
        if step == "the count is in queue.db"
            && let Some(knows) = Knows::read(&life.folder.join("queue.db"))
            && let Some(budget) = knows.budget
        {
            let mut inner = self.inner();
            let given = inner.given.entry(budget).or_default();
            *given = knows.replaced.max(*given);
        }
        if step == "offline.db is copied" {
            life.makes_another.store(true, Ordering::Relaxed);
        }
        if step == "offline.db is made" {
            life.makes_another.store(false, Ordering::Relaxed);
            self.inner().shown.entry(life.who).or_default().swaps += 1;
        }
        if ["offline.db is made", "offline.db is left"].contains(&step) {
            let mut inner = self.inner();
            let mut asks = inner.asks.values();
            if asks.any(|(who, what)| *who == life.who && *what == What::Look) {
                *inner.meets.entry(A_SWAP_AND_A_READ).or_default() += 1;
            }
        }
        if kanz_store::STEPS_OF_AN_END.contains(&step) {
            let mut inner = self.inner();
            let mut known = std::mem::take(&mut inner.known);
            let mut noted = std::mem::take(&mut inner.noted);
            drop(inner);
            let file = match life.makes_another.load(Ordering::Relaxed) {
                true => OFFLINE_FILE,
                false => "kanz.db",
            };
            // The copy of the budget comes to steps of its own, which are nobody's.
            let ended = nobodys(|| {
                noted.is_set_aside(&life.folder);
                Ended::new_ones(&life.folder, file, life.who, &mut known, &noted.fronts)
            });
            let mut inner = self.inner();
            (inner.known, inner.noted) = (known, noted);
            for one in ended {
                match inner.by_main.remove(&one.key) {
                    true => drop(inner.settled.insert((one.key, one.why))),
                    false => inner.ended.push(one),
                }
            }
        }
        if step == "kanz.new.db is ready" {
            // A restored backup is another history, whatever it has (R40).
            let is_restored = life.restores.load(Ordering::Relaxed);
            let has = nobodys(|| what_is_replaced(&life.folder, is_restored));
            let mut inner = self.inner();
            if has.came != Came::Same {
                inner.noted.is_replaced(&life.folder);
            }
            inner.has.insert(life.who, has);
        }
        if step == "the replacement is decided" {
            let at = self.tick();
            let mut inner = self.inner();
            if let Some(mut had) = inner.has.remove(&life.who) {
                let (new, wrong) = of_another_history(&life.folder, &had, &mut inner.known);
                if let Some(what) = wrong {
                    let failure = Failure::of("what is not made is not to be made", what);
                    inner.wrong.get_or_insert(failure);
                }
                if had.came != Came::Same {
                    inner.noted.has_another_history(&life.folder);
                    // A row that is written by this is of nobody who made a change just now.
                    for (key, id) in rows_in(&life.folder) {
                        inner.rows.insert((life.who, key, id));
                    }
                }
                inner.settled.extend(new);
                had.at = Some(at);
                inner.went.insert(life.who, had);
            }
        }
        if step == "the change of a device is saved" && self.inner().damages == Some(life.who) {
            self.note(format!("{} cannot read what it saved", NAMES[life.who]));
            self.is_done("a main server cannot read a change");
            let damaged = damage(&life.folder.join("kanz.db"));
            let mut inner = self.inner();
            (inner.damages, inner.damaged) = (None, Some(damaged));
            inner.was_damaged = true;
        }
        if step == "the new file is in its place" {
            let mut inner = self.inner();
            let asks = inner.asks.values().filter(|(who, _)| *who == life.who);
            // One who looks and began before has let go of the old file, so these wait for the new one.
            let meets = asks.filter_map(|(_, what)| match what {
                What::Write(_) => Some(A_FILE_AND_A_WRITE),
                What::Look => Some(A_FILE_AND_A_READ),
                What::Else => None,
            });
            let meets: BTreeSet<_> = meets.collect();
            for one in meets {
                *inner.meets.entry(one).or_default() += 1;
            }
        }
        let is_it = self.inner().trap == Some((life.who, step_of(step)));
        if is_it {
            self.inner().trap = None;
            *self.inner().cut_at.entry(step.to_owned()).or_default() += 1;
            self.note(format!("{} comes to: {step}", NAMES[life.who]));
            self.kill(life);
        }
    }

    /// Hears of the steps that the work on this thread comes to.
    pub fn hears(self: &Arc<Self>) {
        let net = Arc::clone(self);
        kanz_store::at_each_step(Some(Box::new(move |step| {
            let life = WORKS.with_borrow(Clone::clone);
            if let Some(life) = life {
                net.comes_to(&life, step);
            }
        })));
    }

    fn fate(&self, who: usize, kind: Kind) -> Option<Fate> {
        let mut inner = self.inner();
        let faults = &mut inner.lines[who].faults;
        let at = faults.iter().position(|(of, _)| *of == kind)?;
        let (_, fate) = faults.remove(at);
        // An answer can be shorter than what these leave of it.
        if !matches!(fate, Fate::CutAt(_) | Fate::SilentAt(_)) {
            *inner.faults.entry(named(kind, fate)).or_default() += 1;
        }
        Some(fate)
    }

    fn line(&self, who: usize) -> watch::Receiver<(Way, u32)> {
        self.inner().lines[who].way.subscribe()
    }

    /// Hands a request to a machine, if it runs, and gives the other end of the connection.
    fn hands(&self, to: usize, from: usize) -> Option<(Arc<Life>, DuplexStream)> {
        let (life, door) = self.inner().here.get(&to).cloned()?;
        let (near, far) = duplex(1 << 16);
        let task = tokio::spawn(with(self.dice(), door.answer(far, ip(from))));
        life.tasks.lock().unwrap().push(task);
        Some((life, near))
    }

    /// The key of a change that a main server refuses, once the whole answer is there. Whether it is right
    /// is looked at later, with the budget that it has now.
    fn is_refused(
        &self,
        there: &Life,
        request: &[u8],
        answer: &[u8],
        before: u64,
    ) -> Option<String> {
        let code = serde_json::from_value(body_of(answer)["code"].clone()).ok()?;
        // These say nothing of the change, or that it is there already.
        let of_the_machine = [
            Code::KeyReused,
            Code::Stale,
            Code::Busy,
            Code::Internal,
            Code::DiskFull,
            Code::Replaced,
            Code::Unauthorized,
        ];
        if of_the_machine.contains(&code) {
            return None;
        }
        let body = body_of(request);
        let ended = nobodys(|| {
            Ended::by_a_main_server(
                &there.folder,
                there.who,
                there.clock.now().today,
                &body,
                code,
                before,
            )
        });
        self.inner().ended.extend(ended);
        body["idempotency_key"].as_str().map(str::to_owned)
    }

    /// Has a request arrive later, whose answer nobody hears.
    fn arrives_later(self: &Arc<Self>, to: usize, from: usize, request: Vec<u8>, after: u64) {
        let at = Instant::now() + Duration::from_millis(after);
        let mut inner = self.inner();
        inner.late = inner.late.max(Some(at));
        drop(inner);
        let net = Arc::clone(self);
        let arrives = async move {
            sleep_until(at).await;
            let Some((_, mut near)) = net.hands(to, from) else {
                return;
            };
            net.note(format!("{} arrives now: {}", NAMES[from], head(&request)));
            if near.write_all(&request).await.is_ok() {
                let mut nobody = [0; 4096];
                let until = sleep(Duration::from_secs(1));
                tokio::pin!(until);
                loop {
                    tokio::select! {
                        biased;
                        read = near.read(&mut nobody) => if !matches!(read, Ok(1..)) { return },
                        () = &mut until => return,
                    }
                }
            }
        };
        tokio::spawn(with(self.dice(), arrives));
    }
}

/// The effect of the last change that has one cannot be read any more. Gives the version, and what was
/// there.
const SPOILT: &str = "{\"month";

pub fn damage(path: &Path) -> (i64, String) {
    let sql = rusqlite::Connection::open(path).unwrap();
    let last = "SELECT version, effect FROM applications WHERE effect IS NOT NULL
         ORDER BY version DESC LIMIT 1";
    let last = sql.query_row(last, [], |row| Ok((row.get(0)?, row.get(1)?)));
    let last: (i64, String) = last.unwrap();
    write_effect(&sql, last.0, SPOILT);
    last
}

pub fn write_effect(sql: &rusqlite::Connection, version: i64, effect: &str) {
    let update = "UPDATE applications SET effect = ?1 WHERE version = ?2";
    let all = sql.execute(update, rusqlite::params![effect, version]);
    assert_eq!(all.unwrap(), 1);
}

/// Puts back what was there. The machine may have the budget of another one by now, where the version is something
/// else and nothing is wrong with it.
pub fn mend(sql: &rusqlite::Connection, version: i64, effect: &str) {
    let is_it = "SELECT effect = ?2 FROM applications WHERE version = ?1";
    let is_it = sql.query_row(is_it, rusqlite::params![version, SPOILT], |row| row.get(0));
    if is_it.unwrap_or(false) {
        write_effect(sql, version, effect);
    }
}

/// The steps are known by their own text.
fn step_of(step: &str) -> &'static str {
    let all = [
        &kanz_store::STEPS[..],
        &kanz_store::STEPS_OF_A_COPY[..],
        &kanz_store::STEPS_OF_A_CHANGE[..],
        &kanz_store::STEPS_OFFLINE[..],
        &kanz_store::STEPS_OF_A_PROMOTION[..],
    ];
    let known = all.into_iter().flatten().find(|one| **one == step);
    known.copied().unwrap_or("no step")
}

fn head(request: &[u8]) -> String {
    let line = request.split(|one| *one == b'\r').next().unwrap();
    let line = String::from_utf8_lossy(line).into_owned();
    // The stamp in it is random.
    line.split('?').next().unwrap().to_owned()
}

fn kind(request: &[u8]) -> Kind {
    let head = head(request);
    match head.split(' ').nth(1).unwrap_or_default() {
        "/v1/copy/hello" => Kind::Hello,
        "/v1/copy/file" => Kind::File,
        "/v1/copy/log" => Kind::Log,
        _ => Kind::Change,
    }
}

/// What the network says in the place of a main server.
pub const MADE_UP: &str = "Something went wrong here.";

/// The answer of a main server that did nothing.
fn refusal(status: u16) -> Vec<u8> {
    let code = match status {
        503 => "busy",
        507 => "disk_full",
        409 => "refused",
        _ => "internal",
    };
    let body = format!("{{\"code\":\"{code}\",\"message\":\"{MADE_UP}\"}}");
    let length = body.len();
    let head = "content-type: application/json\r\nconnection: close\r\n";
    format!("HTTP/1.1 {status} So\r\n{head}content-length: {length}\r\n\r\n{body}").into_bytes()
}

/// What waited was not on the disk yet.
fn forget_what_waits(queue: &Path) {
    let sql = rusqlite::Connection::open(queue).unwrap();
    sql.execute("DELETE FROM queue WHERE state IN ('queued', 'sent')", [])
        .unwrap();
}

/// What happened to what.
fn named(kind: Kind, fate: Fate) -> String {
    let fate = format!("{fate:?}");
    format!("{kind:?} {}", fate.split('(').next().unwrap())
}

impl Greeted {
    /// As the files of the main server have it, for a copy that says whose budget it has and up to where.
    fn now(folder: &Path, request: &[u8]) -> Self {
        let text = String::from_utf8_lossy(request);
        // One of its file, and one of the last version that it ever had when that is later (R42).
        let asked = text.lines().next().unwrap_or_default();
        let mut stamps = asked.split("stamp=").skip(1);
        let budget = text.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("kanz-budget")
                .then(|| value.trim().to_owned())
        });
        let Some(knows) = Knows::read(&folder.join("queue.db")) else {
            return Self::default();
        };
        Self {
            has_another: budget.is_some() && knows.budget != budget,
            is_over: knows.is_copy() || knows.seen > knows.replaced,
            lacks_the_last: stamps.any(|stamp| {
                let stamp = stamp.split(['&', ' ']).next().unwrap();
                !has_the_stamp(folder, stamp)
            }),
        }
    }
}

/// What is in a request or in an answer. Nothing before it is whole.
fn body_of(all: &[u8]) -> serde_json::Value {
    let end = all.windows(4).position(|four| four == b"\r\n\r\n");
    let body = end.and_then(|end| serde_json::from_slice(&all[end + 4..]).ok());
    body.unwrap_or_default()
}

/// A change as it is without its key.
fn without_its_key(request: &[u8]) -> Vec<u8> {
    let end = 4 + (request.windows(4).position(|four| four == b"\r\n\r\n")).unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&request[end..]).unwrap();
    body.as_object_mut().unwrap().remove("idempotency_key");
    let body = body.to_string();
    let head = String::from_utf8_lossy(&request[..end]);
    let head = head.lines().filter(|line| !line.is_empty());
    let length = format!("content-length: {}", body.len());
    let head = head.map(
        |line| match line.to_lowercase().starts_with("content-length:") {
            true => length.clone(),
            false => line.to_owned(),
        },
    );
    let head: Vec<_> = head.collect();
    format!("{}\r\n\r\n{body}", head.join("\r\n")).into_bytes()
}

/// Takes the first change out of a log. Every event is a chunk of its own there.
struct Skips {
    came: Vec<u8>,
    is_in_the_log: bool,
    /// When a change was taken out.
    done: Option<Instant>,
}

impl Skips {
    /// What goes on of what came.
    fn takes(&mut self, part: &[u8]) -> Vec<u8> {
        self.came.extend(part);
        let end = |all: &[u8], of: &[u8]| {
            let at = all.windows(of.len()).position(|some| some == of);
            at.map(|at| at + of.len())
        };
        let mut goes_on = Vec::new();
        while self.done.is_none() {
            let head = match self.is_in_the_log {
                true => end(&self.came, b"\r\n"),
                false => end(&self.came, b"\r\n\r\n"),
            };
            let Some(head) = head else { return goes_on };
            let mut whole = head;
            if self.is_in_the_log {
                let size = String::from_utf8_lossy(&self.came[..head - 2]).into_owned();
                whole += 2 + usize::from_str_radix(&size, 16).unwrap();
            }
            if self.came.len() < whole {
                return goes_on;
            }
            let one: Vec<_> = self.came.drain(..whole).collect();
            if self.is_in_the_log && one[head..].starts_with(b"event: change") {
                self.done = Some(Instant::now());
            } else {
                goes_on.extend(one);
            }
            self.is_in_the_log = true;
        }
        goes_on.append(&mut self.came);
        goes_on
    }

    /// Ends a little after that.
    async fn is_noticed(&self) {
        match self.done {
            Some(done) => sleep_until(done + Duration::from_millis(1500)).await,
            None => std::future::pending().await,
        }
    }
}

/// Reads one request to its end.
async fn request(from: &mut DuplexStream) -> Option<Vec<u8>> {
    let mut all = Vec::new();
    let mut part = vec![0; 1 << 16];
    loop {
        if let Some(end) = all.windows(4).position(|four| four == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&all[..end]).to_lowercase();
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "));
            let length: usize = length.map_or(0, |length| length.trim().parse().unwrap());
            if all.len() >= end + 4 + length {
                return Some(all);
            }
        }
        match from.read(&mut part).await {
            Ok(read @ 1..) => all.extend(&part[..read]),
            _ => return None,
        }
    }
}

/// One connection of a copy, from its first byte to its end.
struct Connection {
    net: Arc<Net>,
    from: Arc<Life>,
    to: usize,
    line: watch::Receiver<(Way, u32)>,
    cuts: u32,
    /// How long a part takes. Each way of each copy has its own, so that nothing comes at the very same
    /// moment as something else.
    takes: Duration,
}

/// It is over, for both ends.
struct Cut;

impl Connection {
    /// Ends when the connection has to.
    async fn is_cut(&self) {
        let mut line = self.line.clone();
        let cut = |now: &(Way, u32)| now.0 == Way::Down || now.1 != self.cuts;
        let _ = line.wait_for(cut).await;
    }

    /// Something is on its way, for as long as that takes.
    async fn passes(&self, takes: Duration) -> Result<(), Cut> {
        let mut line = self.line.clone();
        let there = async {
            sleep(takes).await;
            let _ = line.wait_for(|now| now.0 != Way::Silent).await;
        };
        tokio::select! {
            biased;
            () = self.is_cut() => Err(Cut),
            () = self.from.has_ended() => Err(Cut),
            () = there => Ok(()),
        }
    }

    /// Whether the main server has a change already.
    fn has_it(&self, request: &[u8]) -> bool {
        let folder = {
            let inner = self.net.inner();
            inner
                .here
                .get(&self.to)
                .map(|(life, _)| life.folder.clone())
        };
        let body = body_of(request);
        let key = body["idempotency_key"].as_str();
        let has = folder.map(|folder| nobodys(|| what_is_on(&folder)));
        has.is_some_and(|has| key.is_some_and(|key| has.made.contains(key)))
    }

    /// Nothing comes any more. It ends when the one who asked gives up.
    async fn is_silent(&self, near: &mut (impl AsyncRead + Unpin)) {
        let mut nobody = [0; 64];
        tokio::select! {
            biased;
            () = self.is_cut() => {}
            () = self.from.has_ended() => {}
            _ = near.read(&mut nobody) => {}
        }
    }

    async fn carry(self, near: &mut DuplexStream) -> Result<(), Cut> {
        let Some(request) = request(near).await else {
            return Ok(());
        };
        let kind = kind(&request);
        let request = match self.net.without {
            Some(Without::Key) if kind == Kind::Change => without_its_key(&request),
            _ => request,
        };
        let fate = self.net.fate(self.from.who, kind);
        let who = NAMES[self.from.who];
        let how = fate.map_or(String::new(), |fate| format!(", {fate:?}"));
        self.net
            .note(format!("{who} asks: {}{how}", head(&request)));
        let slow = match fate {
            Some(Fate::Slow(more)) => Duration::from_millis(more),
            _ => Duration::ZERO,
        };
        let takes = self.takes + slow;
        self.passes(takes).await?;
        match fate {
            Some(Fate::CutBefore) => return Err(Cut),
            Some(Fate::Late(after)) => {
                (self.net).arrives_later(self.to, self.from.who, request, after);
                return Err(Cut);
            }
            Some(Fate::Twice(after)) => {
                (self.net).arrives_later(self.to, self.from.who, request.clone(), after);
            }
            Some(Fate::Says(status)) => {
                self.passes(takes).await?;
                // It never refuses what it is going to make when it arrives later, or what it has.
                let status = match status {
                    409 if self.net.something_is_late() || self.has_it(&request) => 503,
                    status => status,
                };
                let _ = near.write_all(&refusal(status)).await;
                if status == 507 {
                    self.net.inner().full.insert(self.from.who);
                }
                if status == 409 && kind == Kind::Change {
                    let key = body_of(&request)["idempotency_key"]
                        .as_str()
                        .map(str::to_owned);
                    self.net.inner().by_main.extend(key);
                }
                return Ok(());
            }
            _ => {}
        }
        let (there, mut far) = self.net.hands(self.to, self.from.who).ok_or(Cut)?;
        let before = match kind {
            Kind::Change => nobodys(|| version_of(&there.folder)),
            _ => 0,
        };
        if far.write_all(&request).await.is_err() {
            return Err(Cut);
        }
        let mut most = match fate {
            Some(Fate::CutAt(most) | Fate::SilentAt(most)) => most,
            _ => usize::MAX,
        };
        let mut skips = matches!(fate, Some(Fate::Skips)).then(|| Skips {
            came: Vec::new(),
            is_in_the_log: false,
            done: None,
        });
        if skips.is_some() {
            self.net.inner().skipped.insert(self.from.who);
        }
        let is_noticed = async |skips: &Option<Skips>| match skips {
            Some(skips) => skips.is_noticed().await,
            None => std::future::pending().await,
        };
        let (mut asks, mut hears) = split(near);
        let (mut part, mut nobody) = (vec![0; 1 << 16], [0; 64]);
        let mut answer = Vec::new();
        loop {
            let read = tokio::select! {
                biased;
                () = self.is_cut() => return Err(Cut),
                () = self.from.has_ended() => return Err(Cut),
                () = there.has_ended() => return Err(Cut),
                () = is_noticed(&skips) => return Err(Cut),
                // Whoever asked has gone.
                _ = asks.read(&mut nobody) => return Ok(()),
                read = far.read(&mut part) => match read {
                    Ok(read @ 1..) => read,
                    _ => return Ok(()),
                },
            };
            if matches!(fate, Some(Fate::AnswerLost)) {
                return Err(Cut);
            }
            let mut refused = None;
            let mut hello = None;
            if kind == Kind::Hello {
                hello = Some(nobodys(|| Greeted::now(&there.folder, &request)));
                let today = there.clock.now().today;
                let one = (self.from.who, self.net.tick(), today);
                self.net.inner().heard_days.push(one);
            }
            if kind == Kind::Change {
                answer.extend(&part[..read]);
                refused = self.net.is_refused(&there, &request, &answer, before);
            }
            self.passes(takes).await?;
            if let Some(skips) = &mut skips {
                if hears.write_all(&skips.takes(&part[..read])).await.is_err() {
                    return Ok(());
                }
                continue;
            }
            let sent = read.min(most);
            most -= sent;
            if hears.write_all(&part[..sent]).await.is_err() {
                return Ok(());
            }
            if sent == read {
                let mut inner = self.net.inner();
                inner.by_main.extend(refused);
                let hello = hello.map(|hello| ((self.from.who, self.to), hello));
                inner.hellos.extend(hello);
            } else {
                let fate = fate.unwrap();
                *(self.net.inner().faults)
                    .entry(named(kind, fate))
                    .or_default() += 1;
                if matches!(fate, Fate::SilentAt(_)) {
                    // The main server does not know either.
                    self.is_silent(&mut asks).await;
                }
                return Err(Cut);
            }
        }
    }
}

/// Something that goes on now and then, and lets others go first in between.
pub struct ByTurns<T> {
    dice: Option<Dice>,
    inner: Pin<Box<dyn Future<Output = T> + Send>>,
}

impl<T: 'static> ByTurns<T> {
    pub fn new(net: &Arc<Net>, inner: impl Future<Output = T> + Send + 'static) -> Self {
        let mut dice = net.dice();
        let of_its_own = dice.as_mut().map(|dice| Dice::new(dice.next()));
        let inner = Box::pin(with(of_its_own, inner));
        Self { dice, inner }
    }
}

impl<T> Future for ByTurns<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        if self.dice.as_mut().is_some_and(|dice| dice.rarely(2)) {
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        self.inner.as_mut().poll(context)
    }
}

/// One machine, for what Kanz asks of the computer.
pub struct Computer {
    net: Arc<Net>,
    life: Arc<Life>,
    /// For what the machine does by itself.
    dice: Option<Mutex<Dice>>,
}

impl Computer {
    pub fn new(net: &Arc<Net>, life: &Arc<Life>) -> Self {
        Self {
            net: Arc::clone(net),
            life: Arc::clone(life),
            dice: net.dice().map(Mutex::new),
        }
    }
}

impl Around for Computer {
    fn connect(&self, address: &Address) -> Connects {
        let (net, life) = (Arc::clone(&self.net), Arc::clone(&self.life));
        let address = address.to_string();
        let dice = self.dice.as_ref().map(the_next);
        Box::pin(async move {
            let refused = || io::Error::from(io::ErrorKind::ConnectionRefused);
            let to = (0..MACHINES).find(|who| address == crate::net::address(*who));
            let to = to.ok_or_else(refused)?;
            let who = u64::try_from(life.who).unwrap();
            let takes = Duration::from_millis(1 + 2 * who);
            net.inner().connections += 1;
            let line = net.line(life.who);
            let (way, cuts) = *line.borrow();
            let is_there = net.inner().here.contains_key(&to);
            if life.is_over() || way == Way::Down || !is_there {
                sleep(takes).await;
                return Err(refused());
            }
            let connection = Connection {
                net,
                from: life,
                to,
                line,
                cuts,
                takes,
            };
            let (near, far) = duplex(1 << 16);
            let carries = async move {
                let mut far = far;
                let _ = connection.carry(&mut far).await;
                // The end is on its way as long as a part is. When the main server goes, all hear of
                // it, and which of them the runtime wakes first is random.
                sleep(takes).await;
            };
            tokio::spawn(with(dice, carries));
            Ok(Box::new(near) as Box<dyn Stream>)
        })
    }

    fn works(&self, work: Box<dyn FnOnce() + Send>) {
        self.net.works();
        // Those who ask have dice of their own, so this is what the machine does by itself.
        if self.dice.is_none() || DICE.try_with(|_| ()).is_err() {
            self.net.has_somebody_look(self.life.who);
        }
        let Some(dice) = self.dice.as_ref().map(the_next) else {
            as_one(&self.life, work);
            return;
        };
        // A thread for such work begins when it can.
        let life = Arc::clone(&self.life);
        let works = tokio::spawn(async move {
            lets_others_go(dice).await;
            as_one(&life, work);
        });
        self.life.tasks.lock().unwrap().push(works);
    }

    /// More often than outside of a test, so that a run comes to it.
    fn tells_every(&self) -> Duration {
        Duration::from_secs(10)
    }

    fn moved(&self, from: Option<State>, by: Event, to: Option<State>) {
        if self.life.is_over() {
            return;
        }
        let one = (state(from), by.kind().word(), state(to));
        if from != to {
            let (who, (before, by, after)) = (NAMES[self.life.who], one);
            self.net.note(format!("{who}: {before} by {by}: {after}"));
        }
        let mut inner = self.net.inner();
        *inner.moves.entry(one).or_default() += 1;
        let is_alone = |state: State| matches!(state, State::Offline | State::NeedsAttention(_));
        match to {
            None => drop(inner.states.remove(&self.life.who)),
            Some(to) if from.map(is_alone) == Some(is_alone(to)) => {
                if let Some((state, _)) = inner.states.get_mut(&self.life.who) {
                    *state = to;
                }
            }
            Some(to) => drop(inner.states.insert(self.life.who, (to, Instant::now()))),
        }
        if let Some(State::NeedsAttention(reason)) = to.filter(|_| from != to) {
            let at = self.net.ticks.fetch_add(1, Ordering::Relaxed);
            let knows = Knows::read(&self.life.folder.join("queue.db"));
            let main = knows.as_ref().and_then(|knows| knows.main.clone());
            let to = (0..MACHINES).find(|who| main == Some(address(*who)));
            let hello = to.and_then(|to| inner.hellos.get(&(self.life.who, to)));
            let hello = hello.copied().unwrap_or_default();
            inner.alarms.push(Alarm {
                who: self.life.who,
                reason,
                main,
                hello,
                at,
            });
            *inner.reasons.entry(format!("{reason:?}")).or_default() += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files with these kinds, in the order that they were heard: `k` for a `kanz.db`, `o` for an `offline.db`.
    /// An `offline.db` was made for each `o`.
    fn heard(kinds: &str) -> Shown {
        let mut shown = Shown::default();
        for kind in kinds.chars() {
            shown.swaps += u32::from(kind == 'o');
            shown.files.push(File {
                opened: String::new(),
                is_offline: Some(kind == 'o'),
                swaps: shown.swaps,
            });
        }
        shown
    }

    #[test]
    fn a_file_may_be_heard_after_the_one_that_came_later() {
        // The first `kanz.db` is heard after the `offline.db` that was made of it.
        let mut shown = heard("ok");
        assert_eq!(shown.is_after(0, 2), None);
        assert_eq!(shown.took_its_name(1), None);
        // Now it is known which of the two is the later one, and nobody who asks gets the first one.
        assert_eq!(shown.is_after(1, 2), Some(0));
    }

    #[test]
    fn nobody_has_a_file_that_another_one_took_the_name_of() {
        // Somebody asked before anything was heard. A swap leaves them on their file.
        let mut shown = heard("kok");
        assert_eq!((shown.is_after(1, 1), shown.is_after(2, 2)), (None, None));
        assert_eq!(shown.took_its_name(0), None);
        let mut shown = heard("kk");
        assert_eq!(shown.is_after(1, 1), None);
        assert_eq!(shown.took_its_name(0), Some(1));
        // An `offline.db` came and went, and nobody heard of it.
        shown.files[1].swaps += 1;
        assert_eq!(shown.took_its_name(0), None);
    }
}
