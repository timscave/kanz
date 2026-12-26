//! What a copy does when something happens: a state, an event and the time give the next state and what
//! to do. The table is in `docs/architecture/sync.md`, "The states of a copy", and a test holds this
//! against it.
//!
//! There is no input or output here, no clock and no thread. **No arm of a `match` on a state or an
//! event may be `_`**: whoever adds one is asked everywhere what it means.
#![deny(
    clippy::wildcard_enum_match_arm,
    clippy::match_wildcard_for_single_variants
)]

use std::time::Duration;

/// Defines words that the table has, with a list of all of them.
macro_rules! words {
    ($(#[$about:meta])* $name:ident { $($(#[$one_about:meta])* $one:ident = $word:literal,)* }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($(#[$one_about])* $one),* }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$one),*];

            /// The word of the table.
            pub const fn word(self) -> &'static str {
                match self { $(Self::$one => $word),* }
            }
        }
    };
}

words! {
    /// A state without what belongs to it.
    Place {
        Connected = "connected",
        Syncing = "syncing",
        Offline = "offline",
        NeedsAttention = "needs_attention",
    }
}

words! {
    /// An event without what belongs to it.
    Kind {
        Try = "try",
        Fits = "fits",
        Unfit = "unfit",
        Unauthorized = "unauthorized",
        Silent = "silent",
        Record = "record",
        Gap = "gap",
        Broken = "broken",
        Write = "write",
        Saved = "saved",
        Refused = "refused",
        Stale = "stale",
        Fault = "fault",
        Full = "full",
        Unable = "unable",
        Able = "able",
        Empty = "empty",
        Done = "done",
        Mine = "mine",
        Theirs = "theirs",
        Connect = "connect",
        Disconnect = "disconnect",
    }
}

/// One of the two machines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Here,
    There,
}

/// Why a person has to look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    /// The main server does not take the token any more.
    Revoked,
    OtherBudget,
    /// The two have different data formats. Kanz is older on this side.
    OtherFormat(Side),
    /// The main server is another one, or has another history.
    Replaced,
    DiskFull(Side),
    /// The main server cannot read its history, or what came from it does not add up.
    Damaged,
    /// This machine cannot read or write its own files, and not for want of room.
    Unable,
}

/// How often it tries by itself once the first tries were of no use, and while a person has to look.
pub const SLOWEST: Duration = Duration::from_secs(30);

/// When it tries again after the first time, the second and so on.
const TRIES: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
];

impl Reason {
    /// Whether it may end without anybody doing something here.
    const fn tries_by_itself(self) -> bool {
        match self {
            // The main server would only say so again, and note each time that somebody tried.
            Self::Revoked => false,
            Self::OtherBudget
            | Self::OtherFormat(_)
            | Self::Replaced
            | Self::DiskFull(_)
            | Self::Damaged
            | Self::Unable => true,
        }
    }
}

/// The state of a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    /// It has everything the main server has, and hears of the next change at once.
    Connected,
    /// It is getting there.
    Syncing,
    /// The main server does not answer.
    Offline,
    NeedsAttention(Reason),
}

impl State {
    pub const fn place(self) -> Place {
        match self {
            Self::Connected => Place::Connected,
            Self::Syncing => Place::Syncing,
            Self::Offline => Place::Offline,
            Self::NeedsAttention(_) => Place::NeedsAttention,
        }
    }
}

/// Something that happened. When each of them is raised is in the table of `sync.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Event {
    Try {
        /// Not by the clock: somebody asked, or the computer woke up. The tries begin anew.
        asked: bool,
    },
    Fits {
        /// Whether there is a `kanz.db` that can be read.
        is_here: bool,
    },
    Unfit(Unfit),
    Unauthorized,
    Silent,
    Record,
    Gap,
    Broken,
    Write,
    Saved,
    Refused,
    Stale,
    Fault,
    Full(Side),
    Unable,
    Able,
    Empty,
    Done,
    Mine,
    Theirs,
    Connect,
    Disconnect,
}

/// What hello can say that keeps a copy from going on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unfit {
    OtherBudget,
    /// Kanz is older on this side.
    OtherFormat(Side),
    Replaced,
}

impl Event {
    pub const fn kind(self) -> Kind {
        match self {
            Self::Try { .. } => Kind::Try,
            Self::Fits { .. } => Kind::Fits,
            Self::Unfit(_) => Kind::Unfit,
            Self::Unauthorized => Kind::Unauthorized,
            Self::Silent => Kind::Silent,
            Self::Record => Kind::Record,
            Self::Gap => Kind::Gap,
            Self::Broken => Kind::Broken,
            Self::Write => Kind::Write,
            Self::Saved => Kind::Saved,
            Self::Refused => Kind::Refused,
            Self::Stale => Kind::Stale,
            Self::Fault => Kind::Fault,
            Self::Full(_) => Kind::Full,
            Self::Unable => Kind::Unable,
            Self::Able => Kind::Able,
            Self::Empty => Kind::Empty,
            Self::Done => Kind::Done,
            Self::Mine => Kind::Mine,
            Self::Theirs => Kind::Theirs,
            Self::Connect => Kind::Connect,
            Self::Disconnect => Kind::Disconnect,
        }
    }
}

/// What is to be done, in this order. It ends with another event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Do {
    /// Close what is open to the main server and give up what it was asked. An answer that comes later
    /// is not read.
    Close,
    /// Say hello: `fits`, `unfit`, `unauthorized`, `silent`, `full` or `unable`.
    Hello,
    /// Get the whole file and put it in its place (R4), then open the log after it.
    Download,
    /// Open the log after the last version here. Once that is the one hello named: `done`.
    Follow,
}

/// The states of this machine and the time of the next try. Times are counted from any one moment that
/// stays the same.
///
/// A copy settles no conflict until [#122](https://github.com/timscave/kanz/issues/122). So nothing raises
/// `mine` and `theirs` yet. They lead where the table says, and nothing is done for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    /// Nothing on a machine that is no copy.
    state: Option<State>,
    /// How many tries came to nothing since it was connected.
    failed: usize,
    next_try: Option<Duration>,
    /// Hello was sent, and is not answered yet.
    asks: bool,
}

impl Machine {
    /// A machine that has a main server of its own to be.
    pub const fn main() -> Self {
        Self {
            state: None,
            failed: 0,
            next_try: None,
            asks: false,
        }
    }

    /// A copy as it starts: offline, with a try at once.
    pub const fn copy(now: Duration) -> Self {
        Self {
            state: Some(State::Offline),
            next_try: Some(now),
            ..Self::main()
        }
    }

    /// Nothing on a machine that is no copy.
    pub const fn state(&self) -> Option<State> {
        self.state
    }

    /// When a [`Event::Try`] is due.
    pub const fn next_try(&self) -> Option<Duration> {
        self.next_try
    }

    /// Whether a try is under way: until it is connected, or knows why not.
    pub const fn is_trying(&self) -> bool {
        self.asks || matches!(self.state, Some(State::Syncing))
    }

    pub fn on(&mut self, event: Event, now: Duration) -> Vec<Do> {
        let Some(state) = self.state else {
            return self.on_a_main_server(event);
        };
        match event {
            Event::Try { asked } => self.try_now(state, asked),
            Event::Fits { is_here } => {
                self.asks = false;
                self.next_try = None;
                self.state = Some(match state {
                    State::Connected => State::Connected,
                    State::Syncing | State::Offline | State::NeedsAttention(_) => State::Syncing,
                });
                vec![if is_here { Do::Follow } else { Do::Download }]
            }
            Event::Unfit(Unfit::OtherBudget) => self.needs(Reason::OtherBudget, now),
            Event::Unfit(Unfit::OtherFormat(older)) => self.needs(Reason::OtherFormat(older), now),
            Event::Unfit(Unfit::Replaced) => self.needs(Reason::Replaced, now),
            Event::Unauthorized => self.needs(Reason::Revoked, now),
            Event::Full(side) => self.needs(Reason::DiskFull(side), now),
            Event::Unable => self.needs(Reason::Unable, now),
            Event::Able => match state {
                State::NeedsAttention(Reason::DiskFull(Side::Here) | Reason::Unable) => {
                    self.failed = 0;
                    self.stop(State::Offline, Some(now + TRIES[0]))
                }
                // Another reason has nothing to do with the disk here.
                State::NeedsAttention(
                    Reason::Revoked
                    | Reason::OtherBudget
                    | Reason::OtherFormat(_)
                    | Reason::Replaced
                    | Reason::DiskFull(Side::There)
                    | Reason::Damaged,
                )
                | State::Connected
                | State::Syncing
                | State::Offline => Vec::new(),
            },
            Event::Silent => match state {
                State::Connected | State::Syncing | State::Offline => {
                    let after = TRIES.get(self.failed).copied().unwrap_or(SLOWEST);
                    self.failed = self.failed.saturating_add(1);
                    self.stop(State::Offline, Some(now + after))
                }
                // It is not over because nobody answers.
                State::NeedsAttention(reason) => self.needs(reason, now),
            },
            Event::Gap => match state {
                State::Connected | State::Syncing => {
                    // What is closed answers no hello any more.
                    self.asks = false;
                    self.state = Some(State::Syncing);
                    vec![Do::Close, Do::Download]
                }
                // It is downloaded once hello fits.
                State::Offline | State::NeedsAttention(_) => Vec::new(),
            },
            Event::Broken => match state {
                State::Connected | State::Syncing | State::NeedsAttention(_) => {
                    self.needs(Reason::Damaged, now)
                }
                // Nothing was downloaded.
                State::Offline => Vec::new(),
            },
            Event::Done => {
                match state {
                    State::Connected | State::Syncing => {
                        self.state = Some(State::Connected);
                        self.failed = 0;
                    }
                    // Nothing was asked of the main server.
                    State::Offline | State::NeedsAttention(_) => {}
                }
                Vec::new()
            }
            Event::Mine => {
                self.state = Some(match state {
                    State::Connected | State::Syncing => State::Syncing,
                    State::Offline | State::NeedsAttention(_) => state,
                });
                Vec::new()
            }
            // The log wrote it already.
            Event::Record
            | Event::Write
            | Event::Saved
            | Event::Refused
            | Event::Stale
            | Event::Fault
            | Event::Empty
            | Event::Theirs => Vec::new(),
            Event::Connect => self.start_with_another(),
            Event::Disconnect => {
                *self = Self::main();
                vec![Do::Close]
            }
        }
    }

    fn on_a_main_server(&mut self, event: Event) -> Vec<Do> {
        match event {
            Event::Connect => self.start_with_another(),
            Event::Try { .. }
            | Event::Fits { .. }
            | Event::Unfit(_)
            | Event::Unauthorized
            | Event::Silent
            | Event::Record
            | Event::Gap
            | Event::Broken
            | Event::Write
            | Event::Saved
            | Event::Refused
            | Event::Stale
            | Event::Fault
            | Event::Full(_)
            | Event::Unable
            | Event::Able
            | Event::Empty
            | Event::Done
            | Event::Mine
            | Event::Theirs
            | Event::Disconnect => Vec::new(),
        }
    }

    fn try_now(&mut self, state: State, asked: bool) -> Vec<Do> {
        match state {
            // Nothing is needed, or it is under way.
            State::Connected | State::Syncing => Vec::new(),
            State::Offline | State::NeedsAttention(_) => {
                if asked {
                    self.failed = 0;
                }
                self.next_try = None;
                if self.asks {
                    return Vec::new();
                }
                self.asks = true;
                vec![Do::Hello]
            }
        }
    }

    fn start_with_another(&mut self) -> Vec<Do> {
        *self = Self {
            state: Some(State::Syncing),
            asks: true,
            ..Self::main()
        };
        vec![Do::Close, Do::Hello]
    }

    fn needs(&mut self, reason: Reason, now: Duration) -> Vec<Do> {
        let next_try = reason.tries_by_itself().then_some(now + SLOWEST);
        self.stop(State::NeedsAttention(reason), next_try)
    }

    /// Leaves the main server alone until the next try.
    fn stop(&mut self, state: State, next_try: Option<Duration>) -> Vec<Do> {
        self.state = Some(state);
        self.asks = false;
        self.next_try = next_try;
        vec![Do::Close]
    }
}
