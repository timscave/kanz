//! Two versions of Kanz that do not understand each other (R36). Hello comes through a relay that says
//! another data format than the one of the main server.

use std::thread;
use std::time::{Duration, Instant};

use kanz_commands::DATA_FORMAT;
use kanz_relay::{Does, Relay, Rule};
use serde_json::{Value, json};

use crate::pc::{Pc, until};
use crate::writing::{asked_for, lose, rows, times, two, with_key};

const HELLO: &str = "/v1/copy/hello";

/// Has the main server say that its format is this one.
fn says_format(relay: &Relay, format: i64) {
    let [now, other] = [DATA_FORMAT, format].map(|one| &*format!("\"format\":{one}").leak());
    relay.set([Rule::always(HELLO, Does::Says(now, other))]);
}

/// A change waits while the two do not understand each other. Whatever is asked of the copy, no change
/// goes and nothing of the main server comes, and the copy says which computer to update.
fn waits(main: &Pc, copy: &Pc, relay: &Relay, format: i64, text: &str) {
    lose(main, copy, relay, &with_key(30, "waits"), false);
    let before = copy.get("/v1/snapshot");
    main.assign(1);
    says_format(relay, format);
    relay.open();
    let came = relay.passed().len();
    let sync = copy.sync_now();
    assert_eq!(copy.state(), "needs_attention other_format");
    let said = [&sync["text"], &sync["next"]]
        .map(Value::to_string)
        .join(" ");
    assert!(said.contains(text), "{said}");
    assert_eq!(sync["queued"], 1);

    // It is asked again, by the caller of the change too, and gets no further than hello.
    let (status, answer) = copy.ask("POST", "/v1/assign", &with_key(30, "waits"));
    assert_eq!((status, &answer["queued"]), (200, &json!(true)), "{answer}");
    copy.sync_now();
    let passed = relay.passed();
    let passed: Vec<_> = passed[came..].iter().map(|one| &one.line).collect();
    assert!(passed.len() >= 2, "{passed:?}");
    assert!(passed.iter().all(|line| line.contains(HELLO)), "{passed:?}");
    assert_eq!(rows(copy), ["sent"]);
    assert_eq!(times(main, "waits"), 0);
    // The budget is there to look at, as it was.
    assert_eq!(copy.get("/v1/snapshot"), before);
}

/// It was sent once, and nobody did anything for it.
fn is_sent(main: &Pc, copy: &Pc) {
    let begun = Instant::now();
    while rows(copy) != ["saved"] {
        // It tries every 30 seconds.
        assert!(begun.elapsed() < Duration::from_secs(45), "{}", copy.sync());
        thread::sleep(Duration::from_millis(50));
    }
    copy.gets_all_of(main);
    until("it is connected", || copy.state() == "connected");
    assert_eq!(times(main, "waits"), 1);
    copy.is_like(main);
}

/// The copy is behind. When it was updated its program starts, and so it asks at once.
#[test]
fn a_copy_that_is_behind_sends_what_waits_once_it_was_updated() {
    let (main, mut copy, relay) = two();
    let text = "Update Kanz on this computer.";
    waits(&main, &copy, &relay, DATA_FORMAT + 1, text);
    copy.stop();
    relay.set([]);
    copy.start();
    is_sent(&main, &copy);
}

/// The main server is behind. The copy finds out by itself that it was updated.
#[test]
fn a_copy_sends_what_waits_once_its_main_server_was_updated() {
    let (mut main, copy, relay) = two();
    let text = "Update Kanz on the main server.";
    waits(&main, &copy, &relay, DATA_FORMAT - 1, text);
    let hellos = asked_for(&relay, HELLO);
    main.stop();
    relay.set([]);
    main.start();
    relay.leads_to(main.network());
    is_sent(&main, &copy);
    assert_eq!(asked_for(&relay, HELLO), hellos + 1);
}
