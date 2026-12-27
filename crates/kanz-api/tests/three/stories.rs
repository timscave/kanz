//! A few steps that belong together, with the rest of each left to the dice. Steps that know nothing of
//! each other come to these orders once in many thousand runs, and they are the ones that a rule of
//! `docs/architecture/sync.md` is there for.

use crate::settles::{Keeps, Looked};
use crate::steps::{
    Brought, COPIES, Dice, Fate, Kind, Loss, MAIN, Step, Waits, Way, operations, rolls, settles,
    usual,
};

/// A write by one name. The first rolls are given, and the dice have the rest.
fn write(dice: &mut Dice, on: usize, what: &'static str, first: &[u8], waits: Waits) -> Step {
    let mut rolls = rolls(dice);
    rolls[..first.len()].copy_from_slice(first);
    Step::Write {
        on,
        what,
        rolls,
        waits,
        based_on: None,
    }
}

/// Any write.
fn some(dice: &mut Dice, on: usize) -> Step {
    let all = operations();
    let name = dice.one_of(&all).name();
    write(dice, on, name, &[], Waits::ToTheEnd)
}

/// A change of a copy that comes to its main server late or never, so that it waits there.
fn is_held_up(dice: &mut Dice, on: usize) -> Vec<Step> {
    let fate = dice.one_of(&[Fate::CutBefore, Fate::AnswerLost, Fate::Late(5000)]);
    let kind = Kind::Change;
    match dice.below(3) {
        0 => vec![Step::Fault { on, kind, fate }],
        1 => vec![Step::Way { on, way: Way::Down }],
        _ => vec![Step::Way {
            on,
            way: Way::Silent,
        }],
    }
}

/// Changes of the log come close together, and one of them is lost on the way (R10).
fn a_change_is_missing(dice: &mut Dice, on: usize) -> Vec<Step> {
    let from = dice.one_of(&[MAIN, MAIN, COPIES[0], COPIES[1]]);
    vec![
        Step::Fault {
            on,
            kind: Kind::Log,
            fate: Fate::Skips,
        },
        Step::Cut { on },
        Step::Wait(2500),
        some(dice, from),
        some(dice, from),
        some(dice, from),
    ]
}

/// Somebody writes on a machine while it joins (R4).
fn it_is_changed_while_it_joins(dice: &mut Dice, on: usize) -> Vec<Step> {
    let slow = Fate::Slow(dice.one_of(&[1, 10, 200]));
    let kind = dice.one_of(&[Kind::Hello, Kind::File]);
    let mut all = vec![Step::Disconnect {
        on,
        even_if_queued: true,
        beside: false,
    }];
    if dice.rarely(2) {
        all.push(some(dice, MAIN));
    }
    all.push(Step::Fault {
        on,
        kind,
        fate: slow,
    });
    all.push(Step::Connect {
        on,
        to: MAIN,
        replace: dice.rarely(3),
        beside: true,
    });
    all.push(Step::Wait(dice.one_of(&[1, 5, 20, 200])));
    all.push(some(dice, on));
    all
}

/// Several transactions get a category here, and somebody splits one of them there meanwhile (R24).
fn one_of_several_is_split(dice: &mut Dice, on: usize) -> Vec<Step> {
    let one = u8::try_from(dice.below(2)).unwrap();
    let mut all = vec![
        write(dice, MAIN, "add_transaction", &[0], Waits::ToTheEnd),
        write(dice, MAIN, "add_transaction", &[0], Waits::ToTheEnd),
        Step::Wait(700),
    ];
    all.extend(is_held_up(dice, on));
    let waits = dice.one_of(&[Waits::ToTheEnd, Waits::Until(30)]);
    all.push(write(dice, on, "set_category", &[0, 0, 0, 1, 0, 0], waits));
    let split = [0, one, 0, 0, 0, 0, 0, 0, 7];
    let there = Waits::ToTheEnd;
    all.push(write(dice, MAIN, "edit_transaction", &split, there));
    all.push(Step::Way { on, way: Way::Open });
    all
}

/// The main server is lost, or left, while a change is on its way to it (R43).
fn it_goes_on_alone_with_what_was_sent(dice: &mut Dice, on: usize) -> Vec<Step> {
    let mut all = is_held_up(dice, on);
    all.push(some(dice, on));
    if dice.rarely(2) {
        all.push(some(dice, on));
    }
    all.push(match dice.rarely(3) {
        true => Step::NewMain {
            from: dice.one_of(&[Brought::Backup(0), Brought::Copy(on)]),
        },
        false => Step::Disconnect {
            on,
            even_if_queued: true,
            beside: false,
        },
    });
    all
}

/// A backup takes away the record that a change is made for while it waits, and another record gets the
/// number (R44).
fn a_number_is_given_again(dice: &mut Dice, on: usize) -> Vec<Step> {
    let there = Waits::ToTheEnd;
    let mut all = vec![
        Step::BackUp { who: MAIN },
        write(dice, MAIN, "add_transaction", &[0], there),
        Step::Wait(700),
    ];
    all.extend(is_held_up(dice, on));
    let waits = dice.one_of(&[Waits::ToTheEnd, Waits::Until(30)]);
    let name = dice.one_of(&[
        "edit_transaction",
        "delete_transaction",
        "set_category",
        "undo",
    ]);
    all.push(write(dice, on, name, &[0, 0], waits));
    all.push(Step::Restore {
        who: MAIN,
        which: 0,
        is_spoilt: false,
    });
    all.push(write(dice, MAIN, "add_transaction", &[0], there));
    all.push(Step::Way { on, way: Way::Open });
    all.push(Step::Wait(2500));
    all.push(Step::Connect {
        on,
        to: MAIN,
        replace: true,
        beside: false,
    });
    all
}

/// A copy works on what it made itself while its main server is away, so what it names has temporary numbers (R20
/// to R22). Its `offline.db` may be made again in between, or somebody changes something there.
fn it_works_on_what_waits(dice: &mut Dice, on: usize) -> Vec<Step> {
    let away = dice.one_of(&[Way::Down, Way::Silent]);
    let mut all = vec![
        Step::Way { on, way: away },
        write(dice, on, "add_transaction", &[0], Waits::ToTheEnd),
    ];
    for _ in 0..2 + dice.below(3) {
        // The first in every list is what was made last.
        let name = dice.one_of(&[
            "edit_transaction",
            "edit_transaction",
            "set_category",
            "delete_transaction",
            "undo",
            "add_transaction",
        ]);
        all.push(write(dice, on, name, &[0, 0], Waits::ToTheEnd));
        match dice.below(8) {
            0 => all.push(Step::Stop { who: on, back: 0 }),
            1 => all.push(Step::Kill { who: on, back: 0 }),
            2 => all.push(some(dice, MAIN)),
            _ => {}
        }
    }
    all.push(Step::Way { on, way: Way::Open });
    all.push(Step::Wait(dice.one_of(&[700, 6000, 40_000])));
    all
}

/// The main server has no room on its disk, and has none half a minute later.
fn its_disk_is_full(dice: &mut Dice, on: usize) -> Vec<Step> {
    let full = Step::Fault {
        on,
        kind: Kind::Hello,
        fate: Fate::Says(507),
    };
    let mut all = vec![full.clone(), full, Step::Cut { on }, some(dice, on)];
    if dice.rarely(2) {
        all.push(Step::Wait(40_000));
    }
    all
}

/// A change waits on a copy, and by the time it can go it does not fit any more: somebody else did the same,
/// or something else in the same place (R24, R27).
fn it_does_not_fit_any_more(dice: &mut Dice, on: usize) -> Vec<Step> {
    let there = Waits::ToTheEnd;
    let waits = dice.one_of(&[Waits::ToTheEnd, Waits::Until(30)]);
    let last = dice.one_of(&[0, 1, 2]);
    // The same roll in both leaves nothing to do.
    let (mine, theirs) = (dice.one_of(&[0, 1]), dice.one_of(&[0, 1]));
    let ((what, first), (other, second)) = match dice.below(6) {
        0 => {
            let assigns = |roll| vec![3, 0, roll, 0, last, 0];
            (("assign", assigns(mine)), ("assign", assigns(theirs)))
        }
        1 => {
            let is_in = |roll| vec![0, last, 0, last, 0, 0, roll];
            (
                ("set_category", is_in(mine)),
                ("set_category", is_in(theirs)),
            )
        }
        // Both only add to it, so this one is in nobody's way and still goes (R23).
        2 | 3 => {
            let adds = |roll| vec![0, 0, roll, 0, last, 0];
            (("assign", adds(mine)), ("assign", adds(theirs)))
        }
        4 => (
            ("edit_transaction", vec![0, last]),
            ("delete_transaction", vec![0, last]),
        ),
        _ => (
            ("delete_transaction", vec![0, last]),
            ("delete_transaction", vec![0, last]),
        ),
    };
    let mut all = is_held_up(dice, on);
    all.push(write(dice, on, what, &first, waits));
    all.push(write(dice, MAIN, other, &second, there));
    all.push(Step::Way { on, way: Way::Open });
    all.push(Step::Wait(dice.one_of(&[700, 6000])));
    all
}

/// A change waits on a copy, and somebody connects it again with the same budget. What waits stays.
fn it_joins_again_with_what_waits(dice: &mut Dice, on: usize) -> Vec<Step> {
    let mut all = is_held_up(dice, on);
    all.push(write(dice, on, "add_transaction", &[0], Waits::Until(30)));
    if dice.rarely(2) {
        // It needs the whole file then.
        all.push(Step::LoseBudget {
            on,
            how: Loss::Gone,
        });
    }
    all.push(Step::Way { on, way: Way::Open });
    all.push(Step::Connect {
        on,
        to: MAIN,
        replace: true,
        beside: false,
    });
    all
}

/// Two machines are the main server of one budget. A copy goes on alone and gets an older budget back, and
/// the other copy tells the first main server of it (R41).
fn another_takes_its_place(dice: &mut Dice, on: usize) -> Vec<Step> {
    let other = COPIES[0] + COPIES[1] - on;
    let joins = |to| Step::Connect {
        on: other,
        to,
        replace: true,
        beside: false,
    };
    let mut all = vec![
        Step::BackUp { who: on },
        Step::Disconnect {
            on,
            even_if_queued: true,
            beside: false,
        },
        // The newest is what the copy had before it joined.
        Step::Restore {
            who: on,
            which: 1,
            is_spoilt: false,
        },
        joins(on),
        joins(MAIN),
    ];
    all.push(write(dice, MAIN, "add_transaction", &[0], Waits::ToTheEnd));
    let last = dice.one_of(&[MAIN, other]);
    all.push(some(dice, last));
    all
}

/// The main server is lost, a copy takes its place, and the old one comes back. It has changes that nobody else
/// has, and one of the copy that both have made (R41, R44). What it made last may be about what it made itself.
fn an_old_main_server_comes_back(dice: &mut Dice, on: usize) -> Vec<Step> {
    let other = COPIES[0] + COPIES[1] - on;
    let here = Waits::ToTheEnd;
    let joins = |on, to| Step::Connect {
        on,
        to,
        replace: false,
        beside: false,
    };
    let mut all = Vec::new();
    if dice.rarely(2) {
        all.push(Step::Fault {
            on,
            kind: Kind::Log,
            fate: Fate::SilentAt(0),
        });
        all.push(Step::Cut { on });
        all.push(Step::Fault {
            on,
            kind: Kind::Change,
            fate: Fate::AnswerLost,
        });
        all.push(write(dice, on, "add_transaction", &[0], here));
    }
    all.push(Step::Way { on, way: Way::Down });
    if dice.rarely(2) {
        all.push(Step::Way {
            on: other,
            way: Way::Down,
        });
    }
    all.push(write(dice, MAIN, "add_transaction", &[0], here));
    for _ in 0..dice.below(3) {
        let name = dice.one_of(&[
            "edit_transaction",
            "set_category",
            "delete_transaction",
            "undo",
            "manage_setup",
        ]);
        all.push(write(dice, MAIN, name, &[0, 0], here));
    }
    all.push(some(dice, MAIN));
    // It is off for a while, or nobody can reach it.
    all.push(match dice.rarely(3) {
        true => Step::Wait(700),
        false => Step::Kill { who: MAIN, back: 4 },
    });
    all.push(Step::Promote {
        on,
        goes_back: false,
    });
    // The next numbers are given to something else here.
    all.push(write(dice, on, "add_transaction", &[0], here));
    all.push(some(dice, on));
    all.push(Step::Way {
        on: other,
        way: Way::Open,
    });
    all.push(joins(other, on));
    all.push(some(dice, other));
    all.push(Step::Way { on, way: Way::Open });
    all.push(Step::Wait(dice.one_of(&[700, 12_000])));
    all.push(joins(MAIN, on));
    for _ in 0..1 + dice.below(3) {
        let looks = settles(dice, MAIN);
        all.push(looks);
    }
    all.push(some(dice, MAIN));
    if dice.rarely(3) {
        // And once more, the other way round.
        all.push(Step::Promote {
            on: MAIN,
            goes_back: false,
        });
        all.push(some(dice, on));
        all.push(some(dice, MAIN));
        all.push(joins(on, MAIN));
    }
    all
}

/// Two machines put another amount in one place, and neither has seen what the other one did (R26).
fn two_change_one_place(dice: &mut Dice, on: usize) -> Vec<Step> {
    let other = dice.one_of(&[MAIN, COPIES[0] + COPIES[1] - on]);
    let slow = |on, fate| Step::Fault {
        on,
        kind: Kind::Change,
        fate,
    };
    let mut rolls = rolls(dice);
    rolls[..2].copy_from_slice(&[3, 0]);
    let mut assigns = |dice: &mut Dice, on, waits| {
        rolls[2] = rolls[2].wrapping_add(1);
        Step::Write {
            on,
            what: "assign",
            rolls,
            waits,
            based_on: dice.rarely(2).then_some(0),
        }
    };
    vec![
        slow(on, Fate::Slow(dice.one_of(&[10, 200]))),
        assigns(dice, on, Waits::Beside),
        assigns(dice, other, Waits::ToTheEnd),
    ]
}

/// A change of a copy is set aside, and with it a later one that needs it: that one is about the same thing, or
/// about what the first one made (R29). Then something is changed there without the two. Whoever chooses has it
/// in front of them, and whoever made the later one had not (R25).
fn one_needs_another_that_is_set_aside(dice: &mut Dice, on: usize) -> Vec<Step> {
    let here = Waits::ToTheEnd;
    let any = u8::try_from(dice.below(3)).unwrap();
    // An amount, in a place where a category is or for a transaction.
    let assigns = |amount: u8| ("assign", vec![3, 0, amount, 0, any, 0]);
    let edits = |which: u8, amount: u8| {
        let only_the_amount = [0; 6];
        let first = [&[0, which, 1, 0, amount][..], &only_the_amount].concat();
        ("edit_transaction", first)
    };
    let adds_an_account = ("manage_setup", vec![1, 0, 0, 0, 0, any, 0, 0, 0, 0]);
    let [first, second, there, later] = match dice.below(5) {
        0 => [assigns(0), assigns(1), assigns(3), assigns(4)],
        // The second one is about another transaction too, and that is the one that is changed later.
        1 | 2 => {
            let puts = ("set_category", vec![0, 0, 0, 1, 0, 0, any]);
            let there = match dice.rarely(3) {
                true => ("delete_transaction", vec![0, 0]),
                false => edits(0, 3),
            };
            [edits(0, 0), puts, there, edits(1, 4)]
        }
        // Its name is taken there. The new account is the last of four.
        _ => {
            let about_it = match dice.rarely(2) {
                true => ("add_transaction", vec![0, 0, 0, 3]),
                false => ("manage_setup", vec![1, 0, 3, 4, 0, any + 1]),
            };
            let same = adds_an_account.clone();
            [adds_an_account, about_it, same, assigns(1)]
        }
    };
    let mut writes =
        |on, (what, rolls): (&'static str, Vec<u8>)| write(dice, on, what, &rolls, here);
    let mut all = vec![
        writes(MAIN, ("add_transaction", vec![0, 0, 0, 0, 0, 0, 0, 0])),
        writes(MAIN, ("add_transaction", vec![0, 1, 0, 0, 0, 0, 0, 0])),
        Step::Wait(700),
        Step::Way { on, way: Way::Down },
        writes(on, first),
        writes(on, second),
        writes(MAIN, there),
        Step::Way { on, way: Way::Open },
        Step::Wait(6000),
        writes(on, later),
    ];
    match dice.below(6) {
        0 => all.push(Step::Stop { who: on, back: 0 }),
        1 => all.push(Step::Kill { who: on, back: 0 }),
        2 => all.push(Step::Way { on, way: Way::Down }),
        _ => {}
    }
    let chooses = |keeps| Step::Settle {
        on,
        which: 0,
        keeps,
        looked: Looked::Now,
        beside: false,
    };
    match dice.rarely(2) {
        true => all.extend([chooses(Keeps::Theirs), chooses(Keeps::MineAfterAll)]),
        false => all.push(chooses(Keeps::Mine)),
    }
    all.push(Step::Way { on, way: Way::Open });
    all.push(Step::Wait(dice.one_of(&[700, 6000])));
    all
}

/// The main server is back, and fails as the queue is sent to it. The third time it is a refusal (R17).
fn its_main_server_fails(dice: &mut Dice, on: usize) -> Vec<Step> {
    let mut all = vec![Step::Way { on, way: Way::Down }];
    all.push(write(dice, on, "add_transaction", &[0], Waits::Until(30)));
    let fails = Step::Fault {
        on,
        kind: Kind::Change,
        fate: Fate::Says(500),
    };
    all.extend(vec![fails; dice.one_of(&[1, 2, 3])]);
    all.push(Step::Way { on, way: Way::Open });
    all.push(Step::Wait(dice.one_of(&[700, 6000])));
    all
}

/// One of them, now and then with something else in the middle.
pub fn story(dice: &mut Dice) -> Vec<Step> {
    let on = dice.one_of(&COPIES);
    let all = match dice.below(38) {
        32..=37 => an_old_main_server_comes_back(dice, on),
        0 => a_change_is_missing(dice, on),
        1 => it_is_changed_while_it_joins(dice, on),
        2 => one_of_several_is_split(dice, on),
        3 | 4 => it_goes_on_alone_with_what_was_sent(dice, on),
        5 if dice.rarely(2) => its_main_server_fails(dice, on),
        5 => its_disk_is_full(dice, on),
        6 | 7 => two_change_one_place(dice, on),
        8..=13 => it_does_not_fit_any_more(dice, on),
        14 | 15 => another_takes_its_place(dice, on),
        16 | 17 => it_joins_again_with_what_waits(dice, on),
        18..=21 => it_works_on_what_waits(dice, on),
        22..=30 => one_needs_another_that_is_set_aside(dice, on),
        _ => a_number_is_given_again(dice, on),
    };
    let mut with_more = Vec::new();
    for step in all {
        if dice.rarely(8) {
            with_more.push(usual(dice));
        }
        with_more.push(step);
    }
    with_more
}
