//! The copy is a laptop: it sleeps. The clocks that measure how long something took stand still
//! meanwhile, and a person decides by "last synced" whether to trust the figures.

use std::time::Duration;

use kanz_relay::Relay;
use serde_json::Value;

use crate::cuts::asked_for;
use crate::pc::{NOW, Pc, until};

const NIGHT: u32 = 9 * 3600;

/// When it last had everything, and how many seconds before a moment that was.
fn synced(sync: &Value, before: i64) -> (String, i64) {
    let when = &sync["synced"]["when"];
    let text = when["text"].as_str().unwrap().to_owned();
    (text, before - when["at"].as_i64().unwrap())
}

/// It was in sync at 09:12 and slept until 18:12. The main server has a change of the afternoon.
#[test]
fn a_copy_that_wakes_without_a_network_says_when_it_last_had_everything() {
    // Its connection was cut as it fell asleep, or it wakes with one that is dead.
    for close in [Relay::close, Relay::hold] {
        wakes_without_a_network(close);
    }
}

fn wakes_without_a_network(close: fn(&Relay)) {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    assert_eq!(synced(&copy.sync(), NOW), ("today at 09:12".to_owned(), 0));
    close(&relay);
    copy.clock.sleep(NIGHT);
    main.assign(5);
    until("it is offline", || copy.state() == "offline");
    let (text, seconds) = synced(&copy.sync(), NOW);
    // The clock of a test stands still while the seconds that it takes to notice go by.
    assert!((0..10).contains(&seconds), "{text}, {seconds}");
    assert!(
        text == "today at 09:12" || text == "today at 09:11",
        "{text}"
    );

    relay.open();
    assert_eq!(copy.sync_now()["state"], "connected");
    let now = NOW + i64::from(NIGHT);
    assert_eq!(synced(&copy.sync(), now), ("today at 18:12".to_owned(), 0));
}

/// The same without a sleep: the seconds of silence count too.
#[test]
fn a_copy_that_hears_nothing_was_synced_when_it_last_heard() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    relay.hold();
    until("it is offline", || copy.state() == "offline");
    let (_, seconds) = synced(&copy.sync(), NOW);
    assert!((2..10).contains(&seconds), "{seconds}");
}

/// Nobody has to wait for the silence of a connection that is dead since the night.
#[test]
fn a_copy_that_wakes_asks_at_once() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let hello = || asked_for(&relay, "/v1/copy/hello");
    let mut events = copy.events();
    let before = events.next().unwrap();
    // While it is connected. Nothing is cut, so nothing else would have it ask.
    let asked = hello();
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(hello(), asked);
    copy.clock.sleep(NIGHT);
    let woke = until("it says hello", || hello() > asked);
    assert!(woke < Duration::from_secs(3), "{woke:?}");
    until("it follows again", || {
        asked_for(&relay, "/v1/copy/log") == 2
    });
    main.assign(1);
    copy.gets_all_of(&main);
    let mut before_the_change = events.by_ref().take_while(|(name, _)| name != "change");
    assert!(
        before_the_change.all(|(_, told)| told["state"] == before.1["state"]),
        "nobody is told of it"
    );

    // While it is offline, and would wait for longer and longer.
    relay.close();
    until("it is offline", || copy.state() == "offline");
    std::thread::sleep(Duration::from_millis(3500));
    main.assign(1);
    relay.open();
    copy.clock.sleep(NIGHT);
    let back = copy.gets_all_of(&main);
    assert!(back < Duration::from_secs(3), "{back:?}");
}
