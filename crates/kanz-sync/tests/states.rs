//! The states of a copy against the table of `docs/architecture/sync.md`, and in any order of events.

use std::collections::BTreeSet;
use std::time::Duration;

use kanz_sync::states::{Do, Event, Kind, Machine, Place, Reason, SLOWEST, Side, State, Unfit};
use proptest::prelude::*;

const DESIGN: &str = include_str!("../../../docs/architecture/sync.md");

const REASONS: [Reason; 9] = [
    Reason::Revoked,
    Reason::OtherBudget,
    Reason::OtherFormat(Side::Here),
    Reason::OtherFormat(Side::There),
    Reason::Replaced,
    Reason::DiskFull(Side::Here),
    Reason::DiskFull(Side::There),
    Reason::Damaged,
    Reason::Unable,
];

/// Every form an event has. A new one is asked for here.
fn events(kind: Kind) -> Vec<Event> {
    match kind {
        Kind::Try => vec![Event::Try { asked: true }, Event::Try { asked: false }],
        Kind::Fits => vec![
            Event::Fits { is_here: true },
            Event::Fits { is_here: false },
        ],
        Kind::Unfit => vec![
            Event::Unfit(Unfit::OtherBudget),
            Event::Unfit(Unfit::OtherFormat(Side::Here)),
            Event::Unfit(Unfit::OtherFormat(Side::There)),
            Event::Unfit(Unfit::Replaced),
        ],
        Kind::Unauthorized => vec![Event::Unauthorized],
        Kind::Silent => vec![Event::Silent],
        Kind::Record => vec![Event::Record],
        Kind::Gap => vec![Event::Gap],
        Kind::Broken => vec![Event::Broken],
        Kind::Write => vec![Event::Write],
        Kind::Saved => vec![Event::Saved],
        Kind::Refused => vec![Event::Refused],
        Kind::Stale => vec![Event::Stale],
        Kind::Fault => vec![Event::Fault],
        Kind::Full => vec![Event::Full(Side::Here), Event::Full(Side::There)],
        Kind::Unable => vec![Event::Unable],
        Kind::Able => vec![Event::Able],
        Kind::Empty => vec![Event::Empty],
        Kind::Done => vec![Event::Done],
        Kind::Ahead => vec![Event::Ahead],
        Kind::Mine => vec![Event::Mine],
        Kind::Theirs => vec![Event::Theirs],
        Kind::Connect => vec![Event::Connect],
        Kind::Disconnect => vec![Event::Disconnect],
    }
}

/// A copy in each form a state has, brought there by events. A new state is asked for here.
fn copies(place: Place) -> Vec<Machine> {
    let copy = Machine::copy(Duration::ZERO);
    let after = |events: &[Event]| {
        let mut copy = copy.clone();
        for event in events {
            copy.on(*event, Duration::ZERO);
        }
        assert_eq!(copy.state().map(State::place), Some(place));
        copy
    };
    let fits = Event::Fits { is_here: true };
    match place {
        Place::Offline => vec![copy.clone(), after(&[Event::Try { asked: false }])],
        Place::Syncing => vec![after(&[fits]), after(&[Event::Connect])],
        Place::Connected => vec![after(&[fits, Event::Done])],
        Place::NeedsAttention => REASONS
            .into_iter()
            .map(|reason| match reason {
                Reason::Revoked => after(&[Event::Unauthorized]),
                Reason::OtherBudget => after(&[Event::Unfit(Unfit::OtherBudget)]),
                Reason::OtherFormat(side) => after(&[Event::Unfit(Unfit::OtherFormat(side))]),
                Reason::Replaced => after(&[Event::Unfit(Unfit::Replaced)]),
                Reason::DiskFull(side) => after(&[Event::Full(side)]),
                Reason::Damaged => after(&[fits, Event::Broken]),
                Reason::Unable => after(&[Event::Unable]),
            })
            .collect(),
    }
}

/// The table: a state, an event and the next state, which is `none` on a machine that is no copy any
/// more.
fn table() -> Vec<(String, String, String)> {
    let (_, table) = DESIGN
        .split_once("| State | Event | Next state | What is done |")
        .expect("the table is in sync.md");
    table
        .lines()
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .map(|line| {
            let mut cells = line.split('|').skip(1);
            let mut word = || cells.next().unwrap().trim().trim_matches('`').to_owned();
            let row = (word(), word(), word());
            assert!(!word().is_empty(), "nothing is said of {line}");
            row
        })
        .collect()
}

/// What `able` ends, which the table has in words.
fn is_of_the_disk_here(state: Option<State>) -> bool {
    let full = Reason::DiskFull(Side::Here);
    [full, Reason::Unable].contains(&match state {
        Some(State::NeedsAttention(reason)) => reason,
        _ => return false,
    })
}

#[test]
fn the_machine_does_what_the_table_says() {
    let table = table();
    let mut left: BTreeSet<_> = (table.iter())
        .map(|(state, event, _)| (state.as_str(), event.as_str()))
        .collect();
    assert_eq!(left.len(), table.len(), "a pair is in the table twice");
    for place in Place::ALL {
        for kind in Kind::ALL {
            let pair = (place.word(), kind.word());
            let row = table.iter().find(|row| (&*row.0, &*row.1) == pair);
            let (.., next) = row.unwrap_or_else(|| panic!("the table lacks {pair:?}"));
            left.remove(&pair);
            for copy in copies(*place) {
                for event in events(*kind) {
                    let mut copy = copy.clone();
                    let before = copy.state();
                    copy.on(event, Duration::ZERO);
                    if event == Event::Able && !is_of_the_disk_here(before) {
                        assert_eq!(copy.state(), before, "{event:?}");
                        continue;
                    }
                    let after = copy.state().map_or("none", |state| state.place().word());
                    assert_eq!(after, next, "{before:?} and {event:?}");
                }
            }
        }
    }
    assert!(left.is_empty(), "the machine does not know {left:?}");
}

/// The reasons are in the table of reasons, with whether each is tried again.
#[test]
fn a_reason_is_tried_again_when_the_table_says_so() {
    let (_, table) = DESIGN
        .split_once("| Reason of `needs_attention` | What to do | Tries by itself |")
        .expect("the reasons are in sync.md");
    let rows: Vec<_> = (table.lines().skip(2))
        .take_while(|line| line.starts_with('|'))
        .map(|line| {
            let cells: Vec<_> = line.split('|').map(str::trim).collect();
            (cells[1].trim_matches('`'), cells[3].starts_with("every 30"))
        })
        .collect();
    let mut left: BTreeSet<_> = rows.iter().map(|(reason, _)| *reason).collect();
    for copy in copies(Place::NeedsAttention) {
        let Some(State::NeedsAttention(reason)) = copy.state() else {
            panic!("{copy:?}");
        };
        let word = match reason {
            Reason::Revoked => "revoked",
            Reason::OtherBudget => "other_budget",
            Reason::OtherFormat(_) => "other_format",
            Reason::Replaced => "replaced",
            Reason::DiskFull(_) => "disk_full",
            Reason::Damaged => "damaged",
            Reason::Unable => "unable",
        };
        left.remove(word);
        let again = rows.iter().find(|row| row.0 == word).expect(word).1;
        assert_eq!(copy.next_try().is_some(), again, "{word}");
    }
    assert!(left.is_empty(), "the machine does not know {left:?}");
}

#[test]
fn the_tries_come_after_1_2_5_and_10_seconds_and_then_every_30() {
    let seconds = |of: &[u64]| {
        of.iter()
            .map(|one| Duration::from_secs(*one))
            .collect::<Vec<_>>()
    };
    let mut copy = Machine::copy(Duration::ZERO);
    let mut now = Duration::ZERO;
    let mut waits = |copy: &mut Machine, count: usize| -> Vec<Duration> {
        (0..count)
            .map(|_| {
                now = copy.next_try().unwrap();
                assert_eq!(copy.on(Event::Try { asked: false }, now), [Do::Hello]);
                assert_eq!(copy.on(Event::Silent, now), [Do::Close]);
                copy.next_try().unwrap() - now
            })
            .collect()
    };
    assert_eq!(waits(&mut copy, 7), seconds(&[1, 2, 5, 10, 30, 30, 30]));
    // The computer woke up, or somebody asked.
    copy.on(Event::Try { asked: true }, Duration::ZERO);
    copy.on(Event::Silent, Duration::ZERO);
    assert_eq!(copy.next_try(), Some(Duration::from_secs(1)));
    assert_eq!(waits(&mut copy, 1), seconds(&[2]));
    // A main server that says hello and nothing after it is not asked each second.
    copy.on(Event::Try { asked: false }, Duration::ZERO);
    copy.on(Event::Fits { is_here: true }, Duration::ZERO);
    copy.on(Event::Silent, Duration::ZERO);
    assert_eq!(copy.next_try(), Some(Duration::from_secs(5)));
    // One that was connected is.
    copy.on(Event::Fits { is_here: true }, Duration::ZERO);
    copy.on(Event::Done, Duration::ZERO);
    copy.on(Event::Silent, Duration::ZERO);
    assert_eq!(copy.next_try(), Some(Duration::from_secs(1)));
}

#[test]
fn a_file_is_downloaded_when_there_is_none_or_it_does_not_follow() {
    let mut copy = Machine::copy(Duration::ZERO);
    assert_eq!(
        copy.on(Event::Fits { is_here: false }, Duration::ZERO),
        [Do::Download]
    );
    assert_eq!(copy.on(Event::Done, Duration::ZERO), []);
    assert_eq!(
        copy.on(Event::Gap, Duration::ZERO),
        [Do::Close, Do::Download]
    );
    assert_eq!(copy.state(), Some(State::Syncing));
    let mut copy = Machine::copy(Duration::ZERO);
    assert_eq!(
        copy.on(Event::Fits { is_here: true }, Duration::ZERO),
        [Do::Follow]
    );
}

/// What it asked is closed with the rest, so nothing is under way once it is connected.
#[test]
fn a_gap_before_hello_is_answered_leaves_nothing_to_wait_for() {
    let mut copy = Machine::main();
    for event in [Event::Connect, Event::Gap, Event::Done] {
        assert!(!copy.is_trying() || event != Event::Connect);
        copy.on(event, Duration::ZERO);
    }
    assert_eq!(copy.state(), Some(State::Connected));
    assert!(!copy.is_trying());
}

#[test]
fn a_main_server_does_nothing_until_it_is_connected() {
    for event in Kind::ALL.iter().flat_map(|kind| events(*kind)) {
        let mut machine = Machine::main();
        let done = machine.on(event, Duration::ZERO);
        if event == Event::Connect {
            assert_eq!(done, [Do::Close, Do::Hello]);
            assert_eq!(machine.state(), Some(State::Syncing));
        } else {
            assert_eq!((machine, done), (Machine::main(), vec![]), "{event:?}");
        }
    }
}

fn any_event() -> impl Strategy<Value = Event> {
    let all: Vec<_> = Kind::ALL.iter().flat_map(|kind| events(*kind)).collect();
    prop::sample::select(all)
}

/// Whether something is under way that brings the next event, whatever happens to it.
fn goes_on(copy: &Machine, open: bool) -> bool {
    match copy.state() {
        None => true,
        Some(State::Connected | State::Syncing) => open,
        Some(State::Offline) => open || copy.next_try().is_some(),
        // Only a person can end this one.
        Some(State::NeedsAttention(Reason::Revoked)) => open || copy.next_try().is_none(),
        Some(State::NeedsAttention(_)) => open || copy.next_try().is_some(),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    /// Every event has an answer in every state, in any order. The copy never waits for something that
    /// does not come, and keeps nothing open that it gave up.
    #[test]
    fn any_order_of_events_has_an_answer(
        steps in prop::collection::vec((any_event(), 0..40_000_u64), 1..80)
    ) {
        let mut now = Duration::ZERO;
        let mut copy = Machine::copy(now);
        // Whether anything is open to the main server or was asked of it.
        let mut open = false;
        for (event, later) in steps {
            now += Duration::from_millis(later);
            let before = copy.state();
            let done = copy.on(event, now);
            // What ended with this event is not under way any more, unless it goes on.
            match event {
                Event::Fits { .. } | Event::Unfit(_) | Event::Unauthorized | Event::Silent => {
                    open = false;
                }
                _ => {}
            }
            for one in &done {
                open = *one != Do::Close;
            }
            let after = copy.state();
            prop_assert!(
                goes_on(&copy, open),
                "{before:?} and {event:?} lead to {copy:?}, where nothing happens any more"
            );
            let is_idle = matches!(after, Some(State::Offline | State::NeedsAttention(_)));
            if is_idle && before.map(State::place) != after.map(State::place) {
                prop_assert_eq!(&done, &[Do::Close], "{:?} and {:?}", before, event);
            }
            if let Some(next) = copy.next_try() {
                prop_assert!(is_idle, "{copy:?} tries and is connected");
                prop_assert!(next <= now + SLOWEST, "{copy:?} waits for too long");
            }
        }
        // Whatever happened, a main server that answers again is enough.
        if copy.state().is_some() {
            copy.on(Event::Silent, now);
            let asked = copy.state() == Some(State::NeedsAttention(Reason::Revoked));
            if let Some(next) = copy.next_try() {
                now = now.max(next);
            }
            prop_assert_eq!(copy.on(Event::Try { asked }, now), &[Do::Hello]);
            prop_assert!(copy.is_trying());
            copy.on(Event::Fits { is_here: true }, now);
            copy.on(Event::Done, now);
            prop_assert_eq!(copy.state(), Some(State::Connected));
            prop_assert!(!copy.is_trying());
        }
    }
}
