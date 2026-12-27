//! The network between the two ends at any byte, goes silent and comes back.

use std::time::{Duration, Instant};

use kanz_relay::{Does, Relay, Rule};
use serde_json::{Value, json};

use crate::pc::{Pc, until};

const FILE: &str = "/v1/copy/file";
const LOG: &str = "/v1/copy/log";

/// How many requests of this kind came through.
pub fn asked_for(relay: &Relay, of: &str) -> usize {
    let all = relay.passed();
    all.iter().filter(|one| one.line.contains(of)).count()
}

/// How many bytes the last answer to this request had.
fn passed(relay: &Relay, of: &str) -> u64 {
    let all = relay.passed();
    let last = all.iter().rfind(|one| one.line.contains(of));
    last.expect("it was asked for").answered
}

/// Step 3: a download that is cut changes nothing here, and the next one comes whole.
#[test]
fn a_first_download_that_is_cut_anywhere_leaves_the_machine_as_it_was() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = Relay::start(main.network()).unwrap();
    let file = main.device_for(relay.address());
    let whole = {
        let other = Pc::empty();
        assert_eq!(other.connect_with(&file, false).0, 200);
        passed(&relay, FILE)
    };
    let (before, sync) = (copy.names("."), copy.sync());
    let near_the_ends = (0..50).chain(whole - 50..whole);
    let bytes = near_the_ends.chain((50..whole - 50).step_by(83));
    for bytes in bytes {
        relay.set([Rule::once(FILE, Does::CutsAfter(bytes))]);
        let (status, answer) = copy.connect_with(&file, false);
        assert_eq!(status, 409, "{bytes} of {whole}: {answer}");
        assert_eq!(answer["message"], "The main server does not answer.");
        assert_eq!(copy.names("."), before);
    }
    assert_eq!(copy.sync(), sync);
    assert_eq!(copy.connect_with(&file, false).0, 200);
    copy.is_like(&main);
}

/// Hello decides everything, so half of one decides nothing.
#[test]
fn a_hello_that_is_cut_is_silence() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = Relay::start(main.network()).unwrap();
    let file = main.device_for(relay.address());
    relay.set([Rule::always("/v1/copy/hello", Does::CutsAfter(0))]);
    assert_eq!(copy.connect_with(&file, false).0, 409);
    relay.set([]);
    assert_eq!(copy.connect_with(&file, false).0, 200);
    let whole = passed(&relay, "/v1/copy/hello");
    for bytes in 0..whole {
        relay.set([Rule::always("/v1/copy/hello", Does::CutsAfter(bytes))]);
        relay.cut();
        until("it is offline", || copy.sync_now()["state"] == "offline");
    }
    relay.set([]);
    assert_eq!(copy.sync_now()["state"], "connected");
}

/// R11: what came of the log before a cut is there, whole changes only, and the rest comes after it.
#[test]
fn a_log_that_is_cut_anywhere_goes_on_where_it_was() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let mut bytes = 0;
    loop {
        relay.close();
        for add in 1..=3 {
            main.assign(add);
        }
        let before = copy.version();
        relay.set([Rule::once(LOG, Does::CutsAfter(bytes))]);
        relay.open();
        // Whoever sees this fail wants to know how the copy stood. One try takes long on a slow disk (#210).
        let begun = Instant::now();
        let mut tries = Vec::new();
        while copy.version() < before + 3 {
            let late = begun.elapsed() > Duration::from_secs(20);
            let last = |all: usize| all.saturating_sub(8);
            let passed = relay.passed();
            assert!(
                !late,
                "never the changes, cut at {bytes}. {} tries, the last: {:#?}. The relay passed: {:#?}",
                tries.len(),
                &tries[last(tries.len())..],
                &passed[last(passed.len())..]
            );
            let sync = copy.sync_now();
            tries.push((begun.elapsed(), sync["state"].clone(), copy.version()));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(copy.version(), before + 3);
        copy.adds_up();
        let first = relay.passed();
        let mut logs = first.iter().filter(|one| one.line.contains(LOG)).rev();
        let is_cut = logs.any(|one| one.answered == bytes);
        if !is_cut && bytes > 0 {
            break;
        }
        bytes += 29;
    }
    assert!(bytes > 1000, "{bytes}");
    copy.is_like(&main);
}

/// R11: whatever cuts every log is no main server that started again. It is asked with a pause, the copy
/// says that it is behind, and what came of a change is no part of the budget.
#[test]
fn a_log_that_never_gets_through_is_offline_and_asked_for_slowly() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    // Before it is answered, and in the middle of the first change.
    for (bytes, is_answered) in [(0, false), (40, false), (300, true), (900, true)] {
        assert_eq!(copy.sync_now()["state"], "connected");
        // It hears a beat, so nothing is counted from before.
        std::thread::sleep(Duration::from_millis(1500));
        let before = copy.version();
        relay.close();
        main.assign(1);
        relay.set([Rule::always(LOG, Does::CutsAfter(bytes))]);
        let (logs, hellos) = (asked_for(&relay, LOG), asked_for(&relay, "/v1/copy/hello"));
        relay.open();
        let offline = until("it is offline", || copy.state() == "offline");
        // Four logs that began, with a quarter of a second between two. One that is not even answered is
        // silence.
        let least = if is_answered { 700 } else { 0 };
        assert!(offline > Duration::from_millis(least), "{offline:?}");
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(passed(&relay, LOG), bytes);
        assert_eq!(copy.version(), before);
        for (what, asked) in [
            ("logs", asked_for(&relay, LOG) - logs),
            ("hellos", asked_for(&relay, "/v1/copy/hello") - hellos),
        ] {
            assert!((2..15).contains(&asked), "{asked} {what} at {bytes}");
        }
        relay.set([]);
        assert_eq!(copy.sync_now()["state"], "connected");
        copy.gets_all_of(&main);
    }
    copy.is_like(&main);
}

/// Step 5: three seconds of silence are the end of a connection, and it tries again by itself.
#[test]
fn a_main_server_that_goes_silent_is_offline_until_it_comes_back() {
    let (main, copy) = (Pc::with_the_sample(), Pc::empty());
    let relay = copy.follow(&main);
    let mut events = copy.events();
    // Whoever connects is answered a moment before everybody else hears of it.
    let is_connected =
        |(name, data): &(String, Value)| name == "sync" && data["state"] == "connected";
    assert!(events.any(|one| is_connected(&one)));
    relay.hold();
    let silent = until("it is offline", || copy.state() == "offline");
    let seconds = Duration::from_secs;
    assert!(silent > seconds(2) && silent < seconds(5), "{silent:?}");
    let sync = copy.sync();
    assert_eq!(sync["text"], "Offline");
    assert_eq!(sync["synced"]["version"], copy.version());
    assert_eq!(copy.get("/v1/overview"), main.get("/v1/overview"));

    main.assign(3);
    relay.open();
    let back = copy.gets_all_of(&main);
    assert!(back < seconds(3), "{back:?}");
    until("it is connected", || copy.state() == "connected");
    let mut states = Vec::new();
    while states.last().is_none_or(|last| last != "connected") {
        let (name, data) = events.next().unwrap();
        if name == "sync" {
            states.push(data["state"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(states, ["offline", "syncing", "connected"]);
}

/// Whoever restarts the main server closes the connection for a moment. Nobody has to hear of that.
#[test]
fn a_main_server_that_starts_again_is_not_offline() {
    let (mut main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let mut events = copy.events();
    for _ in 0..3 {
        relay.close();
        main.stop();
        main.start();
        relay.leads_to(main.network());
        relay.open();
        main.assign(5);
        copy.gets_all_of(&main);
    }
    assert_eq!(copy.state(), "connected");
    let mut changes = 0;
    while changes < 3 {
        let (name, data) = events.next().unwrap();
        changes += usize::from(name == "change");
        assert!(name != "sync" || data["state"] == "connected", "{data}");
    }
}

/// R52: a copy that lost its budget says so and gets it again, and a cut on the way changes nothing.
#[test]
fn a_budget_that_is_lost_comes_again() {
    let (main, mut copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    copy.stop();
    for name in ["kanz.db", "kanz.db-wal", "kanz.db-shm"] {
        let _ = std::fs::remove_file(copy.file(name));
    }
    relay.close();
    copy.start();
    main.assign(7);
    let (status, answer) = copy.ask("GET", "/v1/overview", &json!(null));
    assert_eq!(status, 503, "{answer}");
    assert_eq!(answer["code"], "no_budget");
    assert_eq!(answer["message"], "The budget is not on this computer yet.");
    let sync = copy.sync();
    assert_eq!(sync["state"], "offline", "{sync}");
    let (status, answer) = copy.ask("DELETE", "/v1/sync/main", &json!(null));
    assert_eq!(status, 503, "{answer}");

    relay.open();
    for bytes in [0, 1, 500, 2000, 5000] {
        relay.set([Rule::once(FILE, Does::CutsAfter(bytes))]);
        assert_eq!(copy.sync_now()["state"], "offline");
        assert_eq!(copy.ask("GET", "/v1/overview", &json!(null)).0, 503);
    }
    assert_eq!(copy.sync_now()["state"], "connected");
    copy.is_like(&main);
    main.assign(8);
    copy.gets_all_of(&main);
}
