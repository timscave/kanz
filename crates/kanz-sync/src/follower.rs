//! The one task that has to do with the main server. It says hello, gets the file, reads the log,
//! joins and leaves, one after the other. So none of them has to look out for another one.
//!
//! What comes next is decided by [`Machine`]. This raises the events, and does what comes of them.

use std::collections::VecDeque;
use std::future::{Future, pending};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use kanz_commands::sync::{ConnectMainInput, DisconnectMainInput, SyncView};
use kanz_commands::{Commands, Contents, DATA_FORMAT, Hello, Holds, ROOM, is_possible};
use kanz_ops::{Code, Problem};
use kanz_store::{FILE_VERSION, Follows, Last, Logged, MainServer, StoreError, has_room};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until, timeout};

use crate::around::Around;
use crate::client::{Client, Log, SILENCE, Trouble};
use crate::download::{Alone, Coming, Expected, Failed, Kept, Put, changed, download, put};
use crate::events::{Heard, Said};
use crate::join::{self, Way, compare, count, says};
use crate::sending::{self, Writer, Writes};
use crate::states::{Do, Event, Machine, Reason, Side, State, Unfit};
use crate::view::{OldIs, Shown, view};
use crate::{Server, device};

/// How long after a short cut it says hello, and says it again when nobody answered.
pub(crate) const SOON: Duration = Duration::from_millis(250);
/// How long after the start a change waits for the first try, on a server that stays.
const A_MOMENT: Duration = Duration::from_millis(500);
/// How long nothing happens before what was put off is written. Whoever got an answer has read it by then,
/// and a change that comes right after another one waits for nothing of that one.
const REST: Duration = Duration::from_millis(100);
/// How often it looks whether the computer slept.
pub(crate) const LOOK: Duration = Duration::from_secs(2);
/// A budget that is changed all the time while it joins.
const TIMES: usize = 3;
/// How long after a budget came again it is no chance that the file here is damaged once more.
const AGAIN: Duration = Duration::from_secs(24 * 3600);
/// How many logs may end one after the other before they said anything whole, and count as a short cut. A
/// main server that is started again twice does that. One that always does it is not there.
const EMPTY: usize = 3;

/// What was done, for the one who asked.
#[derive(Debug)]
pub(crate) struct Did {
    pub(crate) did: String,
    /// Where that is which was here.
    pub(crate) kept: Kept,
}

/// What somebody asks of the task.
pub(crate) enum Order {
    /// Try now. It is answered once that is over.
    Now(oneshot::Sender<()>),
    /// Something changed about this machine that the task did not do.
    Look,
    /// What a person has to know of the main server that this one took the place of.
    OldIs(Option<OldIs>),
    /// A change was made here, on an `offline.db`.
    Made,
    /// One is in the queue, and not in the `offline.db`.
    Lacks,
    /// A request found something wrong with this machine, while the file with this name was served.
    Failed(Event, String),
    /// Somebody kept a change that was set aside. It is answered once it is known what comes of it now.
    Kept(oneshot::Sender<()>),
    /// The same, and they go on without it.
    LeftOut,
    Connect(ConnectMainInput, oneshot::Sender<Result<Did, Problem>>),
    Disconnect(DisconnectMainInput, oneshot::Sender<Result<Did, Problem>>),
    /// A change of a copy.
    Write(Box<Writer>),
}

/// What everyone else may see of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) shown: Shown,
    /// Whether a try is under way, or the first one was not made yet.
    pub(crate) is_trying: bool,
    /// Whether the first one is not over. Nobody knows how it is until then.
    pub(crate) is_first: bool,
}

/// How a try to say hello ended.
struct Greeted {
    holds: Holds,
    path: PathBuf,
    /// Whether this machine can write anything. Only looked at after its disk was full.
    has_room: bool,
    hello: Result<Hello, Trouble>,
}

pub(crate) type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// What it is waiting for.
enum Doing {
    /// The next try, if there is one.
    Nothing,
    Hello(Later<Result<Box<Greeted>, Problem>>),
    Download(Later<Result<Coming, Failed>>),
    Opening(Later<Result<Log, Trouble>>),
    Log(Box<Log>),
}

/// What came of it.
enum Came {
    Try,
    Greeted(Result<Box<Greeted>, Problem>),
    Downloaded(Result<Coming, Failed>),
    Opened(Result<Log, Trouble>),
    Said(Result<Heard, Trouble>),
}

/// The main server that hello fits.
pub(crate) struct There {
    pub(crate) client: Client,
    main: MainServer,
    /// The name of this machine.
    name: String,
    /// The join it was asked for. Nothing it says is written for another one.
    pub(crate) joined: String,
    pub(crate) hello: Hello,
    /// When it said so.
    pub(crate) said: Moment,
    /// The budget file of this machine.
    path: PathBuf,
    /// The last version here.
    last: Option<Last>,
    /// The last one that this machine had. Later than that when the budget file is older (R10).
    known: Option<Last>,
}

impl There {
    pub(crate) fn version_here(&self) -> u64 {
        self.last.as_ref().map_or(0, |last| last.version)
    }

    pub(crate) fn says(&self) -> crate::client::Says {
        crate::client::Says {
            budget: Some((self.hello.budget.clone(), self.hello.replaced)),
            name: Some(self.name.clone()),
            joins: false,
        }
    }
}

/// A moment that is also told how long ago it was when the computer slept since.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment {
    at: Instant,
    /// How long the computer had slept by then.
    slept: Duration,
}

impl Moment {
    /// The clock that measures stands still while the computer sleeps.
    pub(crate) fn ago(self, slept: Duration) -> Duration {
        self.at.elapsed() + slept.saturating_sub(self.slept)
    }
}

/// Why nothing more of the log is written.
enum Stop {
    Event(Event),
    /// This machine follows another one by now, or by another join.
    Another,
}

pub(crate) struct Follower<S> {
    pub(crate) server: S,
    /// Whether the server goes on after what it was asked.
    stays: bool,
    /// The join by which this machine follows, as `queue.db` had it when that was looked at last.
    joined: Option<String>,
    /// Whether nobody could look there since somebody connected or disconnected, or since the start.
    pub(crate) is_unknown: bool,
    pub(crate) machine: Machine,
    /// The moment that the times of the machine are counted from.
    began: Instant,
    doing: Doing,
    pub(crate) there: Option<There>,
    /// The version of Kanz on the main server.
    kanz: Option<String>,
    /// When the main server was last heard.
    heard: Moment,
    /// Hello is said after a short cut: the state is what it was, for as long as nobody is silent for too
    /// long. This is what the silence is counted from.
    cut: Option<Instant>,
    /// The changes of this machine that go to the main server.
    pub(crate) writes: Writes,
    /// How many logs were opened since one of them said anything whole.
    empty: usize,
    /// Whether somebody asked for the try that is under way.
    was_asked: bool,
    /// Whether the main server was asked at all.
    was_tried: bool,
    /// Whether the first try is over. Until then nobody knows how it is.
    pub(crate) is_known: bool,
    /// Whether something may wait that is not shown, as when there was no room for an `offline.db`. It is
    /// looked at after each try.
    pub(crate) may_lack: bool,
    /// Whether something may be put off that belongs into `queue.db`.
    is_behind: bool,
    /// The join and the name of the main server that said hello, until they are written.
    named: Option<(String, String)>,
    /// Whether nothing of the log was written since the file was downloaded.
    is_fresh: bool,
    /// The version and the count of the main server when what came from it did not add up.
    broken: Option<(u64, i64)>,
    /// Whether the budget file here is missing or damaged.
    pub(crate) is_lost: bool,
    /// When a budget last came for one that was lost.
    came_again: Option<Moment>,
    /// Whether the budget came for nothing, for something on this machine. The main server makes the
    /// whole file for each one that asks, so it is asked again when somebody here says so.
    was_unable: bool,
    /// Whether the log or the file was refused, though hello said that it fits.
    was_refused: bool,
    alone: Alone,
    seen: watch::Sender<Seen>,
    waiting: Vec<oneshot::Sender<()>>,
    /// Those who kept a change that was set aside.
    choosing: Vec<oneshot::Sender<()>>,
    /// What a person has to know of the main server that this one took the place of.
    old: Option<OldIs>,
    /// What was told last.
    pub(crate) told: Option<SyncView>,
    /// How long the computer has slept since it was started.
    slept: Duration,
    stopped: watch::Receiver<bool>,
}

/// Whether the computer slept since `before`. The two clocks are not read in one moment.
fn has_slept(before: Duration, now: Duration) -> bool {
    now.saturating_sub(before) > Duration::from_secs(1)
}

/// What hello means for a machine that follows. `broken` is what the main server had when something from
/// it did not add up, unless somebody asked to try again.
fn judge(hello: &Hello, holds: &Holds, broken: Option<(u64, i64)>) -> Event {
    if holds.standing.budget.as_deref() != Some(hello.budget.as_str()) {
        return Event::Unfit(Unfit::OtherBudget);
    }
    if hello.format != DATA_FORMAT {
        let older = if hello.format > DATA_FORMAT {
            Side::Here
        } else {
            Side::There
        };
        return Event::Unfit(Unfit::OtherFormat(older));
    }
    // Kanz says no such thing.
    if !is_possible(hello.replaced, count(holds)) {
        return Event::Silent;
    }
    // R42: a higher count is taken over when the history here is the beginning of the one there.
    if !hello.current || !hello.known || hello.replaced < count(holds) {
        return Event::Unfit(Unfit::Replaced);
    }
    if !holds.is_here && hello.file > FILE_VERSION {
        return Event::Unfit(Unfit::OtherFormat(Side::Here));
    }
    if broken == Some((hello.version, hello.replaced)) {
        return Event::Broken;
    }
    Event::Fits {
        is_here: holds.is_here,
    }
}

pub(crate) const fn event_of(trouble: Trouble) -> Event {
    match trouble {
        Trouble::Unauthorized => Event::Unauthorized,
        Trouble::Full => Event::Full(Side::There),
        Trouble::Replaced => Event::Unfit(Unfit::Replaced),
        Trouble::Silent => Event::Silent,
    }
}

/// What keeps this machine from doing its part.
pub(crate) fn of_here(problem: &Problem) -> Event {
    match problem.code {
        Code::DiskFull => Event::Full(Side::Here),
        _ => Event::Unable,
    }
}

/// Says hello as the machine is now.
async fn greet<S: Server>(
    server: S,
    wait: Duration,
    patience: Duration,
) -> Result<Box<Greeted>, Problem> {
    sleep(wait).await;
    let here = server
        .run(|commands| {
            let (holds, path) = (commands.holds()?, commands.path().to_owned());
            let folder = path.parent();
            let has_room = folder.is_none_or(|folder| has_room(folder, ROOM).unwrap_or(true));
            Ok((holds, path, has_room))
        })
        .await;
    let (holds, path, has_room) = here?;
    let around = server.around();
    let hello = async {
        let main = &holds.follows.as_ref().ok_or(Trouble::Silent)?.main;
        client(around, main)?
            .hello(
                &says(&holds),
                holds.last.as_ref(),
                holds.last_known().as_ref(),
            )
            .await
    };
    let hello = timeout(patience, hello)
        .await
        .unwrap_or(Err(Trouble::Silent));
    Ok(Box::new(Greeted {
        hello,
        holds,
        path,
        has_room,
    }))
}

/// It was a private address when it was written down. One that is none now is never connected to.
pub(crate) fn client(around: Arc<dyn Around>, main: &MainServer) -> Result<Client, Trouble> {
    let address = crate::Address::read(&main.address).ok_or(Trouble::Silent)?;
    Ok(Client::new(around, address, main.token.clone()))
}

impl<S: Server> Follower<S> {
    pub(crate) fn new(
        server: S,
        stays: bool,
        seen: watch::Sender<Seen>,
        stopped: watch::Receiver<bool>,
    ) -> Self {
        let now = Instant::now();
        let slept = server.clock().slept();
        Self {
            server,
            stays,
            joined: None,
            is_unknown: true,
            machine: Machine::main(),
            began: now,
            doing: Doing::Nothing,
            there: None,
            kanz: None,
            heard: Moment { at: now, slept },
            cut: None,
            writes: Writes::default(),
            empty: 0,
            was_asked: false,
            was_tried: false,
            is_known: false,
            may_lack: false,
            is_behind: false,
            named: None,
            is_fresh: false,
            broken: None,
            is_lost: false,
            came_again: None,
            was_unable: false,
            was_refused: false,
            alone: Alone::default(),
            seen,
            waiting: Vec::new(),
            choosing: Vec::new(),
            old: None,
            told: None,
            slept,
            stopped,
        }
    }

    fn now(&self) -> Duration {
        self.began.elapsed()
    }

    /// Goes on until the server stops.
    pub(crate) async fn run(mut self, mut orders: mpsc::Receiver<Order>) {
        self.begin().await;
        let mut stopped = self.stopped.clone();
        let mut look = interval(LOOK);
        look.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            self.send_next().await;
            self.show().await;
            self.answer_the_choices();
            let looks = self.is_unknown || self.machine.state().is_some();
            // A server that was stopped in the middle of joining has nothing to wait for.
            debug_assert!(
                *stopped.borrow() || self.goes_on(),
                "nothing would ever happen again in {:?}",
                self.machine
            );
            tokio::select! {
                biased;
                () = is_true(&mut stopped) => break,
                order = orders.recv() => match order {
                    Some(order) => self.order(order).await,
                    None => break,
                },
                _ = look.tick(), if looks => self.look().await,
                // What has its turn goes on alone then.
                () = sleep_until(self.began + A_MOMENT), if self.stays && self.is_held_back() => {}
                heard = sending::heard(&mut self.writes) => self.heard_of(heard).await,
                came = came(&mut self.doing, self.machine.next_try().map(|at| self.began + at)) => {
                    self.on(came).await;
                }
                () = sleep(REST), if self.is_behind => self.catch_up().await,
            }
        }
        self.stops();
        if self.machine.state() == Some(State::Connected) {
            self.was_synced().await;
        }
        self.catch_up().await;
    }

    /// Whether a try is under way, or the first one was not made yet.
    pub(crate) fn is_trying(&self) -> bool {
        let is_copy = self.machine.state().is_some();
        let tries = self.machine.is_trying() || self.cut.is_some() || !self.was_tried;
        self.is_unknown || (is_copy && tries)
    }

    /// Whether a change that comes right after the start waits for the first try, since the main server may be
    /// there. One that would be queued by a server that stays is sent later, so nobody waits there for long.
    pub(crate) fn is_held_back(&self) -> bool {
        let is_first = self.is_trying() && !self.is_known;
        is_first && (!self.stays || self.began.elapsed() < A_MOMENT)
    }

    /// Whether something is waited for, on a copy that nobody has to give a new token.
    fn goes_on(&self) -> bool {
        match self.machine.state() {
            None | Some(State::NeedsAttention(Reason::Revoked)) => true,
            Some(_) => !matches!(self.doing, Doing::Nothing) || self.machine.next_try().is_some(),
        }
    }

    fn moment(&self) -> Moment {
        Moment {
            at: Instant::now(),
            slept: self.server.clock().slept(),
        }
    }

    /// What was heard is as of now.
    fn hears(&mut self) {
        self.heard = self.moment();
    }

    /// Reads from `queue.db` whom this machine follows, as it starts.
    async fn begin(&mut self) {
        self.let_go();
        let holds = match self.server.run(Commands::holds).await {
            Ok(holds) => holds,
            Err(problem) => {
                // The budget cannot be opened. The server tries it again, and this looks again.
                (self.is_unknown, self.machine) = (true, Machine::main());
                self.cannot_say(&problem);
                return;
            }
        };
        self.is_unknown = false;
        self.machine = match holds.follows {
            Some(_) => Machine::copy(self.now()),
            None => Machine::main(),
        };
        self.is_with(holds.joined);
    }

    /// Reads from `queue.db` whom this machine follows after somebody connected or disconnected, also when
    /// that failed: it may be decided all the same. Nothing that was open before is read any more.
    pub(crate) async fn begin_anew(&mut self) {
        self.let_go();
        let Ok(holds) = self.server.run(Commands::holds).await else {
            (self.is_unknown, self.machine) = (true, Machine::main());
            return;
        };
        self.is_unknown = false;
        let is_copy = holds.follows.is_some();
        if self.is_with(holds.joined) {
            let event = if is_copy {
                Event::Connect
            } else {
                Event::Disconnect
            };
            self.raise(event).await;
            return;
        }
        // It follows the same one, or none, as before.
        match self.machine.state() {
            Some(State::Connected | State::Syncing) => {
                self.cut = Some(Instant::now());
                self.greet_after_a_cut(Duration::ZERO);
            }
            Some(State::Offline | State::NeedsAttention(_)) if self.machine.is_trying() => {
                self.greet_now();
            }
            // The next try is set.
            Some(State::Offline | State::NeedsAttention(_)) | None => {}
        }
    }

    /// Ends what is open to a main server, and forgets what that one said.
    fn let_go(&mut self) {
        (self.doing, self.there, self.cut) = (Doing::Nothing, None, None);
        self.writes.give_up();
    }

    /// Notes the join. Whether it is another one than before.
    fn is_with(&mut self, joined: Option<String>) -> bool {
        if self.joined == joined {
            return false;
        }
        self.joined = joined;
        (self.kanz, self.broken, self.told) = (None, None, None);
        (self.empty, self.was_unable, self.came_again) = (0, false, None);
        self.was_refused = false;
        // Nobody looked while this was a main server.
        self.slept = self.server.clock().slept();
        self.server.changed_its_role();
        true
    }

    /// Tells everyone what has changed.
    async fn show(&mut self) {
        let shown = Shown {
            state: self.machine.state(),
            downloads: matches!(self.doing, Doing::Download(_)),
            kanz: self.kanz.clone(),
            sending: self.writes.sending(),
            old: self.old.clone(),
        };
        let is_trying = self.is_trying();
        self.is_known |= !is_trying;
        let seen = Seen {
            shown: shown.clone(),
            is_trying,
            is_first: !self.is_known,
        };
        let is_new = self.seen.send_if_modified(|last| {
            let is_new = *last != seen;
            *last = seen;
            is_new
        });
        if !is_trying {
            for one in self.waiting.drain(..) {
                let _ = one.send(());
            }
        }
        if is_new || self.told.is_none() {
            self.tell(shown).await;
        }
    }

    async fn tell(&mut self, shown: Shown) {
        let is_offline = self.server.is_offline();
        let view = self.server.run(move |commands| {
            let view = view(commands, &shown, is_offline)?;
            // What a request gets that needs the budget before it is here.
            commands.waits_for(view.next.as_deref());
            Ok(view)
        });
        if let Ok(view) = view.await
            && self.told.as_ref() != Some(&view)
        {
            self.server.tell(&view);
            self.told = Some(view);
        }
    }

    /// Looks whether the computer slept. Whatever was open is cut then, and nobody has to wait for the
    /// silence.
    async fn look(&mut self) {
        if self.is_unknown {
            self.begin().await;
            return;
        }
        // The log may never rest.
        self.catch_up().await;
        let now = self.server.clock().slept();
        let woke = has_slept(self.slept, now);
        self.slept = now;
        if !woke {
            self.look_at_the_file().await;
            return;
        }
        if matches!(self.doing, Doing::Log(_) | Doing::Opening(_)) {
            // It gets as long to answer as after any cut. When it was last heard stays what it was.
            self.cut = Some(Instant::now());
            self.greet_after_a_cut(Duration::ZERO);
        } else {
            self.raise(Event::Try { asked: true }).await;
        }
    }

    /// Writes what was put off. What fails now stays put off, and is no trouble before something fails that
    /// somebody waits for. It is written with what comes next, or as the server stops.
    async fn catch_up(&mut self) {
        if std::mem::take(&mut self.is_behind) {
            let named = self.named.take();
            let write = move |commands: &Commands| {
                let machine = commands.machine();
                if let Some((joined, name)) = named {
                    // When that fails, the next hello has it again.
                    let _ = machine.main_is_named(&joined, &name);
                }
                let written = machine.catch_up();
                written.map_err(kanz_commands::problem)
            };
            let _ = self.server.run(write).await;
        }
    }

    /// Whether the budget file here can still be read, for as long as nothing else would find out. One that
    /// cannot comes again at once, also when the main server has nothing new.
    async fn look_at_the_file(&mut self) {
        // Hello looks at it too.
        if !matches!(self.doing, Doing::Log(_) | Doing::Opening(_)) {
            return;
        }
        let holds = self.server.run(Commands::holds).await;
        if holds.is_ok_and(|holds| !holds.is_here) {
            self.is_lost = true;
            self.raise(Event::Gap).await;
        }
    }

    /// What it means that something failed on this machine. A budget file that is damaged comes again from
    /// the main server, and no person has to do anything for that.
    pub(crate) async fn failed_here(&mut self, problem: &Problem) -> Event {
        let event = of_here(problem);
        if event == Event::Unable {
            let look = self.server.run(|commands| Ok(commands.has_lost_its_file()));
            if look.await.unwrap_or(false) {
                self.is_lost = true;
                return Event::Gap;
            }
        }
        event
    }

    async fn order(&mut self, order: Order) {
        match order {
            Order::Now(answer) => {
                self.look_at_the_file().await;
                self.raise(Event::Try { asked: true }).await;
                self.waiting.push(answer);
            }
            Order::Look => self.told = None,
            Order::OldIs(old) => self.old = old,
            Order::Made => {
                self.told = None;
                self.raise(Event::Write).await;
                self.raise(Event::Able).await;
            }
            Order::Lacks => (self.told, self.may_lack) = (None, true),
            Order::Kept(answer) => {
                self.was_settled(Event::Mine).await;
                self.choosing.push(answer);
            }
            Order::LeftOut => self.was_settled(Event::Theirs).await,
            // Several can find at once that the file is damaged. It is made again for the first one, and what the
            // others say is of a file that is gone.
            Order::Failed(_, opened) if !self.server.serves(&opened) => {}
            // When it is the `offline.db`, that is made again before anybody hears of this.
            Order::Failed(event, _) => self.raise(event).await,
            Order::Connect(input, answer) => {
                let mut stopped = self.stopped.clone();
                let answered = tokio::select! {
                    biased;
                    () = is_true(&mut stopped) => return,
                    answered = self.connect(input) => answered,
                };
                self.begin_anew().await;
                self.show().await;
                let _ = answer.send(answered);
            }
            Order::Write(writer) => self.asked(*writer).await,
            Order::Disconnect(input, answer) => {
                let answered = self.disconnect(input).await;
                self.begin_anew().await;
                self.show().await;
                let _ = answer.send(answered);
            }
        }
    }

    /// Something that was set aside is queued again, or left out. What is served shows that, also while the
    /// queue is being sent.
    async fn was_settled(&mut self, event: Event) {
        (self.told, self.may_lack) = (None, true);
        self.raise(event).await;
        let is_sending = matches!(
            self.machine.state(),
            Some(State::Connected | State::Syncing)
        );
        if is_sending && self.server.is_offline() {
            let made = self.server.show_what_waits().await;
            self.could_be_made(made.map(|_| ())).await;
        }
    }

    /// Tells those who kept a change once nothing more comes of it now: it is on the main server, or a
    /// conflict again, or it waits with the rest of the queue.
    fn answer_the_choices(&mut self) {
        let goes_on = match self.machine.state() {
            Some(State::Syncing) => true,
            Some(State::Offline | State::NeedsAttention(_)) => self.is_held_back(),
            Some(State::Connected) | None => false,
        };
        if !goes_on {
            for one in self.choosing.drain(..) {
                let _ = one.send(());
            }
        }
    }

    /// What came of what it was doing.
    async fn on(&mut self, came: Came) {
        match came {
            Came::Try => self.raise(Event::Try { asked: false }).await,
            Came::Greeted(greeted) => self.greeted(greeted).await,
            Came::Opened(Ok(log)) => {
                self.hears();
                (self.cut, self.was_refused) = (None, false);
                self.doing = Doing::Log(Box::new(log));
                self.empty += 1;
                self.look_whether_done().await;
            }
            // It may have changed since hello, and then hello says how. When it says that all is well, and the log
            // is refused again, only a person can help. Nobody may take that for silence.
            Came::Opened(Err(Trouble::Replaced)) if !self.was_refused => {
                self.was_refused = true;
                self.hears();
                self.greet_after_a_cut(Duration::ZERO);
            }
            Came::Opened(Err(trouble)) => self.raise(event_of(trouble)).await,
            Came::Downloaded(Ok(coming)) => self.replace(coming).await,
            Came::Downloaded(Err(failed)) => {
                let event = self.did_not_come(failed);
                self.raise(event).await;
            }
            Came::Said(Ok(heard)) => self.heard(heard).await,
            Came::Said(Err(_)) => {
                if self.empty <= EMPTY && self.heard.at.elapsed() < SILENCE {
                    // Always a little later: whatever cuts every log would be asked without end.
                    self.greet_after_a_cut(SOON);
                } else {
                    self.raise(Event::Silent).await;
                }
            }
        }
    }

    /// Has the machine decide, and does what comes of it.
    pub(crate) async fn raise(&mut self, event: Event) {
        let mut events = VecDeque::from([event]);
        while let Some(event) = events.pop_front() {
            if let Event::Try { asked } = event {
                self.was_asked |= asked;
            }
            let before = self.machine.state();
            let all = self.machine.on(event, self.now());
            self.server
                .around()
                .moved(before, event, self.machine.state());
            // What is known of another main server says nothing about when this one was heard.
            let is_another = matches!(event, Event::Connect | Event::Disconnect);
            if before == Some(State::Connected) && self.machine.state() != before && !is_another {
                self.was_synced().await;
            }
            for one in all {
                match one {
                    Do::Close => {
                        self.doing = Doing::Nothing;
                        self.cut = None;
                        self.may_lack = true;
                        self.writes.give_up();
                    }
                    Do::Hello => self.greet_now(),
                    Do::Follow => self.open_the_log(),
                    Do::Download => events.extend(self.start_the_download()),
                }
            }
        }
    }

    fn greet_now(&mut self) {
        let hello = greet(self.server.clone(), Duration::ZERO, SILENCE);
        self.doing = Doing::Hello(Box::pin(hello));
    }

    /// Hello after a connection that was good a moment ago. The main server may only have started again.
    fn greet_after_a_cut(&mut self, wait: Duration) {
        let since = *self.cut.get_or_insert(self.heard.at);
        let left = SILENCE.saturating_sub(since.elapsed() + wait);
        self.doing = Doing::Hello(Box::pin(greet(self.server.clone(), wait, left)));
    }

    async fn greeted(&mut self, greeted: Result<Box<Greeted>, Problem>) {
        self.doing = Doing::Nothing;
        self.was_tried = true;
        let was_asked = std::mem::take(&mut self.was_asked);
        let greeted = match greeted {
            Ok(greeted) => greeted,
            Err(problem) => {
                self.raise(of_here(&problem)).await;
                return;
            }
        };
        if greeted.holds.joined != self.joined {
            self.begin_anew().await;
            return;
        }
        if was_asked {
            (self.was_unable, self.came_again) = (false, None);
        }
        let was_full =
            self.machine.state() == Some(State::NeedsAttention(Reason::DiskFull(Side::Here)));
        if was_full && !greeted.has_room {
            self.raise(Event::Full(Side::Here)).await;
            return;
        }
        if was_full {
            self.raise(Event::Able).await;
        }
        let hello = match greeted.hello {
            Ok(hello) => hello,
            Err(Trouble::Silent)
                if (self.cut).is_some_and(|since| since.elapsed() + SOON < SILENCE) =>
            {
                self.greet_after_a_cut(SOON);
                return;
            }
            Err(trouble) => {
                self.raise(event_of(trouble)).await;
                return;
            }
        };
        self.hears();
        let holds = greeted.holds;
        self.is_lost = !holds.is_here;
        let is_broken = self.machine.state() == Some(State::NeedsAttention(Reason::Damaged));
        let event = judge(
            &hello,
            &holds,
            self.broken.filter(|_| is_broken && !was_asked),
        );
        let known = holds.last_known();
        let main = holds.follows.map(|follows| follows.main);
        let there = main.and_then(|main| {
            let client = client(self.server.around(), &main).ok()?;
            Some((client, main, holds.joined?))
        });
        let Some((client, main, joined)) = there else {
            self.raise(Event::Silent).await;
            return;
        };
        if matches!(event, Event::Fits { .. }) {
            // Nobody waits for the disk before the log.
            self.named = Some((joined.clone(), hello.name.clone()));
            self.is_behind = true;
        }
        if matches!(event, Event::Fits { .. }) && hello.replaced > holds.standing.replaced {
            let (higher, joined) = (hello.replaced, joined.clone());
            let taken = self.server.run(move |commands| {
                let taken = commands.machine().takes_the_count(&joined, higher);
                taken.map_err(kanz_commands::problem)
            });
            if let Err(problem) = taken.await {
                self.raise(of_here(&problem)).await;
                return;
            }
        }
        self.kanz = Some(hello.kanz.clone());
        self.there = Some(There {
            client,
            main,
            name: holds.standing.name,
            joined,
            hello,
            said: self.heard,
            path: greeted.path,
            last: holds.last,
            known,
        });
        self.raise(event).await;
    }

    fn open_the_log(&mut self) {
        let Some(there) = &self.there else { return };
        let (client, says) = (there.client.clone(), there.says());
        let (last, known) = (there.last.clone(), there.known.clone());
        self.doing = Doing::Opening(Box::pin(async move {
            client.log(&says, last.as_ref(), known.as_ref()).await
        }));
    }

    /// Nothing when it was started.
    fn start_the_download(&mut self) -> Option<Event> {
        let Some(there) = &self.there else {
            return Some(Event::Silent);
        };
        // A disk that damages every file it gets would have the main server make one after the other.
        let slept = self.server.clock().slept();
        let is_new = |came: Moment| came.ago(slept) < AGAIN;
        self.was_unable |= self.is_lost && self.came_again.is_some_and(is_new);
        if self.was_unable {
            return Some(Event::Unable);
        }
        if there.hello.file > FILE_VERSION {
            return Some(Event::Unfit(Unfit::OtherFormat(Side::Here)));
        }
        self.doing = Doing::Download(Box::pin(download(
            there.client.clone(),
            there.says(),
            there.path.clone(),
            Expected {
                budget: there.hello.budget.clone(),
                count: there.hello.replaced,
                had: there.last.iter().chain(&there.known).cloned().collect(),
            },
            self.alone.clone(),
        )));
        None
    }

    fn did_not_come(&mut self, failed: Failed) -> Event {
        match failed {
            // It was another history or no main server since hello. The next hello says how it is now.
            Failed::Trouble(Trouble::Replaced) if !self.was_refused => {
                self.was_refused = true;
                Event::Silent
            }
            Failed::Trouble(trouble) => event_of(trouble),
            Failed::Damaged => self.broke(),
            Failed::Full => Event::Full(Side::Here),
            Failed::Here { problem, was_asked } => {
                self.was_unable = was_asked;
                of_here(&problem)
            }
        }
    }

    /// Puts the budget that came in its place, and opens the log after it.
    async fn replace(&mut self, coming: Coming) {
        self.doing = Doing::Nothing;
        let Some(there) = &self.there else {
            self.raise(Event::Silent).await;
            return;
        };
        let by = Put {
            main: there.main.clone(),
            joined: Some(there.joined.clone()),
            count: there.hello.replaced,
            keeps_the_queue: false,
            compared: None,
            did: "Got the whole budget from the main server again".to_owned(),
        };
        let replaced = self
            .server
            .replace(move |commands| put(commands, &coming, &by))
            .await;
        match replaced.and_then(|replaced| replaced) {
            Ok(_) => {
                if self.is_lost {
                    self.came_again = Some(self.moment());
                }
                self.is_replaced().await;
            }
            // This machine follows another one by now.
            Err(problem) if problem.code == Code::Stale => self.begin_anew().await,
            Err(problem) => {
                let event = of_here(&problem);
                self.was_unable = event == Event::Unable;
                self.raise(event).await;
            }
        }
    }

    /// The budget that came is served, and has a join of its own.
    async fn is_replaced(&mut self) {
        let holds = self.server.run(Commands::holds).await;
        let (Ok(holds), Some(there)) = (holds, &mut self.there) else {
            // It could not be opened yet, or not even be put in its place. The server goes on with it.
            self.let_go();
            (self.is_unknown, self.machine) = (true, Machine::main());
            return;
        };
        there.known = holds.last_known();
        there.last = holds.last;
        there.joined = holds.joined.clone().unwrap_or_default();
        self.joined = holds.joined;
        (self.is_fresh, self.is_lost) = (true, false);
        self.told = None;
        self.open_the_log();
    }

    /// What came from the main server does not add up. It is as it is for as long as the main server has
    /// nothing else.
    fn broke(&mut self) -> Event {
        let there = self.there.as_ref();
        self.broken = there.map(|there| (there.hello.version, there.hello.replaced));
        Event::Broken
    }

    /// The main server said something in its log.
    async fn heard(&mut self, heard: Heard) {
        self.hears();
        if heard.is_whole {
            self.empty = 0;
        }
        let mut changes = Vec::new();
        let mut is_damaged = false;
        for one in heard.said {
            match one {
                Said::Change(logged) => changes.push(*logged),
                Said::Damaged => is_damaged = true,
            }
        }
        if !changes.is_empty() {
            match self.write(changes).await {
                Ok(()) => {}
                Err(Stop::Another) => {
                    self.begin_anew().await;
                    return;
                }
                Err(Stop::Event(event)) => {
                    self.raise(event).await;
                    return;
                }
            }
        }
        if is_damaged {
            let event = self.broke();
            self.raise(event).await;
        }
    }

    /// Writes what the log brought.
    async fn write(&mut self, changes: Vec<Logged>) -> Result<(), Stop> {
        let there = self.there.as_ref();
        let Some(joined) = there.map(|there| there.joined.clone()) else {
            return Err(Stop::Another);
        };
        let is_synced = self.machine.state() == Some(State::Connected) && self.has_all();
        let last = changes.last().map(|last| Last {
            version: last.version,
            stamp: last.stamp.clone(),
        });
        let keys: Vec<_> = changes.iter().filter_map(|one| one.key.clone()).collect();
        self.is_behind = true;
        let written = self.server.run(move |commands| {
            let at = commands.clock().now().at;
            Ok(commands.accept(&joined, &changes, is_synced.then_some(at)))
        });
        let has_let_go = match written.await {
            Ok(Ok(has_let_go)) => has_let_go,
            Ok(Err(StoreError::NotFollowed)) => return Err(Stop::Another),
            Ok(Err(error)) if error.is_full() => {
                return Err(Stop::Event(Event::Full(Side::Here)));
            }
            Ok(Err(error)) if error.is_damage() || matches!(error, StoreError::NotNext { .. }) => {
                let look = move |commands: &Commands| Ok(commands.is_to_blame_for(&error));
                self.is_lost = self.server.run(look).await.unwrap_or(true);
                // The file was downloaded a moment ago, and another one would be no better. That is so
                // only while the file is what came.
                return Err(Stop::Event(if self.is_fresh && !self.is_lost {
                    self.broke()
                } else {
                    Event::Gap
                }));
            }
            Ok(Err(_)) | Err(_) => return Err(Stop::Event(Event::Unable)),
        };
        self.is_fresh = false;
        if let Some(there) = &mut self.there {
            there.last = last;
        }
        self.brought(&keys);
        self.raise(Event::Record).await;
        if has_let_go {
            // What waited for a change that came is in the queue again (R29).
            self.was_settled(Event::Mine).await;
        }
        if is_synced {
            // The version in it is another one.
            self.told = None;
        } else {
            self.look_whether_done().await;
        }
        Ok(())
    }

    /// Whether the budget here has what hello named.
    fn has_all(&self) -> bool {
        let there = self.there.as_ref();
        there.is_some_and(|there| there.version_here() >= there.hello.version)
    }

    /// Whether the log is open, and the budget here has what hello named and all that was heard since. A
    /// change can go then. Before that the main server would call it `stale`, since it has more (R26).
    pub(crate) fn is_open(&self) -> bool {
        let has_heard_all = match &self.doing {
            Doing::Log(log) => !log.has_more(),
            _ => false,
        };
        has_heard_all && self.cut.is_none() && self.has_all()
    }

    /// Says hello again when the log is open, as after a cut.
    pub(crate) fn greet_again(&mut self, wait: Duration) {
        if matches!(self.doing, Doing::Log(_) | Doing::Opening(_)) {
            self.greet_after_a_cut(wait);
        }
    }

    /// A copy that was not connected is so once nothing of its queue waits. [`Self::send_next`] sees to
    /// that.
    async fn look_whether_done(&mut self) {
        if self.has_all() {
            self.broken = None;
            if self.machine.state() == Some(State::Connected) {
                self.is_done().await;
            }
        }
    }

    /// It has everything, and so has the main server.
    pub(crate) async fn is_done(&mut self) {
        self.raise(Event::Done).await;
        self.was_synced().await;
        self.told = None;
    }

    /// Notes that this machine had everything when the main server was last heard.
    async fn was_synced(&mut self) {
        let Some(joined) = self.joined.clone() else {
            return;
        };
        let ago = self.heard.ago(self.server.clock().slept());
        let ago = i64::try_from(ago.as_secs()).unwrap_or(0);
        let noted = self.server.run(move |commands| {
            let at = commands.clock().now().at - ago;
            let machine = commands.machine();
            machine.is_synced_at(&joined, at);
            machine.catch_up().map_err(kanz_commands::problem)
        });
        // It is only for the eye. A disk that is full is noticed by what comes next.
        let _ = noted.await;
    }

    async fn disconnect(&mut self, input: DisconnectMainInput) -> Result<Did, Problem> {
        let DisconnectMainInput { even_if_queued } = input;
        self.server
            .run(move |commands| may_leave(commands, even_if_queued))
            .await?;
        if !self.server.is_offline() {
            let leave = move |commands: &Commands| leave(commands, even_if_queued);
            return self.server.run(leave).await;
        }
        // What waits is made on `kanz.db`, and that is served then. Nobody may change the `offline.db`
        // meanwhile.
        self.server
            .replace(move |commands| (leave(&commands, even_if_queued), Ok(commands)))
            .await?
    }

    /// Makes this machine a copy of a main server. Nothing is changed when it is refused.
    async fn connect(&mut self, input: ConnectMainInput) -> Result<Did, Problem> {
        if matches!(self.doing, Doing::Download(_)) {
            // It would take the room of the one that is about to come. It begins again when this is
            // refused.
            self.doing = Doing::Nothing;
        }
        let file = input.file;
        let (address, main) = self.server.run(move |_| device::read(&file)).await?;
        let client = Client::new(self.server.around(), address, main.token.clone());
        let did = format!("Connected to the main server at {}", main.address);
        let done = |kept: Kept| {
            let more = match kept.only_here {
                0 => String::new(),
                1 => " 1 change that only this computer had is under Conflicts.".to_owned(),
                many => format!(" {many} changes that only this computer had are under Conflicts."),
            };
            Did {
                did: format!("{did}. This computer has a copy of its budget.{more}"),
                kept,
            }
        };
        for _ in 0..TIMES {
            let (holds, contents, path, has_room) = self.server.run(what_is_here).await?;
            if !has_room {
                return Err(join::full_here());
            }
            let (last, known) = (holds.last.as_ref(), holds.last_known());
            let mut asks = says(&holds);
            if join::is_a_main_server(&holds) {
                // A higher count would stop the other one, before anybody chose between the two.
                asks.budget = None;
            }
            let hello = client.hello(&asks, last, known.as_ref()).await;
            let mut hello = hello.map_err(join::no_hello)?;
            let mut way = compare(&hello, &holds, &contents, input.replace)?;
            let is_the_same = holds.standing.budget.as_deref() == Some(&*hello.budget);
            if is_the_same && join::count(&holds) > hello.replaced {
                // The other one stays, so it goes above the count here.
                asks = crate::client::Says {
                    joins: true,
                    ..says(&holds)
                };
                let above = client.hello(&asks, last, known.as_ref()).await;
                hello = above.map_err(join::no_hello)?;
                way = compare(&hello, &holds, &contents, input.replace)?;
            }
            let of_another = match way {
                Way::Stays => {
                    let follows = Follows {
                        main: main.clone(),
                        last: holds.last,
                    };
                    let (count, did) = (hello.replaced, did.clone());
                    let follow =
                        move |commands: &Commands| commands.follow_main(&follows, count, &did);
                    if self.server.run(follow).await? {
                        return Ok(done(Kept::default()));
                    }
                    // Somebody made a change since hello. It is compared again.
                    continue;
                }
                Way::Download { of_another } => of_another,
            };
            let asks = crate::client::Says {
                budget: Some((hello.budget.clone(), hello.replaced)),
                name: None,
                joins: false,
            };
            let had = holds.last.iter().chain(&known).cloned();
            let expected = Expected {
                budget: hello.budget,
                count: hello.replaced,
                had: had.filter(|_| !of_another).collect(),
            };
            let coming = download(client, asks, path, expected, self.alone.clone()).await;
            let coming = coming.map_err(join::not_come)?;
            let by = Put {
                main,
                joined: holds.joined,
                count: hello.replaced,
                keeps_the_queue: of_another,
                // Whoever said that it may be replaced said so of all that is in it: it is kept with
                // what was written meanwhile. In the same budget that is a conflict.
                compared: (!input.replace && !is_the_same).then_some(holds.last),
                did: did.clone(),
            };
            let kept = self
                .server
                .replace(move |commands| put(commands, &coming, &by))
                .await??;
            self.is_fresh = true;
            return Ok(done(kept));
        }
        Err(changed())
    }
}

/// Refuses to leave the main server where that is of no use, or would surprise somebody.
fn may_leave(commands: &Commands, even_if_queued: bool) -> Result<(), Problem> {
    let holds = commands.holds()?;
    if holds.follows.is_none() {
        return Err(Problem::refused(
            "This computer follows no main server, so there is nothing to disconnect.",
        ));
    }
    if !holds.is_here {
        let lost = commands.lost()?.map(|lost| format!(" {}", lost.says()));
        let next = "Disconnect once the budget is here.";
        return Err(Problem::new(
            Code::NoBudget,
            "The budget is not on this computer yet, so it cannot go on by itself.",
        )
        .next(format!("{next}{}", lost.unwrap_or_default())));
    }
    let waiting = commands.waiting()?.len();
    if waiting > 0 && !even_if_queued {
        return Err(join::still_queued(waiting));
    }
    Ok(())
}

/// Leaves the main server. What waits is made here.
fn leave(commands: &Commands, even_if_queued: bool) -> Result<Did, Problem> {
    may_leave(commands, even_if_queued)?;
    let did = "Disconnected from the main server";
    commands.leave_main(did)?;
    Ok(Did {
        did: format!("{did}. This computer goes on by itself."),
        kept: Kept::default(),
    })
}

/// What a machine has that is about to join, with room for a little more or without.
fn what_is_here(commands: &Commands) -> Result<(Holds, Contents, PathBuf, bool), Problem> {
    let holds = commands.holds()?;
    let contents = match holds.is_here {
        true => commands.contents()?,
        // What waits is in `queue.db`, and is there all the same.
        false => Contents {
            waiting: (commands.machine().how_many_wait()).map_err(kanz_commands::problem)?,
            ..Contents::default()
        },
    };
    let path = commands.path().to_owned();
    let has_room = path
        .parent()
        .is_none_or(|folder| has_room(folder, ROOM).unwrap_or(true));
    Ok((holds, contents, path, has_room))
}

/// Ends once the server is told to stop.
pub(crate) async fn is_true(stopped: &mut watch::Receiver<bool>) {
    let _ = stopped.wait_for(|stopped| *stopped).await;
}

/// Waits for what it is doing. It can be given up and waited for again.
async fn came(doing: &mut Doing, next_try: Option<Instant>) -> Came {
    match doing {
        Doing::Nothing => match next_try {
            Some(at) => {
                sleep_until(at).await;
                Came::Try
            }
            None => pending().await,
        },
        Doing::Hello(hello) => Came::Greeted(hello.await),
        Doing::Download(coming) => Came::Downloaded(coming.await),
        Doing::Opening(log) => Came::Opened(log.await),
        Doing::Log(log) => Came::Said(log.next().await),
    }
}

#[cfg(test)]
mod tests {
    use kanz_store::Standing;

    use super::*;

    fn hello() -> Hello {
        serde_json::from_value(serde_json::json!({
            "budget": "one", "name": "main", "replaced": 2, "current": true, "known": true,
            "version": 852, "format": DATA_FORMAT, "file": FILE_VERSION, "kanz": "0.3.0",
            "at": 1_797_325_920, "today": "2026-12-15",
        }))
        .unwrap()
    }

    fn holds() -> Holds {
        Holds {
            standing: Standing {
                name: "laptop".into(),
                budget: Some("one".into()),
                history: "h".into(),
                replaced: 2,
                seen: 2,
                heard: 2,
                is_copy: true,
            },
            follows: None,
            is_here: true,
            is_started: true,
            last: None,
            synced_at: None,
            joined: Some("this join".into()),
        }
    }

    /// Step 4: what hello says decides, and each has its own reason.
    #[test]
    fn hello_fits_or_says_why_not() {
        let fits = Event::Fits { is_here: true };
        assert_eq!(judge(&hello(), &holds(), None), fits);
        let with = |change: fn(&mut Hello)| {
            let mut hello = hello();
            change(&mut hello);
            judge(&hello, &holds(), None)
        };
        let unfit = Event::Unfit;
        assert_eq!(
            with(|hello| hello.budget = "two".into()),
            unfit(Unfit::OtherBudget)
        );
        let of_here = unfit(Unfit::OtherFormat(Side::Here));
        assert_eq!(with(|hello| hello.format += 1), of_here);
        let of_there = unfit(Unfit::OtherFormat(Side::There));
        assert_eq!(with(|hello| hello.format -= 1), of_there);
        let replaced = unfit(Unfit::Replaced);
        assert_eq!(with(|hello| hello.current = false), replaced);
        assert_eq!(with(|hello| hello.known = false), replaced);
        // R41: this one has heard of a newer main server. R42: a newer one that has all of the history
        // here is followed.
        assert_eq!(with(|hello| hello.replaced = 1), replaced);
        assert_eq!(with(|hello| hello.replaced = 3), fits);

        // No budget was replaced that often. The count of another one says nothing here.
        assert_eq!(with(|hello| hello.replaced = 1002), fits);
        assert_eq!(with(|hello| hello.replaced = 1003), Event::Silent);
        assert_eq!(with(|hello| hello.replaced = i64::MAX), Event::Silent);

        // The version of the file counts only when that file has to be opened here.
        assert_eq!(with(|hello| hello.file += 1), fits);
        let lost = Holds {
            is_here: false,
            ..holds()
        };
        let mut newer = hello();
        assert_eq!(judge(&newer, &lost, None), Event::Fits { is_here: false });
        newer.file += 1;
        assert_eq!(judge(&newer, &lost, None), of_here);
    }

    /// Nothing is downloaded again and again from a main server that has nothing else by now.
    #[test]
    fn what_did_not_add_up_is_not_asked_for_again() {
        let hello = hello();
        assert_eq!(judge(&hello, &holds(), Some((852, 2))), Event::Broken);
        for other in [(851, 2), (852, 1)] {
            let event = judge(&hello, &holds(), Some(other));
            assert_eq!(event, Event::Fits { is_here: true }, "{other:?}");
        }
    }

    /// A server that is asked for nothing.
    #[derive(Clone)]
    struct Nobody(std::sync::Arc<kanz_commands::Clock>);

    impl Server for Nobody {
        async fn run<T: Send + 'static>(
            &self,
            _: impl FnOnce(&Commands) -> Result<T, Problem> + Send + 'static,
        ) -> Result<T, Problem> {
            unreachable!()
        }

        async fn run_as_served<T: Send + 'static>(
            &self,
            _: impl FnOnce(&Commands) -> Result<T, Problem> + Send + 'static,
        ) -> Result<(T, String), Problem> {
            unreachable!()
        }

        async fn replace<T: Send + 'static>(
            &self,
            _: impl FnOnce(Commands) -> (T, Result<Commands, Box<kanz_commands::Unopened>>)
            + Send
            + 'static,
        ) -> Result<T, Problem> {
            unreachable!()
        }

        async fn go_offline(&self) -> Result<bool, Problem> {
            unreachable!()
        }

        async fn show_what_waits(&self) -> Result<bool, Problem> {
            unreachable!()
        }

        async fn come_back(&self) -> Result<(), Problem> {
            unreachable!()
        }

        fn is_offline(&self) -> bool {
            false
        }

        fn serves(&self, _: &str) -> bool {
            true
        }

        fn clock(&self) -> &kanz_commands::Clock {
            &self.0
        }

        fn around(&self) -> Arc<dyn Around> {
            crate::computer()
        }

        fn tell(&self, _: &SyncView) {}

        fn changed_its_role(&self) {}
    }

    /// One that hello fits.
    fn follower() -> Follower<Nobody> {
        let clock = kanz_commands::Clock::fixed(jiff::tz::TimeZone::UTC, 1_797_325_920);
        let (seen, _) = watch::channel(Seen::default());
        let (_, stopped) = watch::channel(false);
        let mut follower = Follower::new(Nobody(clock.into()), true, seen, stopped);
        let main = MainServer {
            address: "http://127.0.0.1:1".into(),
            token: "token".into(),
        };
        follower.there = Some(There {
            client: client(crate::computer(), &main).unwrap(),
            main,
            name: "laptop".into(),
            joined: "this join".into(),
            hello: hello(),
            said: follower.heard,
            path: "kanz.db".into(),
            last: None,
            known: None,
        });
        follower
    }

    /// The main server makes the whole file for each one that asks. This machine asks for another one
    /// only when somebody says that it can take it now.
    #[test]
    fn a_budget_that_came_for_nothing_is_not_asked_for_again() {
        let mut follower = follower();
        let failed = |was_asked| Failed::Here {
            problem: Problem::new(Code::Internal, "It cannot be written."),
            was_asked,
        };
        assert_eq!(follower.did_not_come(failed(true)), Event::Unable);
        assert_eq!(follower.start_the_download(), Some(Event::Unable));
        assert!(matches!(follower.doing, Doing::Nothing));
        // It could not even begin, and costs nobody anything.
        assert_eq!(follower.did_not_come(failed(false)), Event::Unable);
        assert_eq!(follower.start_the_download(), None);
        assert!(matches!(follower.doing, Doing::Download(_)));
    }

    /// The same for a disk that damages each one that came. One a day is no trouble to anybody.
    #[test]
    fn a_budget_that_is_lost_again_within_a_day_is_not_asked_for() {
        let mut follower = follower();
        follower.is_lost = true;
        assert_eq!(follower.start_the_download(), None);
        follower.came_again = Some(follower.moment());
        assert_eq!(follower.start_the_download(), Some(Event::Unable));
        // It stays so, whatever hello says next, until somebody asks.
        follower.came_again = None;
        assert_eq!(follower.start_the_download(), Some(Event::Unable));

        follower.was_unable = false;
        follower.came_again = Some(follower.moment());
        follower.server.0.sleep(24 * 3600 - 60);
        assert_eq!(follower.start_the_download(), Some(Event::Unable));
        follower.was_unable = false;
        follower.server.0.sleep(120);
        assert_eq!(follower.start_the_download(), None);

        // A log that does not fit is no fault of the disk.
        follower.came_again = Some(follower.moment());
        follower.is_lost = false;
        assert_eq!(follower.start_the_download(), None);
    }

    #[test]
    fn a_computer_that_slept_is_noticed_and_one_that_was_busy_is_not() {
        let seconds = Duration::from_secs;
        assert!(has_slept(seconds(5), seconds(7)));
        assert!(!has_slept(
            seconds(5),
            seconds(5) + Duration::from_millis(3)
        ));
        assert!(!has_slept(seconds(5), Duration::from_millis(4999)));
    }

    #[test]
    fn how_long_ago_something_was_has_the_sleep_in_it() {
        let hours = |hours: u64| Duration::from_secs(hours * 3600);
        let heard = Moment {
            at: Instant::now(),
            slept: hours(2),
        };
        assert!(heard.ago(hours(2)) < hours(1));
        assert!(heard.ago(hours(11)) >= hours(9));
        assert!(heard.ago(hours(1)) < hours(1), "it never goes back");
    }
}
