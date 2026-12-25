//! The one task that has to do with the main server. It says hello, gets the file, reads the log,
//! joins and leaves, one after the other. So none of them has to look out for another one.
//!
//! What comes next is decided by [`Machine`]. This raises the events, and does what comes of them.

use std::collections::VecDeque;
use std::future::{Future, pending};
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use kanz_commands::sync::{ConnectMainInput, SyncView};
use kanz_commands::{Commands, Contents, DATA_FORMAT, Hello, Holds, ROOM};
use kanz_ops::{Code, Problem};
use kanz_store::{FILE_VERSION, Follows, Last, Logged, MainServer, has_room};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until, timeout};

use crate::client::{Client, Log, SILENCE, Trouble};
use crate::download::{Alone, Coming, Expected, Failed, Put, changed, download, put};
use crate::events::Said;
use crate::join::{self, Way, compare, count, says};
use crate::states::{Do, Event, Machine, Reason, Side, State, Unfit};
use crate::view::{Shown, view};
use crate::{Server, device};

/// How long after a short cut it says hello again when nobody answered.
const SOON: Duration = Duration::from_millis(250);
/// How often it looks whether the computer slept.
const LOOK: Duration = Duration::from_secs(2);
/// A budget that is changed all the time while it joins.
const TIMES: usize = 3;
/// How many logs may end one after the other before they said anything, and count as a short cut. A
/// main server that is started again twice does that. One that always does it is not there.
const EMPTY: usize = 3;

/// What was done, for the one who asked.
#[derive(Debug)]
pub(crate) struct Did {
    pub(crate) did: String,
    /// Where the budget is that was here.
    pub(crate) kept: Option<PathBuf>,
}

/// What somebody asks of the task.
pub(crate) enum Order {
    /// Try now. It is answered once that is over.
    Now(oneshot::Sender<()>),
    /// Something changed about this machine that the task did not do.
    Look,
    Connect(ConnectMainInput, oneshot::Sender<Result<Did, Problem>>),
    Disconnect(oneshot::Sender<Result<Did, Problem>>),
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

type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;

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
    Said(Result<Vec<Said>, Trouble>),
}

/// The main server that hello fits.
struct There {
    client: Client,
    main: MainServer,
    hello: Hello,
    /// The budget file of this machine.
    path: PathBuf,
    /// The last version here.
    last: Option<Last>,
}

impl There {
    fn version_here(&self) -> u64 {
        self.last.as_ref().map_or(0, |last| last.version)
    }

    fn says(&self) -> crate::client::Says {
        crate::client::Says {
            budget: Some((self.hello.budget.clone(), self.hello.replaced)),
        }
    }
}

pub(crate) struct Follower<S> {
    server: S,
    machine: Machine,
    /// The moment that the times of the machine are counted from.
    began: Instant,
    doing: Doing,
    there: Option<There>,
    /// When the main server was last heard.
    heard: Instant,
    /// Whether hello is said after a short cut: the state is what it was, for as long as nobody is
    /// silent for too long.
    is_cut: bool,
    /// How many logs were opened since one of them said anything.
    empty: usize,
    /// Whether somebody asked for the try that is under way.
    was_asked: bool,
    /// Whether the main server was asked at all.
    was_tried: bool,
    /// Whether the first try is over. Until then nobody knows how it is.
    is_known: bool,
    /// Whether nothing of the log was written since the file was downloaded.
    is_fresh: bool,
    /// The version and the count of the main server when what came from it did not add up.
    broken: Option<(u64, i64)>,
    alone: Alone,
    seen: watch::Sender<Seen>,
    waiting: Vec<oneshot::Sender<()>>,
    /// What was told last.
    told: Option<SyncView>,
    /// How long the computer has slept since it was started.
    slept: Duration,
    stopped: watch::Receiver<bool>,
}

/// How long the computer has slept since it was started: the clock that goes on meanwhile against the one
/// that stands still.
fn slept() -> Duration {
    use rustix::time::{ClockId, clock_gettime};
    let read = |clock| {
        let time = clock_gettime(clock);
        let part = |part: i64| u64::try_from(part).unwrap_or(0);
        Duration::from_secs(part(time.tv_sec)) + Duration::from_nanos(part(time.tv_nsec))
    };
    let stood_still = read(ClockId::Monotonic);
    read(ClockId::Boottime).saturating_sub(stood_still)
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

const fn event_of(trouble: Trouble) -> Event {
    match trouble {
        Trouble::Unauthorized => Event::Unauthorized,
        Trouble::Full => Event::Full(Side::There),
        Trouble::Silent => Event::Silent,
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
    let hello = async {
        let main = &holds.follows.as_ref().ok_or(Trouble::Silent)?.main;
        client(main)?
            .hello(&says(&holds), holds.last.as_ref())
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
fn client(main: &MainServer) -> Result<Client, Trouble> {
    let address = crate::Address::read(&main.address).ok_or(Trouble::Silent)?;
    Ok(Client::new(address, main.token.clone()))
}

impl<S: Server> Follower<S> {
    pub(crate) fn new(
        server: S,
        seen: watch::Sender<Seen>,
        stopped: watch::Receiver<bool>,
    ) -> Self {
        let now = Instant::now();
        Self {
            server,
            machine: Machine::main(),
            began: now,
            doing: Doing::Nothing,
            there: None,
            heard: now,
            is_cut: false,
            empty: 0,
            was_asked: false,
            was_tried: false,
            is_known: false,
            is_fresh: false,
            broken: None,
            alone: Alone::default(),
            seen,
            waiting: Vec::new(),
            told: None,
            slept: slept(),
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
            self.show().await;
            let is_copy = self.machine.state().is_some();
            debug_assert!(
                self.goes_on(),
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
                _ = look.tick(), if is_copy => self.look().await,
                came = came(&mut self.doing, self.machine.next_try().map(|at| self.began + at)) => {
                    self.on(came).await;
                }
            }
        }
        if self.machine.state() == Some(State::Connected) {
            self.was_synced().await;
        }
    }

    /// Whether something is waited for, on a copy that nobody has to give a new token.
    fn goes_on(&self) -> bool {
        match self.machine.state() {
            None | Some(State::NeedsAttention(Reason::Revoked)) => true,
            Some(_) => !matches!(self.doing, Doing::Nothing) || self.machine.next_try().is_some(),
        }
    }

    /// Finds out whether this machine is a copy.
    async fn begin(&mut self) {
        loop {
            let is_copy = self.server.run(|commands| Ok(commands.is_copy())).await;
            match is_copy {
                Ok(true) => self.machine = Machine::copy(self.now()),
                Ok(false) => self.machine = Machine::main(),
                // The budget cannot be opened. The server tries it again.
                Err(_) => {
                    let mut stopped = self.stopped.clone();
                    tokio::select! {
                        () = is_true(&mut stopped) => return,
                        () = sleep(LOOK) => continue,
                    }
                }
            }
            return;
        }
    }

    /// Tells everyone what has changed.
    async fn show(&mut self) {
        let shown = Shown {
            state: self.machine.state(),
            downloads: matches!(self.doing, Doing::Download(_)),
            kanz: self.there.as_ref().map(|there| there.hello.kanz.clone()),
        };
        let is_copy = self.machine.state().is_some();
        let is_trying = is_copy && (self.machine.is_trying() || self.is_cut || !self.was_tried);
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
        let view = self.server.run(move |commands| {
            let view = view(commands, &shown)?;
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
        let now = slept();
        let woke = has_slept(self.slept, now);
        self.slept = now;
        if !woke {
            return;
        }
        if matches!(self.doing, Doing::Log(_) | Doing::Opening(_)) {
            self.heard = Instant::now();
            self.greet_after_a_cut(Duration::ZERO);
        } else {
            self.raise(Event::Try { asked: true }).await;
        }
    }

    async fn order(&mut self, order: Order) {
        match order {
            Order::Now(answer) => {
                self.raise(Event::Try { asked: true }).await;
                self.waiting.push(answer);
            }
            Order::Look => self.told = None,
            Order::Connect(input, answer) => {
                let mut stopped = self.stopped.clone();
                let answered = tokio::select! {
                    biased;
                    () = is_true(&mut stopped) => return,
                    answered = self.connect(input) => answered,
                };
                if answered.is_ok() {
                    self.server.changed_its_role();
                    // Nobody looked while this was a main server.
                    self.slept = slept();
                    self.empty = 0;
                    self.there = None;
                    self.broken = None;
                    self.told = None;
                    self.raise(Event::Connect).await;
                    self.show().await;
                }
                let _ = answer.send(answered);
            }
            Order::Disconnect(answer) => {
                let answered = self.disconnect().await;
                if answered.is_ok() {
                    self.server.changed_its_role();
                    self.there = None;
                    self.broken = None;
                    self.told = None;
                    self.raise(Event::Disconnect).await;
                    self.show().await;
                }
                let _ = answer.send(answered);
            }
        }
    }

    /// What came of what it was doing.
    async fn on(&mut self, came: Came) {
        match came {
            Came::Try => self.raise(Event::Try { asked: false }).await,
            Came::Greeted(greeted) => self.greeted(greeted).await,
            Came::Opened(Ok(log)) => {
                self.heard = Instant::now();
                self.is_cut = false;
                self.doing = Doing::Log(Box::new(log));
                self.empty += 1;
                self.look_whether_done().await;
            }
            Came::Opened(Err(trouble)) => self.raise(event_of(trouble)).await,
            Came::Downloaded(Ok(coming)) => self.replace(coming).await,
            Came::Downloaded(Err(failed)) => {
                let event = match failed {
                    Failed::Trouble(trouble) => event_of(trouble),
                    Failed::Damaged => self.broke(),
                    Failed::Full => Event::Full(Side::Here),
                    Failed::Here(_) => Event::Silent,
                };
                self.raise(event).await;
            }
            Came::Said(Ok(all)) => self.heard(all).await,
            Came::Said(Err(_)) => {
                if self.empty <= EMPTY && self.heard.elapsed() < SILENCE {
                    let wait = match self.empty {
                        0 => Duration::ZERO,
                        _ => SOON,
                    };
                    self.greet_after_a_cut(wait);
                } else {
                    self.raise(Event::Silent).await;
                }
            }
        }
    }

    /// Has the machine decide, and does what comes of it.
    async fn raise(&mut self, event: Event) {
        let mut events = VecDeque::from([event]);
        while let Some(event) = events.pop_front() {
            if let Event::Try { asked } = event {
                self.was_asked |= asked;
            }
            let before = self.machine.state();
            let all = self.machine.on(event, self.now());
            // What is known of another main server says nothing about when this one was heard.
            let is_another = matches!(event, Event::Connect | Event::Disconnect);
            if before == Some(State::Connected) && self.machine.state() != before && !is_another {
                self.was_synced().await;
            }
            for one in all {
                match one {
                    Do::Close => {
                        self.doing = Doing::Nothing;
                        self.is_cut = false;
                    }
                    Do::Hello => {
                        self.doing = Doing::Hello(Box::pin(greet(
                            self.server.clone(),
                            Duration::ZERO,
                            SILENCE,
                        )));
                    }
                    Do::Follow => self.open_the_log(),
                    Do::Download => events.extend(self.start_the_download()),
                }
            }
        }
    }

    /// Hello after a connection that was good a moment ago. The main server may only have started again.
    fn greet_after_a_cut(&mut self, wait: Duration) {
        self.is_cut = true;
        let left = SILENCE.saturating_sub(self.heard.elapsed() + wait);
        self.doing = Doing::Hello(Box::pin(greet(self.server.clone(), wait, left)));
    }

    async fn greeted(&mut self, greeted: Result<Box<Greeted>, Problem>) {
        self.doing = Doing::Nothing;
        self.was_tried = true;
        let was_asked = std::mem::take(&mut self.was_asked);
        let Ok(greeted) = greeted else {
            self.raise(Event::Silent).await;
            return;
        };
        let was_full =
            self.machine.state() == Some(State::NeedsAttention(Reason::DiskFull(Side::Here)));
        if was_full && !greeted.has_room {
            self.raise(Event::Full(Side::Here)).await;
            return;
        }
        let hello = match greeted.hello {
            Ok(hello) => hello,
            Err(Trouble::Silent) if self.is_cut && self.heard.elapsed() + SOON < SILENCE => {
                self.greet_after_a_cut(SOON);
                return;
            }
            Err(trouble) => {
                self.raise(event_of(trouble)).await;
                return;
            }
        };
        self.heard = Instant::now();
        let holds = greeted.holds;
        let is_broken = self.machine.state() == Some(State::NeedsAttention(Reason::Damaged));
        let event = judge(
            &hello,
            &holds,
            self.broken.filter(|_| is_broken && !was_asked),
        );
        let main = holds.follows.map(|follows| follows.main);
        let there = main.and_then(|main| Some((client(&main).ok()?, main)));
        let Some((client, main)) = there else {
            self.raise(Event::Silent).await;
            return;
        };
        if matches!(event, Event::Fits { .. }) && hello.replaced > holds.standing.replaced {
            let higher = hello.replaced;
            let taken = self.server.run(move |commands| {
                (commands.machine().takes_the_count(higher)).map_err(kanz_commands::problem)
            });
            if taken.await.is_err() {
                self.raise(Event::Silent).await;
                return;
            }
        }
        self.there = Some(There {
            client,
            main,
            hello,
            path: greeted.path,
            last: holds.last,
        });
        self.raise(event).await;
    }

    fn open_the_log(&mut self) {
        let Some(there) = &self.there else { return };
        let (client, says, last) = (there.client.clone(), there.says(), there.last.clone());
        self.doing = Doing::Opening(Box::pin(
            async move { client.log(&says, last.as_ref()).await },
        ));
    }

    /// Nothing when it was started.
    fn start_the_download(&mut self) -> Option<Event> {
        let Some(there) = &self.there else {
            return Some(Event::Silent);
        };
        if there.hello.file > FILE_VERSION {
            return Some(Event::Unfit(Unfit::OtherFormat(Side::Here)));
        }
        self.doing = Doing::Download(Box::pin(download(
            there.client.clone(),
            there.says(),
            there.path.clone(),
            Expected {
                budget: there.hello.budget.clone(),
                last: there.last.clone(),
            },
            self.alone.clone(),
        )));
        None
    }

    /// Puts the budget that came in its place, and opens the log after it.
    async fn replace(&mut self, coming: Coming) {
        self.doing = Doing::Nothing;
        let Some(there) = &mut self.there else {
            self.raise(Event::Silent).await;
            return;
        };
        let by = Put {
            main: there.main.clone(),
            count: there.hello.replaced,
            keeps_the_queue: false,
            compared: None,
            did: "Got the whole budget from the main server again".to_owned(),
        };
        let last = coming.last.clone();
        let replaced = self
            .server
            .replace(move |commands| put(commands, &coming, &by))
            .await;
        match replaced.and_then(|replaced| replaced) {
            Ok(_) => {
                there.last = last;
                self.is_fresh = true;
                self.told = None;
                self.open_the_log();
            }
            Err(problem) if problem.code == Code::DiskFull => {
                self.raise(Event::Full(Side::Here)).await;
            }
            Err(_) => self.raise(Event::Silent).await,
        }
    }

    /// What came from the main server does not add up. It is as it is for as long as the main server has
    /// nothing else.
    fn broke(&mut self) -> Event {
        let there = self.there.as_ref();
        self.broken = there.map(|there| (there.hello.version, there.hello.replaced));
        Event::Broken
    }

    /// The main server said something in its log.
    async fn heard(&mut self, all: Vec<Said>) {
        self.heard = Instant::now();
        self.empty = 0;
        let mut changes = Vec::new();
        let mut is_damaged = false;
        for one in all {
            match one {
                Said::Change(logged) => changes.push(*logged),
                Said::Damaged => is_damaged = true,
            }
        }
        if !changes.is_empty()
            && let Err(event) = self.write(changes).await
        {
            self.raise(event).await;
            return;
        }
        if is_damaged {
            let event = self.broke();
            self.raise(event).await;
        }
    }

    /// Writes what the log brought. An event when it could not.
    async fn write(&mut self, changes: Vec<Logged>) -> Result<(), Event> {
        let is_synced = self.machine.state() == Some(State::Connected) && self.has_all();
        let last = changes.last().map(|last| Last {
            version: last.version,
            stamp: last.stamp.clone(),
        });
        let written = self.server.run(move |commands| {
            let at = commands.clock().now().at;
            Ok(commands.accept(&changes, is_synced.then_some(at)))
        });
        match written.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) if error.is_full() => return Err(Event::Full(Side::Here)),
            Ok(Err(error))
                if error.is_damage() || matches!(error, kanz_store::StoreError::NotNext { .. }) =>
            {
                // The file was downloaded a moment ago, and another one would be no better.
                return Err(if self.is_fresh {
                    self.broke()
                } else {
                    Event::Gap
                });
            }
            Ok(Err(_)) | Err(_) => return Err(Event::Silent),
        }
        self.is_fresh = false;
        if let Some(there) = &mut self.there {
            there.last = last;
        }
        self.raise(Event::Record).await;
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

    async fn look_whether_done(&mut self) {
        if self.has_all() {
            self.broken = None;
            self.raise(Event::Done).await;
            self.was_synced().await;
            self.told = None;
        }
    }

    /// Notes that this machine had everything when the main server was last heard.
    async fn was_synced(&mut self) {
        let ago = i64::try_from(self.heard.elapsed().as_secs()).unwrap_or(0);
        let noted = self.server.run(move |commands| {
            let at = commands.clock().now().at - ago;
            (commands.machine().set_synced_at(at)).map_err(kanz_commands::problem)
        });
        // It is only for the eye. A disk that is full is noticed by what comes next.
        let _ = noted.await;
    }

    async fn disconnect(&mut self) -> Result<Did, Problem> {
        self.server
            .run(|commands| {
                let holds = commands.holds()?;
                if holds.follows.is_none() {
                    return Err(Problem::refused(
                        "This computer follows no main server, so there is nothing to disconnect.",
                    ));
                }
                if !holds.is_here {
                    return Err(Problem::new(
                        Code::NoBudget,
                        "The budget is not on this computer yet, so it cannot go on by itself.",
                    )
                    .next("Disconnect once the budget is here."));
                }
                let did = "Disconnected from the main server";
                commands.leave_main(did)?;
                Ok(Did {
                    did: format!("{did}. This computer goes on by itself."),
                    kept: None,
                })
            })
            .await
    }

    /// Makes this machine a copy of a main server. Nothing is changed when it is refused.
    async fn connect(&mut self, input: ConnectMainInput) -> Result<Did, Problem> {
        if matches!(self.doing, Doing::Download(_)) {
            // It would take the room of the one that is about to come. It begins again when this is
            // refused.
            self.doing = Doing::Nothing;
            self.machine = Machine::copy(self.now());
        }
        let file = input.file;
        let (address, main) = self.server.run(move |_| device::read(&file)).await?;
        let client = Client::new(address, main.token.clone());
        let did = format!("Connected to the main server at {}", main.address);
        let done = |kept| Did {
            did: format!("{did}. This computer has a copy of its budget."),
            kept,
        };
        for _ in 0..TIMES {
            let (holds, contents, path, has_room) = self.server.run(what_is_here).await?;
            if !has_room {
                return Err(join::full_here());
            }
            let hello = client.hello(&says(&holds), holds.last.as_ref()).await;
            let hello = hello.map_err(join::no_hello)?;
            let of_another = match compare(&hello, &holds, &contents, input.replace)? {
                Way::Stays => {
                    let follows = Follows {
                        main: main.clone(),
                        last: holds.last,
                    };
                    let (count, did) = (hello.replaced, did.clone());
                    let follow =
                        move |commands: &Commands| commands.follow_main(&follows, count, &did);
                    if self.server.run(follow).await? {
                        return Ok(done(None));
                    }
                    // Somebody made a change since hello. It is compared again.
                    continue;
                }
                Way::Download { of_another } => of_another,
            };
            let asks = crate::client::Says {
                budget: Some((hello.budget.clone(), hello.replaced)),
            };
            let expected = Expected {
                budget: hello.budget,
                last: holds.last.clone().filter(|_| !of_another),
            };
            let coming = download(client, asks, path, expected, self.alone.clone()).await;
            let coming = coming.map_err(join::not_come)?;
            let by = Put {
                main,
                count: hello.replaced,
                keeps_the_queue: of_another,
                // Whoever said that it may be replaced said so of all that is in it: it is kept with
                // what was written meanwhile.
                compared: (!input.replace).then_some(holds.last),
                did: did.clone(),
            };
            let kept = self
                .server
                .replace(move |commands| put(commands, &coming, &by))
                .await??;
            self.is_fresh = true;
            // Nobody misses a budget that was never started.
            return Ok(done(kept.filter(|_| holds.is_started || !holds.is_here)));
        }
        Err(changed())
    }
}

/// What a machine has that is about to join, with room for a little more or without.
fn what_is_here(commands: &Commands) -> Result<(Holds, Contents, PathBuf, bool), Problem> {
    let holds = commands.holds()?;
    let contents = match holds.is_here {
        true => commands.contents()?,
        false => Contents::default(),
    };
    let path = commands.path().to_owned();
    let has_room = path
        .parent()
        .is_none_or(|folder| has_room(folder, ROOM).unwrap_or(true));
    Ok((holds, contents, path, has_room))
}

/// Ends once the server is told to stop.
async fn is_true(stopped: &mut watch::Receiver<bool>) {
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
                is_copy: true,
            },
            follows: None,
            is_here: true,
            is_started: true,
            last: None,
            synced_at: None,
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

    #[test]
    fn a_computer_that_slept_is_noticed_and_one_that_was_busy_is_not() {
        let seconds = Duration::from_secs;
        assert!(has_slept(seconds(5), seconds(7)));
        assert!(!has_slept(
            seconds(5),
            seconds(5) + Duration::from_millis(3)
        ));
        assert!(!has_slept(seconds(5), Duration::from_millis(4999)));
        assert!(slept() <= slept() + Duration::from_millis(1));
    }
}
