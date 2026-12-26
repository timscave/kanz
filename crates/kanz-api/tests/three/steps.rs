//! What happens in a run: a list of steps, made from the seed and from nothing else. A step says all of
//! what it does, so a run without some of its steps is a run too.

use std::fmt;

/// The main server and its two copies.
pub const MACHINES: usize = 3;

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
        what: u8,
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
    /// `kanz.db` of a copy is lost while it is off.
    LoseBudget {
        on: usize,
    },
    Disconnect {
        on: usize,
        even_if_queued: bool,
    },
    Connect {
        on: usize,
        replace: bool,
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
    match dice.below(9) {
        0 => Fate::CutBefore,
        1 | 2 => Fate::AnswerLost,
        3 => Fate::CutAt(bytes(dice)),
        4 => Fate::SilentAt(bytes(dice)),
        5 => Fate::Twice(dice.one_of(&[0, 1, 20, 1000, 20_000])),
        6 | 7 => Fate::Late(dice.one_of(&[1, 20, 1000, 5000, 40_000])),
        _ => Fate::Slow(dice.one_of(&[1, 10, 200, 1500, 4000])),
    }
}

/// The steps that a machine can be killed at.
fn steps_of_a_file() -> Vec<&'static str> {
    [
        &kanz_store::STEPS_OF_A_CHANGE[..],
        &kanz_store::STEPS_OF_A_CHANGE[..],
        &kanz_store::STEPS_OF_A_COPY[..],
        &kanz_store::STEPS[..],
    ]
    .concat()
}

fn step(dice: &mut Dice) -> Step {
    let copy = |dice: &mut Dice| 1 + usize::from(dice.rarely(2));
    let any = |dice: &mut Dice| dice.one_of(&[0, 1, 1, 2, 2]);
    match dice.below(100) {
        0..=39 => Step::Write {
            on: any(dice),
            what: u8::try_from(dice.below(256)).unwrap(),
            rolls: std::array::from_fn(|_| u8::try_from(dice.below(256)).unwrap()),
            waits: waits(dice),
            based_on: dice.rarely(2).then(|| dice.one_of(&[0, 0, 0, 1, 3])),
        },
        40..=47 => Step::Again {
            before: dice.one_of(&[0, 0, 0, 1, 2, 5]),
            waits: waits(dice),
        },
        48..=62 => Step::Fault {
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
        63..=67 => Step::Way {
            on: copy(dice),
            way: dice.one_of(&[Way::Open, Way::Open, Way::Down, Way::Silent]),
        },
        68..=71 => Step::Cut { on: copy(dice) },
        72..=79 => Step::Wait(dice.one_of(&[3, 40, 700, 2500, 12_000, 40_000])),
        80 | 81 => Step::Days {
            days: dice.one_of(&[1, 1, 3, 40]),
            slept: dice.rarely(2),
        },
        82 | 83 => Step::Stop {
            who: any(dice),
            back: dice.one_of(&[0, 1, 4]),
        },
        84..=86 => Step::Kill {
            who: any(dice),
            back: dice.one_of(&[0, 1, 4]),
        },
        87..=91 => Step::KillAt {
            who: any(dice),
            step: dice.one_of(&steps_of_a_file()),
            back: dice.one_of(&[0, 1, 4]),
        },
        92 | 93 => Step::SyncNow { on: copy(dice) },
        94 | 95 => Step::LoseBudget { on: copy(dice) },
        96 | 97 => Step::Disconnect {
            on: copy(dice),
            even_if_queued: !dice.rarely(3),
        },
        _ => Step::Connect {
            on: copy(dice),
            replace: !dice.rarely(4),
        },
    }
}

/// The steps of a seed.
pub fn steps(seed: u64) -> Vec<Step> {
    let mut dice = Dice::new(seed);
    let many = 6 + dice.below(34);
    (0..many).map(|_| step(&mut dice)).collect()
}
