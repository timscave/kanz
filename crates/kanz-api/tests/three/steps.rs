//! What happens in a run: a list of steps, made from the seed and from nothing else. A step says all of
//! what it does, so a run without some of its steps is a run too.

use std::fmt;

use kanz_commands::{ALL, Operation};

use crate::settles::{Keeps, Looked};
use crate::stories::story;

/// The main server, its two copies, and the main server of another budget that a copy can go to.
pub const MACHINES: usize = 4;
pub const MAIN: usize = 0;
pub const COPIES: [usize; 2] = [1, 2];
pub const OTHER: usize = 3;

/// Numbers from a seed: the same ones each time, on every computer.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// SplitMix64.
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    pub fn below(&mut self, sides: u64) -> u64 {
        self.next() % sides
    }

    pub fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        let at = usize::try_from(self.below(all.len() as u64)).unwrap();
        all[at]
    }

    pub fn rarely(&mut self, times: u64) -> bool {
        self.below(times) == 0
    }
}

/// What a copy asks its main server for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Hello,
    File,
    Log,
    Change,
}

/// What becomes of one connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Nothing of the request arrives.
    CutBefore,
    /// The request arrives. Nothing of the answer does.
    AnswerLost,
    /// The answer is cut after so many bytes.
    CutAt(usize),
    /// Nothing comes after so many bytes, and nobody says so.
    SilentAt(usize),
    /// The request arrives once more, so many milliseconds later.
    Twice(u64),
    /// The copy hears that the connection is cut. The request arrives so many milliseconds later.
    Late(u64),
    /// Every part takes so many milliseconds more.
    Slow(u64),
    /// The main server answers with this status and did nothing.
    Says(u16),
    /// One change of the log is lost, and what comes after it is not. A little later the log is cut.
    Skips,
}

/// What becomes of `kanz.db` of a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    /// It is gone, while the copy is off.
    Gone,
    /// It cannot be read any more. `live` while Kanz has it open.
    Spoilt { live: bool },
    /// Somebody put a backup of the main server there by hand, while the copy is off.
    Older,
}

/// What a machine cannot do while it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    /// Put the file that comes from the main server on the disk.
    Coming,
    /// Write to `queue.db`.
    Writing,
    /// Read who it is from `queue.db`.
    Reading,
    /// Make an `offline.db`.
    Offline,
}

/// Which change a main server cannot read any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    Last,
    /// The next one that comes from a copy.
    Next,
}

/// What a new computer is made the main server with, after the old one is lost for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brought {
    /// One of the backups of the old one, the newest being 0.
    Backup(u8),
    /// The budget of the old one as it was in the end.
    Budget,
    /// The budget of a copy.
    Copy(usize),
}

/// The way between a copy and its main server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Open,
    /// Every connection is refused.
    Down,
    /// Nothing comes through, and nobody says so.
    Silent,
}

/// How long the caller of a write waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waits {
    /// Until there is an answer, before the next step.
    ToTheEnd,
    /// Until there is an answer, while the next steps go on.
    Beside,
    /// So many milliseconds. Then nobody waits for the answer any more.
    Until(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Write {
        on: usize,
        /// Which operation.
        what: &'static str,
        /// What its input is made from.
        rolls: [u8; 16],
        waits: Waits,
        /// Whether it says which version its maker had, and how many looks before the last one that is.
        based_on: Option<u8>,
    },
    /// A write is asked for again with its key: the last one, or so many before it.
    Again {
        before: u8,
        waits: Waits,
    },
    /// Somebody looks each time that a machine does something on its files by itself, so many times. So
    /// they come at the moment when another file takes the place of the one before.
    LookAlong {
        on: usize,
        times: u32,
    },
    /// The next connection of a copy for this ends in this way.
    Fault {
        on: usize,
        kind: Kind,
        fate: Fate,
    },
    Way {
        on: usize,
        way: Way,
    },
    /// All that a copy has open is cut.
    Cut {
        on: usize,
    },
    /// So many milliseconds.
    Wait(u64),
    /// Days go by on every machine. A computer that slept knows it.
    Days {
        days: u8,
        slept: bool,
    },
    /// The server ends as the system asks it to, and starts again after so many steps.
    Stop {
        who: usize,
        back: u8,
    },
    /// It is killed.
    Kill {
        who: usize,
        back: u8,
    },
    /// It is killed when it comes to this step of its work.
    KillAt {
        who: usize,
        step: &'static str,
        back: u8,
    },
    SyncNow {
        on: usize,
    },
    LoseBudget {
        on: usize,
        how: Loss,
    },
    /// Something is in the way of a copy, or nothing is any more.
    Block {
        on: usize,
        what: Option<Block>,
    },
    /// A main server cannot read one of its changes any more, or can again.
    Damage {
        who: usize,
        what: Option<Damage>,
    },
    Disconnect {
        on: usize,
        even_if_queued: bool,
        beside: bool,
    },
    /// Somebody opens the budget, while the next steps go on.
    Look {
        on: usize,
    },
    Connect {
        on: usize,
        to: usize,
        replace: bool,
        /// Whether the next steps go on meanwhile.
        beside: bool,
    },
    /// The backup of the day is made again.
    BackUp {
        who: usize,
    },
    /// One of the backups takes the place of the budget, the newest being 0. The budget may be one that
    /// cannot be read any more.
    Restore {
        who: usize,
        which: u8,
        is_spoilt: bool,
    },
    /// The main server is lost for good. Another computer takes its place, at the same address.
    NewMain {
        from: Brought,
    },
    /// `kanz promote` with both yeses, on a copy or on a main server that was stopped.
    Promote {
        on: usize,
        /// Whether the disk fails when `queue.db` is to say what was made, and the person restores the last
        /// backup then.
        goes_back: bool,
    },
    /// The devices of a copy are revoked on the main server.
    Revoke {
        on: usize,
    },
    /// The clock of a machine goes wrong by so many days.
    Clock {
        who: usize,
        days: i16,
    },
    /// A person looks at what was set aside on a machine, and chooses about one of it.
    Settle {
        on: usize,
        /// Which one, the newest being 0. Of those that were left out the oldest is.
        which: u8,
        keeps: Keeps,
        looked: Looked,
        /// Whether the next steps go on meanwhile.
        beside: bool,
    },
}

impl Step {
    /// The same with something plainer in it, to see whether a run still fails.
    pub fn plainer(&self) -> Vec<Self> {
        let mut all = Vec::new();
        let mut with = |change: &dyn Fn(&mut Self)| {
            let mut one = self.clone();
            change(&mut one);
            if one != *self {
                all.push(one);
            }
        };
        match self {
            Self::Write { rolls, .. } => {
                with(&|one| {
                    if let Self::Write { waits, .. } = one {
                        *waits = Waits::ToTheEnd;
                    }
                });
                with(&|one| {
                    if let Self::Write { based_on, .. } = one {
                        *based_on = None;
                    }
                });
                with(&|one| {
                    if let Self::Write { based_on, .. } = one {
                        *based_on = based_on.map(|_| 0);
                    }
                });
                for at in 0..rolls.len() {
                    with(&|one| {
                        if let Self::Write { rolls, .. } = one {
                            rolls[at] = 0;
                        }
                    });
                }
            }
            Self::Again { before, .. } => {
                with(&|one| {
                    if let Self::Again { waits, .. } = one {
                        *waits = Waits::ToTheEnd;
                    }
                });
                for fewer in 0..*before {
                    with(&|one| {
                        if let Self::Again { before, .. } = one {
                            *before = fewer;
                        }
                    });
                }
            }
            Self::Kill { .. } | Self::KillAt { .. } | Self::Stop { .. } => with(&|one| {
                if let Self::Kill { back, .. }
                | Self::KillAt { back, .. }
                | Self::Stop { back, .. } = one
                {
                    *back = 0;
                }
            }),
            Self::Days { .. } => with(&|one| {
                if let Self::Days { days, .. } = one {
                    *days = 1;
                }
            }),
            Self::LoseBudget { .. } => with(&|one| {
                if let Self::LoseBudget { how, .. } = one {
                    *how = Loss::Gone;
                }
            }),
            Self::Restore { .. } => {
                with(&|one| {
                    if let Self::Restore { is_spoilt, .. } = one {
                        *is_spoilt = false;
                    }
                });
                with(&|one| {
                    if let Self::Restore { which, .. } = one {
                        *which = 0;
                    }
                });
            }
            Self::Connect { .. } | Self::Disconnect { .. } => with(&|one| {
                if let Self::Connect { beside, .. } | Self::Disconnect { beside, .. } = one {
                    *beside = false;
                }
            }),
            Self::Settle { .. } => {
                with(&|one| {
                    if let Self::Settle { beside, .. } = one {
                        *beside = false;
                    }
                });
                with(&|one| {
                    if let Self::Settle { looked, .. } = one {
                        *looked = Looked::Now;
                    }
                });
                with(&|one| {
                    if let Self::Settle { which, .. } = one {
                        *which = 0;
                    }
                });
            }
            Self::NewMain { .. } => with(&|one| {
                if let Self::NewMain { from } = one {
                    *from = Brought::Budget;
                }
            }),
            _ => {}
        }
        all
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

fn waits(dice: &mut Dice) -> Waits {
    match dice.below(6) {
        0..=2 => Waits::ToTheEnd,
        3 | 4 => Waits::Beside,
        _ => Waits::Until(dice.one_of(&[1, 5, 12, 30, 900, 4000])),
    }
}

fn fate(dice: &mut Dice) -> Fate {
    let bytes = |dice: &mut Dice| {
        let most = dice.one_of(&[1, 200, 400, 1200, 6000]);
        usize::try_from(dice.below(most)).unwrap()
    };
    match dice.below(10) {
        0 => Fate::CutBefore,
        1 | 2 => Fate::AnswerLost,
        3 => Fate::CutAt(bytes(dice)),
        4 => Fate::SilentAt(bytes(dice)),
        5 => Fate::Twice(dice.one_of(&[0, 1, 20, 1000, 20_000])),
        6 | 7 => Fate::Late(dice.one_of(&[1, 20, 1000, 5000, 40_000])),
        8 => Fate::Slow(dice.one_of(&[1, 10, 200, 1500, 4000])),
        _ => Fate::Says(dice.one_of(&[500, 500, 503, 507, 409])),
    }
}

/// The steps that a machine can be killed at.
fn steps_of_a_file() -> Vec<&'static str> {
    [
        &kanz_store::STEPS_OF_A_CHANGE[..],
        &kanz_store::STEPS_OF_A_CHANGE[..],
        &kanz_store::STEPS_OF_A_COPY[..],
        &kanz_store::STEPS_OFFLINE[..],
        &kanz_store::STEPS_OFFLINE[..],
        &kanz_store::STEPS[..],
    ]
    .concat()
}

fn copy(dice: &mut Dice) -> usize {
    dice.one_of(&COPIES)
}

/// Mostly the main server and its copies.
fn any(dice: &mut Dice) -> usize {
    match dice.rarely(12) {
        true => OTHER,
        false => dice.one_of(&[MAIN, 1, 1, 2, 2]),
    }
}

fn back(dice: &mut Dice) -> u8 {
    dice.one_of(&[0, 1, 4])
}

/// Every write that a person can ask for.
pub fn operations() -> Vec<&'static Operation> {
    let all = ALL.iter();
    all.filter(|one| one.writes() && one.name() != "start_budget")
        .collect()
}

/// A choice about something that was set aside, if there is anything.
pub fn settles(dice: &mut Dice, on: usize) -> Step {
    Step::Settle {
        on,
        which: dice.one_of(&[0, 0, 1, 2]),
        keeps: dice.one_of(&[
            Keeps::Mine,
            Keeps::Mine,
            Keeps::Mine,
            Keeps::Theirs,
            Keeps::Theirs,
            Keeps::MineAfterAll,
        ]),
        looked: dice.one_of(&[
            Looked::Now,
            Looked::Now,
            Looked::Now,
            Looked::Before,
            Looked::Never,
        ]),
        beside: dice.rarely(3),
    }
}

pub fn rolls(dice: &mut Dice) -> [u8; 16] {
    std::array::from_fn(|_| u8::try_from(dice.below(256)).unwrap())
}

/// What happens all the time, on a network that is none too good.
pub fn usual(dice: &mut Dice) -> Step {
    match dice.below(86) {
        0..=39 => Step::Write {
            on: any(dice),
            what: dice.one_of(&operations()).name(),
            rolls: rolls(dice),
            waits: waits(dice),
            based_on: dice.rarely(2).then(|| dice.one_of(&[0, 0, 0, 1, 3])),
        },
        40..=47 => Step::Again {
            before: dice.one_of(&[0, 0, 0, 1, 2, 5]),
            waits: waits(dice),
        },
        48..=61 => Step::Fault {
            on: copy(dice),
            kind: dice.one_of(&[
                Kind::Change,
                Kind::Change,
                Kind::Log,
                Kind::Hello,
                Kind::File,
            ]),
            fate: fate(dice),
        },
        62 => Step::Fault {
            on: copy(dice),
            kind: Kind::Log,
            fate: Fate::Skips,
        },
        63..=67 => Step::Way {
            on: copy(dice),
            way: dice.one_of(&[Way::Open, Way::Open, Way::Down, Way::Silent]),
        },
        68..=71 => Step::Cut { on: copy(dice) },
        72..=77 => {
            let on = any(dice);
            settles(dice, on)
        }
        _ => Step::Wait(dice.one_of(&[3, 40, 700, 2500, 12_000, 40_000])),
    }
}

/// What happens now and then.
fn seldom(dice: &mut Dice) -> Step {
    match dice.below(29) {
        26 => Step::Promote {
            on: copy(dice),
            goes_back: dice.rarely(4),
        },
        // An old main server comes back as a copy, or somebody goes to one that was promoted.
        27 | 28 => {
            let to = copy(dice);
            Step::Connect {
                on: dice.one_of(&[MAIN, MAIN, COPIES[0] + COPIES[1] - to]),
                to,
                replace: dice.rarely(4),
                beside: dice.rarely(3),
            }
        }
        0 | 1 => Step::Days {
            days: dice.one_of(&[1, 1, 3, 40]),
            slept: dice.rarely(2),
        },
        2 | 3 => Step::Stop {
            who: any(dice),
            back: back(dice),
        },
        4..=6 => Step::Kill {
            who: any(dice),
            back: back(dice),
        },
        7..=11 => Step::KillAt {
            who: any(dice),
            step: dice.one_of(&steps_of_a_file()),
            back: back(dice),
        },
        12 | 13 => Step::SyncNow { on: copy(dice) },
        14 | 15 => Step::LoseBudget {
            on: copy(dice),
            how: dice.one_of(&[
                Loss::Gone,
                Loss::Gone,
                Loss::Spoilt { live: false },
                Loss::Spoilt { live: true },
                Loss::Older,
            ]),
        },
        16 | 17 => Step::Disconnect {
            on: copy(dice),
            even_if_queued: !dice.rarely(3),
            beside: dice.rarely(4),
        },
        18..=20 => Step::Connect {
            on: copy(dice),
            to: dice.one_of(&[MAIN, MAIN, MAIN, OTHER]),
            replace: !dice.rarely(4),
            beside: dice.rarely(2),
        },
        21 => Step::BackUp { who: any(dice) },
        22 | 23 => Step::Restore {
            who: dice.one_of(&[MAIN, MAIN, 1, 2, OTHER]),
            which: dice.one_of(&[0, 0, 1, 2]),
            is_spoilt: dice.rarely(4),
        },
        24 => match dice.below(4) {
            0 => Step::NewMain {
                from: dice.one_of(&[
                    Brought::Backup(0),
                    Brought::Backup(1),
                    Brought::Budget,
                    Brought::Copy(1),
                    Brought::Copy(2),
                ]),
            },
            1 => Step::Clock {
                who: any(dice),
                days: dice.one_of(&[-20_000, -3, -1, 1, 3, 400]),
            },
            2 => Step::Damage {
                who: MAIN,
                what: dice.one_of(&[Some(Damage::Last), Some(Damage::Next), None]),
            },
            _ => Step::Revoke { on: copy(dice) },
        },
        _ => Step::Block {
            on: copy(dice),
            what: dice.one_of(&[
                Some(Block::Coming),
                Some(Block::Writing),
                Some(Block::Reading),
                Some(Block::Offline),
                None,
            ]),
        },
    }
}

/// The steps of a seed.
pub fn steps(seed: u64) -> Vec<Step> {
    let mut dice = Dice::new(seed);
    let many = 6 + dice.below(34);
    let step = |dice: &mut Dice| match dice.rarely(4) {
        true => seldom(dice),
        false => usual(dice),
    };
    let mut all: Vec<_> = (0..many).map(|_| step(&mut dice)).collect();
    if dice.rarely(2) {
        let at = usize::try_from(dice.below(many)).unwrap();
        all.splice(at..at, story(&mut dice));
    }
    all
}

/// The steps of a seed for one copy, where nobody waits for anything.
pub fn at_once(seed: u64) -> Vec<Step> {
    let mut dice = Dice::new(seed);
    let many = 6 + dice.below(24);
    let some = |_| match dice.rarely(6) {
        true => some_that_meet(&mut dice),
        false => vec![one_at_once(&mut dice)],
    };
    (0..many).flat_map(some).collect()
}

/// Things that happen at the same time by chance only now and then.
fn some_that_meet(dice: &mut Dice) -> Vec<Step> {
    let on = COPIES[0];
    // Two of these touch one place. The roll that is named is for what they leave there.
    let (what, left) = match dice.rarely(3) {
        true => (dice.one_of(&operations()).name(), 2),
        false => dice.one_of(&[
            ("assign", 2),
            ("assign", 2),
            ("set_category", 6),
            ("set_note", 0),
        ]),
    };
    let mut rolls = rolls(dice);
    if what == "assign" {
        // An amount that takes the place of the one before.
        rolls[0] = 3;
    }
    let mut write = |dice: &mut Dice, on| {
        rolls[left] = rolls[left].wrapping_add(1);
        Step::Write {
            on,
            what,
            rolls,
            waits: Waits::Beside,
            based_on: (!dice.rarely(3)).then_some(0),
        }
    };
    let look = Step::Look { on };
    match dice.below(3) {
        0 => vec![look, write(dice, on), write(dice, on)],
        1 => {
            let first = dice.one_of(&[on, MAIN]);
            let looks = Step::Look { on: MAIN };
            vec![
                look,
                looks,
                write(dice, first),
                write(dice, on + MAIN - first),
            ]
        }
        _ => {
            let mut some = |dice: &mut Dice| -> Vec<_> {
                let one = |_| match dice.below(4) {
                    0 | 1 => Step::Look { on },
                    2 => write(dice, on),
                    _ => Step::Again {
                        before: dice.one_of(&[0, 0, 1]),
                        waits: Waits::Beside,
                    },
                };
                (0..3).map(one).collect()
            };
            let looks = Step::LookAlong { on, times: 24 };
            let joins = Step::Connect {
                on,
                to: dice.one_of(&[MAIN, OTHER, OTHER]),
                replace: true,
                beside: true,
            };
            [some(dice), vec![looks, joins], some(dice)].concat()
        }
    }
}

fn one_at_once(dice: &mut Dice) -> Step {
    let on = COPIES[0];
    let waits = |dice: &mut Dice| match dice.rarely(6) {
        true => Waits::Until(dice.one_of(&[1, 5, 12, 30, 4000])),
        false => Waits::Beside,
    };
    match dice.below(52) {
        0..=15 => Step::Write {
            on: dice.one_of(&[on, on, on, MAIN]),
            what: dice.one_of(&operations()).name(),
            rolls: rolls(dice),
            waits: waits(dice),
            based_on: dice.rarely(2).then_some(0),
        },
        16..=22 => Step::Again {
            before: dice.one_of(&[0, 0, 0, 1, 2]),
            waits: waits(dice),
        },
        23..=28 => Step::Look { on },
        29..=31 => Step::Fault {
            on,
            kind: dice.one_of(&[Kind::Change, Kind::Change, Kind::Log, Kind::Hello]),
            fate: fate(dice),
        },
        32..=34 => Step::Fault {
            on,
            kind: Kind::Log,
            fate: Fate::Skips,
        },
        35 | 36 => Step::Way {
            on,
            way: dice.one_of(&[Way::Open, Way::Open, Way::Down, Way::Silent]),
        },
        37 | 38 => Step::Cut { on },
        39 | 40 => Step::Wait(dice.one_of(&[3, 40, 700, 2500, 12_000])),
        41 => Step::Disconnect {
            on,
            even_if_queued: !dice.rarely(3),
            beside: true,
        },
        42..=44 => Step::Connect {
            on,
            to: MAIN,
            replace: dice.rarely(2),
            beside: true,
        },
        45 => Step::SyncNow { on },
        46 => Step::Restore {
            who: MAIN,
            which: 0,
            is_spoilt: false,
        },
        47..=50 => settles(dice, on),
        _ => match dice.rarely(2) {
            true => Step::Kill { who: on, back: 0 },
            false => Step::Stop { who: on, back: 0 },
        },
    }
}

/// Whether the other main server has anything to do in a run.
pub fn needs_the_other(steps: &[Step]) -> bool {
    steps.iter().any(|step| {
        matches!(
            step,
            Step::Connect { to: OTHER, .. }
                | Step::Write { on: OTHER, .. }
                | Step::Stop { who: OTHER, .. }
                | Step::Kill { who: OTHER, .. }
                | Step::KillAt { who: OTHER, .. }
                | Step::BackUp { who: OTHER }
                | Step::Restore { who: OTHER, .. }
                | Step::Clock { who: OTHER, .. }
        )
    })
}
