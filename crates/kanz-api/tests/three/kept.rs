//! The shortest runs that found something, each a test of its own.

use crate::runs::{How, alone};
use crate::steps::Waits::{Beside, ToTheEnd};
use crate::steps::{Fate, Kind, Loss, MAIN, OTHER, Step, Way};

/// Goes through some steps and says what went wrong, with all that happened. Gives what happened.
fn holds(steps: Vec<Step>) -> String {
    goes_well(steps, How::default())
}

/// The same for steps of the second kind, in the order that was printed with them.
fn holds_in_any_order(order: u64, steps: Vec<Step>) {
    goes_well(steps, How::in_any_order(order));
}

fn goes_well(steps: Vec<Step>, how: How) -> String {
    let ran = alone(steps, how);
    let trace = ran.trace.join("\n");
    if let Some(failure) = ran.failure {
        panic!("{trace}\n{}: {}", failure.rule, failure.what);
    }
    trace
}

pub fn write(on: usize, what: &'static str, some: &[u8], based_on: Option<u8>) -> Step {
    Step::Write {
        on,
        what,
        rolls: std::array::from_fn(|at| some.get(at).copied().unwrap_or(0)),
        waits: ToTheEnd,
        based_on,
    }
}

#[test]
fn an_undo_takes_nothing_with_it_that_its_maker_had_not_seen() {
    holds(vec![
        write(1, "fund_targets", &[], None),
        write(1, "set_note", &[0, 177, 0, 176], None),
        write(2, "assign", &[], None),
        write(2, "undo", &[0, 0, 111, 47], Some(0)),
    ]);
}

/// The last backup takes the place of the budget.
pub fn restore(who: usize) -> Step {
    Step::Restore {
        who,
        which: 0,
        is_spoilt: false,
    }
}

/// A person says that what is there may be replaced.
fn connect(on: usize, to: usize) -> Step {
    Step::Connect {
        on,
        to,
        replace: true,
        beside: false,
    }
}

/// How often a budget was replaced says nothing of another one, and stops no main server of it (R40).
#[test]
fn a_machine_forgets_the_count_of_the_budget_that_it_leaves() {
    holds(vec![restore(MAIN), Step::Wait(2500), connect(2, OTHER)]);
    holds(vec![restore(OTHER), connect(2, OTHER), connect(2, MAIN)]);
}

/// Nobody waits for the answer.
pub fn beside(mut step: Step) -> Step {
    if let Step::Write { waits, .. } = &mut step {
        *waits = Beside;
    }
    step
}

/// What waits for one budget is not lost without a question when its machine joins another one, also
/// when the file of the first one is gone.
#[test]
fn a_queue_whose_budget_is_lost_is_asked_about() {
    let waits = beside(write(1, "fund_targets", &[], None));
    let joins = |replace| Step::Connect {
        on: 1,
        to: OTHER,
        replace,
        beside: false,
    };
    for how in [Loss::Gone, Loss::Spoilt { live: false }] {
        let loses = Step::LoseBudget { on: 1, how };
        let trace = holds(vec![waits.clone(), loses.clone(), joins(false)]);
        assert!(trace.contains("one joins other: Some((409, String(\"needs_choice\")))"));
        let trace = holds(vec![waits.clone(), loses.clone(), joins(true)]);
        assert!(trace.contains("one joins other: Some((200, Null))"));
        // Nothing waits, and what is lost is no reason to ask.
        let trace = holds(vec![loses, joins(false)]);
        assert!(trace.contains("one joins other: Some((200, Null))"));
    }
}

/// A backup is one more way to take back what another backup took away, whatever was told in between.
#[test]
fn the_file_that_was_set_aside_can_be_restored() {
    let again = Step::Again {
        before: 0,
        waits: ToTheEnd,
    };
    let saved = write(MAIN, "add_transaction", &[], Some(0));
    holds(vec![saved, restore(MAIN), again, restore(MAIN)]);
    // The copy has not heard of the last one yet when it says what it knows.
    let saved = write(1, "delete_transaction", &[], None);
    let more = write(MAIN, "add_transaction", &[], None);
    let last = Step::Again {
        before: 1,
        waits: ToTheEnd,
    };
    let joins = connect(1, MAIN);
    holds(vec![saved, restore(MAIN), more, joins, restore(MAIN), last]);
}

/// Two changes of one copy, each long on its way, and a retry of the second one that comes while that one
/// still waits for its turn.
fn a_retry_before_its_first_try_has_its_turn() -> Vec<Step> {
    let slow = Step::Fault {
        on: 1,
        kind: Kind::Change,
        fate: Fate::Slow(200),
    };
    vec![
        slow.clone(),
        slow,
        beside(write(1, "add_transaction", &[], None)),
        beside(write(1, "add_transaction", &[], None)),
        Step::Again {
            before: 0,
            waits: Beside,
        },
        Step::Wait(300),
    ]
}

/// R13: the retry gets what the first try gets, also when that one has its turn first.
#[test]
fn a_retry_is_told_that_its_first_try_waits() {
    let ends = [
        vec![
            Step::Way {
                on: 1,
                way: Way::Down,
            },
            Step::Wait(12_000),
        ],
        vec![Step::Stop { who: 1, back: 0 }],
    ];
    for end in ends {
        let mut steps = a_retry_before_its_first_try_has_its_turn();
        steps.extend(end);
        holds(steps);
    }
}

/// A change is refused by the file that it came to, while another one is there already. It says nothing of
/// which of the two is the newest.
#[test]
fn a_refusal_is_of_the_file_that_it_came_to() {
    let joins = |to, beside| Step::Connect {
        on: 1,
        to,
        replace: true,
        beside,
    };
    holds_in_any_order(
        187,
        vec![
            joins(OTHER, false),
            write(1, "redo", &[], None),
            Step::Stop { who: 1, back: 0 },
            joins(MAIN, true),
            write(1, "set_note", &[], Some(0)),
        ],
    );
}

/// R41: a copy goes on alone, gets an older budget back, and is the main server from then on. The one before
/// hears of it from the other copy, and makes nothing any more.
#[test]
fn a_main_server_that_was_replaced_makes_nothing() {
    let joins = |to| Step::Connect {
        on: 2,
        to,
        replace: true,
        beside: false,
    };
    let leaves = Step::Disconnect {
        on: 1,
        even_if_queued: true,
        beside: false,
    };
    let trace = holds(vec![
        Step::BackUp { who: 1 },
        leaves,
        // The newest is what the copy had before it joined.
        Step::Restore {
            who: 1,
            which: 1,
            is_spoilt: false,
        },
        joins(1),
        joins(MAIN),
        write(MAIN, "add_transaction", &[], None),
    ]);
    assert!(trace.contains("w0: Refused(Replaced"), "{trace}");
}

/// A change waited, and somebody else had changed the same place, so it was set aside. Then a backup was
/// restored, and the copy got a budget with another history. The one row ended twice, and rightly.
#[test]
fn a_change_that_was_set_aside_can_lose_its_numbers_too() {
    let way = |way| Step::Way { on: 1, way };
    holds(vec![
        Step::BackUp { who: MAIN },
        write(MAIN, "add_transaction", &[], None),
        Step::Wait(700),
        way(Way::Down),
        write(1, "assign", &[3, 0, 0], None),
        write(MAIN, "assign", &[3, 0, 1], None),
        way(Way::Open),
        Step::Wait(6000),
        restore(MAIN),
        connect(1, MAIN),
    ]);
}

fn loses(on: usize, how: Loss) -> Step {
    Step::LoseBudget { on, how }
}

/// R23: what only adds is in nobody's way, also when somebody else added to the same place while it waited.
#[test]
fn what_only_adds_is_made_after_all() {
    let way = |way| Step::Way { on: 1, way };
    let adds = |on, amount| write(on, "assign", &[0, 0, amount], None);
    for theirs in [0, 1] {
        let trace = holds(vec![
            way(Way::Down),
            adds(1, 0),
            adds(MAIN, theirs),
            way(Way::Open),
            Step::Wait(6000),
        ]);
        assert!(trace.contains("w0: Queued"), "{trace}");
    }
}

/// A machine joins the same budget again, with its file and without it, and what waits is still made.
#[test]
fn what_waits_stays_when_its_machine_joins_again() {
    let way = |way| Step::Way { on: 1, way };
    let waits = write(1, "add_transaction", &[], None);
    let joins = connect(1, MAIN);
    let mut steps = vec![way(Way::Down), waits, way(Way::Open), joins];
    let trace = holds(steps.clone());
    assert!(trace.contains("w0: Queued"), "{trace}");
    steps.insert(2, loses(1, Loss::Gone));
    let trace = holds(steps);
    assert!(trace.contains("w0: Queued"), "{trace}");
}

/// R13: the log has what was asked in the words of the main server, and the caller asks again in their own.
#[test]
fn a_retry_gets_its_answer_from_the_log_alone() {
    let again = Step::Again {
        before: 1,
        waits: ToTheEnd,
    };
    holds(vec![
        // An amount as a text.
        write(1, "assign", &[0, 0, 170], None),
        connect(1, OTHER),
        write(1, "assign", &[], None),
        connect(1, MAIN),
        again,
    ]);
}

/// Somebody puts an older `kanz.db` on a copy while a change waits there. The change is not compared with that one,
/// and is made once the log has brought the rest.
#[test]
fn what_waits_is_not_set_aside_on_an_older_file() {
    let way = |way| Step::Way { on: 1, way };
    let trace = holds(vec![
        Step::BackUp { who: MAIN },
        write(MAIN, "add_transaction", &[], None),
        Step::Wait(700),
        way(Way::Down),
        Step::Wait(700),
        write(1, "delete_transaction", &[0, 0], None),
        loses(1, Loss::Older),
        way(Way::Open),
        Step::Wait(6000),
    ]);
    assert!(trace.contains("w1: Queued"), "{trace}");
}

/// The budget is damaged while a change is on its way, for the second time that day.
#[test]
fn nobody_hears_that_a_change_could_not_be_done_when_it_was() {
    holds(vec![
        loses(2, Loss::Gone),
        Step::Wait(12_000),
        beside(write(2, "set_note", &[], None)),
        loses(2, Loss::Spoilt { live: true }),
    ]);
}

/// Somebody joins while the budget comes again, and the server is stopped.
#[test]
fn a_server_can_be_stopped_while_it_joins() {
    let joins = Step::Connect {
        on: 2,
        to: MAIN,
        replace: true,
        beside: true,
    };
    holds(vec![
        loses(2, Loss::Spoilt { live: true }),
        write(MAIN, "record_loan_payment", &[], None),
        Step::Wait(3),
        Step::SyncNow { on: 1 },
        joins,
        loses(2, Loss::Gone),
    ]);
}

/// R19: a copy whose clock is wrong by more than a year plans on the day of its main server, also when it says
/// that there is nothing to do.
#[test]
fn a_copy_with_a_wrong_clock_plans_on_the_day_of_its_main_server() {
    let trace = holds(vec![
        write(1, "fund_targets", &[], None),
        Step::Clock { who: 1, days: 400 },
        write(1, "fund_targets", &[], None),
    ]);
    assert!(trace.contains("w1: NothingToDo"), "{trace}");
}

/// A copy that is alone goes on while it joins another budget. What is queued by then leaves with the budget that
/// was here, and whoever joined is told where the list is.
#[test]
fn a_list_is_named_that_began_while_its_machine_joined() {
    let trace = holds(vec![
        connect(1, OTHER),
        Step::Revoke { on: 1 },
        Step::Wait(1000),
        // It has nothing to do. From here on an `offline.db` is shown, and nothing waits.
        write(1, "set_note", &[148, 150, 27, 118, 101, 219, 176, 27], None),
        Step::Fault {
            on: 1,
            kind: Kind::File,
            fate: Fate::Slow(200),
        },
        Step::Connect {
            on: 1,
            to: MAIN,
            replace: true,
            beside: true,
        },
        Step::Wait(100),
        write(1, "set_note", &[], None),
    ]);
    assert!(trace.contains("w0: NothingToDo"), "{trace}");
    let queued = trace.find("w1: Queued").expect(&trace);
    let joined = trace.rfind("one joins main: Some((200, Null))").unwrap();
    assert!(queued < joined, "{trace}");
}

/// The budget is damaged while a change is on its way, and nobody noticed that the main server is away. A new
/// file comes, and what waited is saved. From then on everybody is shown what the main server has (R48).
#[test]
fn nobody_is_left_with_an_offline_file_when_nothing_waits() {
    let way = |way| Step::Way { on: 1, way };
    let mut steps = vec![
        way(Way::Down),
        beside(write(1, "pin_category", &[], None)),
        loses(1, Loss::Spoilt { live: true }),
        way(Way::Open),
    ];
    holds(steps.clone());
    // Also what is made there later.
    let later = write(MAIN, "assign", &[], None);
    let looks = Step::Look { on: 1 };
    steps.extend([
        Step::Wait(6000),
        later,
        Step::Wait(6000),
        looks,
        Step::Wait(1000),
    ]);
    holds(steps);
}

/// The copy has an older file, and what waits was made on a version that the main server took back since.
#[test]
fn what_was_made_on_a_replaced_history_is_not_sent_on_an_older_file() {
    let puts = |on, rolls: &[u8]| write(on, "set_category", rolls, Some(0));
    let way = |way| Step::Way { on: 2, way };
    holds(vec![
        Step::BackUp { who: MAIN },
        write(MAIN, "assign", &[], None),
        Step::Wait(700),
        way(Way::Down),
        puts(
            2,
            &[
                67, 186, 67, 208, 197, 197, 14, 56, 213, 78, 6, 245, 13, 46, 46, 49,
            ],
        ),
        restore(MAIN),
        loses(2, Loss::Older),
        puts(
            MAIN,
            &[
                30, 8, 136, 143, 210, 26, 118, 252, 2, 159, 9, 80, 194, 250, 57, 17,
            ],
        ),
        way(Way::Open),
    ]);
}

/// R25, R44: a copy was further than a restored backup, and a change that waits there was made on what the backup
/// took away. Whoever keeps that is not asked about the other one.
#[test]
fn what_waits_on_what_a_backup_took_away_goes_with_it() {
    holds(vec![
        write(1, "edit_transaction", &[0, 246, 0, 0, 0, 0, 247], None),
        restore(MAIN),
        write(1, "set_loan", &[], None),
        write(2, "edit_transaction", &[0, 1, 1], None),
    ]);
}

/// An undo that balances adds a transaction. Its number is a guess for as long as it waits, and nobody has to say
/// what made that one when the history is replaced.
#[test]
fn an_undo_that_balances_is_known_in_another_history() {
    let balances = [110, 47, 145, 255, 170, 227, 89, 84, 197, 17, 179, 37, 214];
    let trace = holds(vec![
        write(2, "delete_transaction", &[], None),
        Step::Wait(700),
        Step::Way {
            on: 2,
            way: Way::Silent,
        },
        write(2, "undo", &balances, None),
        restore(MAIN),
    ]);
    assert!(trace.contains("\"choice\":\"balance\""), "{trace}");
}

/// R27: a copy says of the budget it has that there is nothing to do, and the next version of the log comes right
/// after that. What it said was right.
#[test]
fn the_log_comes_right_after_a_copy_had_nothing_to_do() {
    holds(vec![
        write(1, "move_money", &[0, 0, 0, 179], None),
        Step::Fault {
            on: 1,
            kind: Kind::File,
            fate: Fate::Twice(1000),
        },
        write(2, "assign", &[119, 0, 0, 71, 178], None),
    ]);
}
