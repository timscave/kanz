//! `kanz.db` of a copy is lost while an `offline.db` is served, which is the last whole budget on the computer
//! then. It is kept, and the person hears of it in one set of words: in the state, in the events, in the status
//! and in a refusal (R2 and R4).

use kanz_relay::Relay;
use kanz_store::{can_be_read, open_reader};
use serde_json::{Value, json};

use crate::alone::{assigned, goes_away, is_in_sync, queues};
use crate::damaged::{spoil, spoil_all};
use crate::joining::refusal;
use crate::pc::{Pc, log_of, until};
use crate::trouble::revoke_all;
use crate::writing::{ASSIGN, times, with_key};

const TEXT: &str = "Offline, 2 changes queued, and the budget file here is damaged";

/// What is said of two changes and a budget that is damaged. `kept` is the name of the whole one.
fn says(copy: &Pc, kept: &str) -> String {
    format!(
        "The budget file on this computer is damaged. The 2 changes that wait are safe, and a new file \
         comes by itself once this computer syncs again. A whole one is kept in {}.",
        copy.file(kept).display()
    )
}

/// The names of the files that were kept.
fn kept(copy: &Pc) -> Vec<String> {
    let is_kept = |name: &String| name.starts_with("offline-");
    copy.names(".").into_iter().filter(is_kept).collect()
}

/// `text` and `next` of the state.
fn told(sync: &Value) -> (String, String) {
    let of = |name: &str| sync[name].as_str().unwrap_or_default().to_owned();
    (of("text"), of("next"))
}

/// A copy of a small budget, whose main server is away.
fn alone() -> (Pc, Pc, Relay) {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    goes_away(&copy, &relay);
    (main, copy, relay)
}

/// The same with two changes that wait, and what it shows.
fn alone_with_two() -> (Pc, Pc, Relay, i64) {
    let (main, copy, relay) = alone();
    queues(&copy, "POST", ASSIGN, &with_key(5, "one"));
    queues(&copy, "POST", ASSIGN, &with_key(2, "two"));
    let shown = assigned(&copy);
    (main, copy, relay, shown)
}

/// The whole of it: it is said while the copy goes on, a start keeps what is whole and says where, no later
/// start touches that, and the budget comes again with the main server.
#[test]
fn a_lost_budget_is_told_and_the_last_whole_one_is_kept() {
    let (main, mut copy, relay, shown) = alone_with_two();
    assert_eq!(copy.sync()["next"], Value::Null);
    assert!(copy.get("/v1/admin/status").get("damage").is_none());
    let mut events = copy.events();
    spoil_all(&copy, "kanz.db");
    // Nobody asks, and the page hears of it.
    let heard = events.find(|(name, sync)| name == "sync" && sync["next"].is_string());
    let expected = (TEXT.to_owned(), says(&copy, "offline.db"));
    assert_eq!(told(&heard.unwrap().1), expected);
    drop(events);
    assert_eq!(told(&copy.sync()), expected);
    assert_eq!(copy.sync()["state"], "offline", "nobody has to do anything");
    let status = copy.get("/v1/admin/status");
    assert_eq!(status["damage"], json!(expected.1));
    assert_ne!(status["file_version"], 0, "a budget is shown");
    let refused = copy.ask("DELETE", "/v1/sync/main", &json!({"even_if_queued": true}));
    assert_eq!(refusal(&refused).0, "no_budget");
    let next = refused.1["next"].as_str().unwrap();
    assert!(next.ends_with(&expected.1), "{next}");
    // What is shown is whole, and goes on.
    queues(&copy, "POST", ASSIGN, &with_key(3, "three"));
    assert_eq!(assigned(&copy), shown + 3);
    let versions = log_of(&copy.file("offline.db")).len();

    let mut first = None;
    for _ in 0..2 {
        copy.stop();
        copy.start();
        let [name] = &kept(&copy)[..] else {
            panic!("{:?}", copy.names("."))
        };
        assert_eq!(first.get_or_insert(name.clone()), name);
        assert!(!copy.file("offline.db").exists());
        assert!(can_be_read(&copy.file(name)).unwrap());
        assert_eq!(log_of(&copy.file(name)).len(), versions);
        let expected = says(&copy, name).replace("The 2 changes", "The 3 changes");
        let text = TEXT.replace('2', "3");
        assert_eq!(told(&copy.sync()), (text, expected.clone()));
        let status = copy.get("/v1/admin/status");
        assert_eq!(status["damage"], json!(expected));
        assert_eq!(status["file_version"], 0);
        assert!(!status["backups"].to_string().contains("offline"));
        let refused = copy.ask("GET", "/v1/overview", &Value::Null);
        assert_eq!(refusal(&refused).0, "no_budget");
        assert_eq!(refused.1["next"], json!(expected));
    }

    is_in_sync(&main, &copy, &relay);
    assert_eq!(assigned(&main), shown + 3);
    assert_eq!(["one", "two", "three"].map(|key| times(&main, key)), [1; 3]);
    assert_eq!(told(&copy.sync()), ("Up to date".to_owned(), String::new()));
    assert!(copy.get("/v1/admin/status").get("damage").is_none());
    assert_eq!(
        kept(&copy),
        [first.unwrap()],
        "it is for a person to remove"
    );
}

/// The words stay true when somebody has to do something too, with a budget that is shown and without one.
#[test]
fn a_lost_budget_is_told_beside_what_a_person_has_to_do() {
    let (main, mut copy, relay, _) = alone_with_two();
    revoke_all(&main);
    relay.open();
    until("it is revoked", || copy.sync()["reason"] == "revoked");
    spoil_all(&copy, "kanz.db");
    let asks =
        "Make a new file on the main server with `kanz devices add`, and connect again with it.";
    let lost = says(&copy, "offline.db");
    let next = format!("{asks} What you change meanwhile is kept here. {lost}");
    until("it says so", || copy.sync()["next"] == json!(next));
    assert_eq!(copy.sync()["text"], "This computer has lost its access");
    copy.stop();
    copy.start();
    let lost = says(&copy, &kept(&copy)[0]);
    let next = format!("{asks} No change can be made here until the budget is here. {lost}");
    until("it says so", || copy.sync()["next"] == json!(next));

    let file = main.device_for(relay.address());
    let (status, answer) = copy.connect_with(&file, false);
    assert_eq!(status, 200, "{answer}");
    is_in_sync(&main, &copy, &relay);
    assert_eq!((times(&main, "one"), times(&main, "two")), (1, 1));
}

/// Nothing waits and nothing whole is left, so nothing is said of either.
#[test]
fn a_lost_budget_without_a_queue_promises_nothing() {
    let (main, mut copy, relay) = alone();
    std::fs::remove_file(copy.budget()).unwrap();
    let says = "The budget file on this computer is gone. A new one comes by itself once this computer syncs \
                again.";
    let text = "Offline, and the budget file here is gone";
    let expected = (text.to_owned(), says.to_owned());
    for _ in 0..2 {
        assert_eq!(told(&copy.sync()), expected);
        assert_eq!(copy.get("/v1/admin/status")["damage"], json!(says));
        copy.stop();
        copy.start();
    }
    assert!(kept(&copy).is_empty());
    is_in_sync(&main, &copy, &relay);
}

/// A change is in the queue that the `offline.db` does not have, and `kanz.db` is lost, so no other one can be
/// made. The whole one goes on being shown. A new change would be planned without the one before it, so it is
/// refused, with the same words.
#[test]
fn the_last_whole_budget_is_shown_until_another_one_can_be_made() {
    let (main, copy, relay) = alone();
    queues(&copy, "POST", ASSIGN, &with_key(5, "one"));
    let (shown, opened) = (assigned(&copy), copy.opened());
    spoil_all(&copy, "kanz.db");
    let offline = rusqlite::Connection::open(copy.file("offline.db")).unwrap();
    let full = "CREATE TRIGGER is_full BEFORE INSERT ON changes
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END";
    offline.execute_batch(full).unwrap();
    let (status, answer) = copy.ask("POST", ASSIGN, &with_key(2, "two"));
    assert_eq!((status, &answer["change"]), (200, &Value::Null), "{answer}");
    offline.execute_batch("DROP TRIGGER is_full").unwrap();
    drop(offline);

    for _ in 0..2 {
        let refused = copy.ask("POST", ASSIGN, &with_key(1, "three"));
        assert_eq!(refusal(&refused).0, "no_budget", "{}", refused.1);
        assert_eq!(refused.1["next"], json!(says(&copy, "offline.db")));
        copy.sync_now();
        assert_eq!((assigned(&copy), copy.opened()), (shown, opened.clone()));
        assert_eq!(copy.state(), "offline");
    }
    is_in_sync(&main, &copy, &relay);
    assert_eq!(assigned(&main), shown + 2);
    assert_eq!(
        ["one", "two", "three"].map(|key| times(&main, key)),
        [1, 1, 0]
    );
}

/// Another budget takes the place of the lost one. The last whole one of the first budget is there all the same,
/// and nobody hears of it where it has nothing to do with the budget.
fn another_budget_comes(is_started_again: bool) {
    let (_main, mut copy, _relay, _) = alone_with_two();
    spoil_all(&copy, "kanz.db");
    if is_started_again {
        copy.stop();
        copy.start();
    }
    let other = Pc::empty();
    other.set_up("Savings");
    let file = other.device_for(other.network());
    let refused = copy.connect_with(&file, false);
    assert_eq!(refusal(&refused).0, "needs_choice", "{}", refused.1);
    let (status, answer) = copy.connect_with(&file, true);
    assert_eq!(status, 200, "{answer}");
    copy.is_like(&other);
    let [name] = &kept(&copy)[..] else {
        panic!("{:?}", copy.names("."))
    };
    let whole = open_reader(&copy.file(name)).unwrap();
    let assigned = "SELECT count(*) FROM applications WHERE idempotency_key LIKE '%/one'
             OR idempotency_key LIKE '%/two'";
    let count: i64 = whole.query_row(assigned, [], |row| row.get(0)).unwrap();
    assert_eq!(count, 2);

    // The one that is lost now is another budget.
    goes_away_from(&copy, other);
    spoil(&copy.budget());
    until("it is lost", || copy.sync()["next"].is_string());
    let next = copy.sync()["next"].as_str().unwrap().to_owned();
    assert!(!next.contains("kept"), "{next}");
}

#[test]
fn another_budget_leaves_the_last_whole_one_that_was_shown() {
    another_budget_comes(false);
}

#[test]
fn another_budget_leaves_the_last_whole_one_that_a_start_kept() {
    another_budget_comes(true);
}

fn goes_away_from(copy: &Pc, mut main: Pc) {
    main.stop();
    until("it is offline", || copy.state() == "offline");
}
