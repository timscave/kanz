//! A copy goes on while its main server is away. What is changed then is queued and made on an
//! `offline.db`, and all of it is on the main server later (R1, R2, R12, R13, R20, R31, R46 to R51).

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::net::TcpStream;
use std::path::Path;
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use kanz_relay::{Does, Relay, Rule};
use kanz_store::{Numbers, REAL_NUMBERS_END};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::cuts::asked_for;
use crate::damaged::{spoil, spoil_all};
use crate::joining::refusal;
use crate::over::SetsAtTheEnd;
use crate::pc::{Pc, TOKEN, log_of, until};
use crate::trouble::revoke_all;
use crate::writing::{ASSIGN, keys, lose, rows, times, two, with_key};

const LOG: &str = "/v1/copy/log";

/// Makes a change that the main server does not have yet.
pub fn queues(pc: &Pc, method: &str, path: &str, body: &Value) -> Value {
    let (status, answer) = pc.ask(method, path, body);
    assert_eq!(status, 200, "{path} {body}: {answer}");
    assert_eq!(answer["queued"], true, "{path} {body}: {answer}");
    let change = answer["change"].as_i64();
    assert!(change >= Some(Numbers::TEMPORARY.change), "{answer}");
    answer
}

/// Has each part of what the main server answers come a second later. The log alone says what is over.
fn late(of: &str) -> Rule {
    Rule::always(of, Does::Waits(Duration::from_secs(1)))
}

pub fn goes_away(copy: &Pc, relay: &Relay) {
    relay.close();
    until("it is offline", || copy.state() == "offline");
}

/// What is assigned to Groceries in the budget that is served.
pub fn assigned(pc: &Pc) -> i64 {
    let found = pc.get("/v1/categories/Groceries");
    found["category"]["assigned"]["milli"].as_i64().unwrap() / 1000
}

/// The budget as a client gets it, without what is new each time a file is served.
fn shown(pc: &Pc) -> (Value, Value) {
    let mut snapshot = pc.get("/v1/snapshot");
    snapshot["version"].take();
    snapshot["snapshot"]["version"].take();
    (snapshot, pc.get("/v1/changes?limit=20"))
}

/// Where two of them differ.
fn differs(one: &Value, other: &Value, at: &str, all: &mut Vec<String>) {
    match (one, other) {
        (Value::Object(one), Value::Object(other)) if one.keys().eq(other.keys()) => {
            for (name, value) in one {
                differs(value, &other[name], &format!("{at}/{name}"), all);
            }
        }
        (Value::Array(one), Value::Array(other)) if one.len() == other.len() => {
            for (place, (one, other)) in one.iter().zip(other).enumerate() {
                differs(one, other, &format!("{at}/{place}"), all);
            }
        }
        _ if one == other => {}
        _ => all.push(format!("{at}: {one} and {other}")),
    }
}

fn are_the_same(one: &(Value, Value), other: &(Value, Value)) {
    let mut all = Vec::new();
    differs(&one.0, &other.0, "snapshot", &mut all);
    differs(&one.1, &other.1, "history", &mut all);
    assert!(all.is_empty(), "{all:#?}");
}

fn biggest(value: &Value) -> i64 {
    match value {
        Value::Number(number) => number.as_i64().unwrap_or(0),
        Value::Array(all) => all.iter().map(biggest).max().unwrap_or(0),
        Value::Object(fields) => fields.values().map(biggest).max().unwrap_or(0),
        _ => 0,
    }
}

/// R1: no figure of the sample is as large as a temporary number.
fn has_real_numbers(pc: &Pc) {
    for line in pc.log() {
        let one: Value = serde_json::from_str(&line).unwrap();
        assert!(biggest(&one) <= REAL_NUMBERS_END, "{line}");
    }
}

/// R4, R12: the budget is lost while a change is on its way, and the one that comes cannot be opened, since a
/// folder has the name of the `offline.db`. The change is in the queue all the same, and its caller hears that
/// and nothing of the file. Whoever hears that it went wrong makes it a second time.
#[test]
fn a_change_is_queued_also_when_no_budget_can_be_opened() {
    let (main, copy, relay) = two();
    let before = copy.version();
    relay.set([Rule::once(ASSIGN, Does::Loses)]);
    let in_the_way = copy.file("offline.db");
    let (status, told) = thread::scope(|scope| {
        let first = scope.spawn(|| copy.ask("POST", ASSIGN, &with_key(30, "first")));
        until("it is on its way", || rows(&copy) == ["sent"]);
        std::fs::create_dir_all(in_the_way.join("x")).unwrap();
        spoil_all(&copy, "kanz.db");
        relay.cut();
        first.join().unwrap()
    });
    assert_eq!(status, 200, "{told}");
    assert_eq!(told["did"], "Assigned 30.00 to Groceries", "{told}");
    assert_eq!(told["queued"], true, "{told}");
    assert_eq!(
        (&told["change"], &told["undo"]),
        (&Value::Null, &Value::Null),
        "{told}"
    );
    assert_eq!(told["version"], before, "{told}");

    // Without the folder the budget is there again, and has it once.
    std::fs::remove_dir_all(&in_the_way).unwrap();
    until("the budget is here", || {
        copy.ask("GET", "/v1/snapshot", &Value::Null).0 == 200
    });
    is_in_sync(&main, &copy, &relay);
    let (status, again) = copy.ask("POST", ASSIGN, &with_key(30, "first"));
    assert_eq!((status, &again["did"]), (200, &told["did"]), "{again}");
    assert!(again["change"].is_i64(), "{again}");
    assert_eq!(times(&main, "first"), 1);
}

/// The main server is there again, and gets everything.
pub fn is_in_sync(main: &Pc, copy: &Pc, relay: &Relay) {
    relay.open();
    copy.sync_now();
    until("it is up to date", || copy.state() == "connected");
    let rows = rows(copy);
    assert!(rows.iter().all(|one| one == "saved"), "{rows:?}");
    assert!(!copy.file("offline.db").exists());
    copy.gets_all_of(main);
    copy.is_like(main);
    has_real_numbers(main);
}

/// R2, R16, R20, R46, R48, R50: all that a person does in a day. It is there after a restart, and on the
/// main server once that is back.
#[test]
fn a_copy_goes_on_alone_and_is_like_its_main_server_later() {
    let (main, mut copy, relay) = two();
    let opened = copy.opened();
    let is_the_end = |events: &mut dyn Iterator<Item = (String, Value)>| events.last().unwrap().0;
    let mut events = copy.events();
    goes_away(&copy, &relay);
    // Whoever only looks pays nothing.
    copy.get("/v1/overview");
    assert_eq!(copy.opened(), opened);
    assert!(!copy.file("offline.db").exists());

    let before = assigned(&copy);
    let first = queues(&copy, "POST", ASSIGN, &with_key(25, "first"));
    assert_eq!(first["did"], "Assigned 25.00 to Groceries");
    assert_eq!(assigned(&copy), before + 25);
    assert_eq!(
        is_the_end(&mut events),
        "restart",
        "the page loads it again"
    );
    let of_the_copy = copy.opened();
    let history = |opened: &str| opened.split_once('-').unwrap().0.to_owned();
    assert_eq!(history(&of_the_copy), history(&opened));
    assert_ne!(of_the_copy, opened);

    let group = copy.get("/v1/setup")["groups"][0]["id"].clone();
    let add = json!({"action": "add", "what": "category", "name": "Picnics", "group": group});
    let picnics = queues(&copy, "POST", "/v1/setup", &add)["record"].clone();
    assert!(picnics.as_i64() > Some(REAL_NUMBERS_END));
    queues(
        &copy,
        "POST",
        ASSIGN,
        &json!({"category": picnics, "add": 40}),
    );
    let bought =
        json!({"amount": 12, "title": "Bakery", "category": picnics, "account": "Current"});
    let bought = queues(&copy, "POST", "/v1/transactions", &bought);
    let path = format!("/v1/transactions/{}", bought["record"]);
    queues(&copy, "PATCH", &path, &json!({"title": "Baker"}));
    let undone = queues(
        &copy,
        "POST",
        "/v1/undo",
        &json!({"change": first["change"]}),
    );
    assert_eq!(undone["change"], first["change"]);
    assert_eq!(assigned(&copy), before);
    queues(&copy, "POST", "/v1/redo", &json!({}));
    let sync = copy.sync();
    assert_eq!(sync["text"], "Offline, 7 changes queued", "{sync}");
    assert_eq!(rows(&copy), ["queued"; 7]);
    let made = shown(&copy);
    let queued = made.1["changes"].as_array().unwrap().iter();
    assert_eq!(queued.filter(|one| one["queued"] == true).count(), 5);

    // Nothing of it is in the budget as the main server has it.
    assert_eq!(copy.log(), main.log());
    has_real_numbers(&copy);

    copy.stop();
    copy.start();
    are_the_same(&shown(&copy), &made);
    assert_eq!(rows(&copy), ["queued"; 7]);

    let mut events = copy.events();
    is_in_sync(&main, &copy, &relay);
    assert_eq!(is_the_end(&mut events), "restart");
    assert_eq!(assigned(&copy), before + 25);
    // Whoever still has the number from then means the same one (R22).
    let detail = copy.get(&format!("/v1/changes/{}", bought["change"]));
    let real = &detail["change"];
    assert_eq!(real["did"], bought["did"], "{detail}");
    assert!(real["id"].as_i64() <= Some(REAL_NUMBERS_END), "{detail}");
    let later = json!({"category": picnics, "add": 1});
    let (status, later) = copy.ask("POST", ASSIGN, &later);
    assert_eq!(status, 200, "{later}");
    assert_eq!(later["did"], "Assigned 1.00 to Picnics");
    assert!(later.get("queued").is_none(), "{later}");
    copy.is_like(&main);
}

/// R12, R13, R46, R47: each is made once, whoever is gone by then, and everyone else is answered.
#[test]
fn several_first_changes_at_the_same_moment_are_each_made_once() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    let before = assigned(&copy);
    // Somebody else has `queue.db`, so all of them come while the file is made.
    let queue = Connection::open(copy.file("queue.db")).unwrap();
    queue.execute_batch("BEGIN IMMEDIATE").unwrap();
    let body = with_key(1, "gone").to_string();
    let at = copy.here();
    let mut gone = TcpStream::connect(at.strip_prefix("http://").unwrap()).unwrap();
    let request = format!(
        "POST {ASSIGN} HTTP/1.1\r\nhost: kanz\r\nauthorization: Bearer {TOKEN}\r\n\
         content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    gone.write_all(request.as_bytes()).unwrap();
    let keys: Vec<_> = (0..4).map(|one| format!("first-{one}")).collect();
    let answers = thread::scope(|scope| {
        // Each of them is sent twice.
        let all = keys.iter().chain(&keys).map(|key| {
            let copy = &copy;
            scope.spawn(move || queues(copy, "POST", ASSIGN, &with_key(1, key)))
        });
        let all: Vec<_> = all.collect();
        thread::sleep(Duration::from_millis(300));
        assert!(
            all.iter().all(|one| !one.is_finished()),
            "it was not held up"
        );
        drop(gone);
        thread::sleep(Duration::from_millis(200));
        queue.execute_batch("ROLLBACK").unwrap();
        all.into_iter()
            .map(|one| one.join().unwrap())
            .collect::<Vec<_>>()
    });
    let (first, second) = answers.split_at(keys.len());
    assert_eq!(first, second, "the second try gets the answer of the first");
    // The one that is gone was made, or nothing was done with it.
    let waits = rows(&copy).len();
    assert!((4..=5).contains(&waits), "{waits}");
    queues(&copy, "POST", ASSIGN, &with_key(1, "gone"));
    assert_eq!(rows(&copy), ["queued"; 5]);
    assert_eq!(assigned(&copy), before + 5);

    is_in_sync(&main, &copy, &relay);
    for key in keys.iter().map(String::as_str).chain(["gone"]) {
        assert_eq!((times(&main, key), times(&copy, key)), (1, 1), "{key}");
    }
}

/// R47, R49: the second one sees what the first one did, on the file that is made for them and on one that
/// is there.
#[test]
fn two_changes_of_one_record_at_once_see_each_other() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    for round in 0..3 {
        let version = copy.version();
        let set = |amount: i64| {
            let body = json!({"category": "Groceries", "amount": amount, "based_on": version});
            copy.ask("POST", ASSIGN, &body)
        };
        let (one, two) = thread::scope(|scope| {
            let one = scope.spawn(|| set(310 + round));
            let two = scope.spawn(|| set(420 + round));
            (one.join().unwrap(), two.join().unwrap())
        });
        let mut both = [one.0, two.0];
        both.sort_unstable();
        assert_eq!(both, [200, 409], "{} {}", one.1, two.1);
        let (made, refused) = if one.0 == 200 { (one, two) } else { (two, one) };
        assert_eq!(made.1["queued"], true);
        assert_eq!(refusal(&refused).0, "stale");
        let [change] = refused.1["changes"].as_array().unwrap().as_slice() else {
            panic!("{}", refused.1);
        };
        assert_eq!(change["change"], made.1["change"]);
        assert_eq!(rows(&copy).len(), round as usize + 1);
    }
    is_in_sync(&main, &copy, &relay);
}

/// R46: one was sent and the next one has not had its turn when the connection goes. Both are in the new
/// file, in their order, after three seconds of silence.
#[test]
fn a_change_that_was_let_through_before_the_connection_went_is_in_the_new_file() {
    let (main, copy, relay) = two();
    let before = assigned(&copy);
    relay.set([Rule::always(ASSIGN, Does::Loses)]);
    let begun = Instant::now();
    let (first, second) = thread::scope(|scope| {
        let first = scope.spawn(|| queues(&copy, "POST", ASSIGN, &with_key(30, "first")));
        until("it is on its way", || rows(&copy) == ["sent"]);
        let second = scope.spawn(|| queues(&copy, "POST", ASSIGN, &with_key(12, "second")));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(rows(&copy), ["sent"], "one at a time");
        relay.hold();
        (first.join().unwrap(), second.join().unwrap())
    });
    let took = begun.elapsed();
    let seconds = Duration::from_secs;
    assert!(took > seconds(2) && took < seconds(10), "{took:?}");
    relay.set([]);
    assert_eq!(assigned(&copy), before + 42);
    assert_eq!(rows(&copy), ["sent", "queued"]);
    let changes = [&first, &second].map(|one| one["change"].as_i64().unwrap());
    assert_eq!(changes[1], changes[0] + 1);
    assert_eq!(copy.sync()["text"], "Offline, 2 changes queued");
    relay.close();
    is_in_sync(&main, &copy, &relay);
    assert_eq!((times(&main, "first"), times(&main, "second")), (1, 1));
}

/// R2, R5: a backup has only its day for a name, so one of an `offline.db` would take the place of the one of
/// the budget.
#[test]
fn a_day_alone_leaves_only_copies_of_the_budget() {
    let (main, mut copy, relay) = two();
    let before = copy.names("backups");
    goes_away(&copy, &relay);
    queues(&copy, "POST", ASSIGN, &with_key(5, "today"));
    copy.stop();
    copy.clock.set("2026-12-16".parse().unwrap(), 9, 0);
    copy.start();
    queues(&copy, "POST", ASSIGN, &with_key(6, "tomorrow"));
    // What it does once a day is done as it starts.
    thread::sleep(Duration::from_millis(300));
    assert_eq!(copy.names("backups"), before);

    for _ in 0..2 {
        let (status, made) = copy.ask("POST", "/v1/admin/backups", &Value::Null);
        assert_eq!(status, 200, "{made}");
        let [only] = made["files"].as_array().unwrap().as_slice() else {
            panic!("{made}");
        };
        assert_eq!(only["name"], "kanz-2026-12-16.db");
        let backup = copy.file("backups/kanz-2026-12-16.db");
        assert_eq!(log_of(&backup), main.log());
        queues(
            &copy,
            "POST",
            ASSIGN,
            &json!({"category": "Groceries", "add": 1}),
        );
    }
    main.clock.set("2026-12-16".parse().unwrap(), 9, 0);
    is_in_sync(&main, &copy, &relay);
}

/// R13, R51: a retry gets the first answer, whichever file has it and whichever is served.
#[test]
fn a_retry_finds_the_first_answer_in_either_file() {
    let (main, copy, relay) = two();
    let asks = |key: &str| copy.hear("POST", ASSIGN, &with_key(40, key));
    let (_, of_the_budget, saved) = asks("saved");
    assert!(saved.get("queued").is_none(), "{saved}");
    goes_away(&copy, &relay);
    let (_, opened, kept) = asks("kept");
    assert_eq!(kept["queued"], true);
    assert_ne!(opened, of_the_budget);

    // Its version is none of the file that is served, and it says so.
    let (status, of, again) = asks("saved");
    assert_eq!((status, &again), (200, &saved));
    let before = format!("{}-before", opened.split_once('-').unwrap().0);
    assert_eq!(of, before);
    assert_eq!(asks("kept"), (200, opened.clone(), kept.clone()));
    for key in ["saved", "kept"] {
        let refused = copy.ask("POST", ASSIGN, &with_key(41, key));
        assert_eq!(refusal(&refused).0, "key_reused");
    }

    // The first one is saved while another one waits, so the same file is served.
    queues(&copy, "POST", ASSIGN, &with_key(1, "last"));
    relay.set([late(LOG)]);
    relay.open();
    until("the first one is saved", || rows(&copy)[1] == "saved");
    let (status, of, now) = asks("kept");
    assert_eq!((status, &of), (200, &before), "{now}");
    assert!(now.get("queued").is_none(), "{now}");
    assert!(now["change"].as_i64() <= Some(REAL_NUMBERS_END), "{now}");
    relay.set([]);
    is_in_sync(&main, &copy, &relay);
    assert_eq!(asks("kept"), (200, copy.opened(), now));
}

/// R31, R48: whoever makes a change while the queue is sent waits for nobody, and it goes to the end.
#[test]
fn a_change_made_while_the_queue_is_sent_goes_to_its_end() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    for key in ["one", "two"] {
        queues(&copy, "POST", ASSIGN, &with_key(1, key));
    }
    relay.set([late(LOG)]);
    relay.open();
    until("the first is on its way", || {
        copy.sync()["sending"] == json!({"number": 1, "of": 2})
    });
    let begun = Instant::now();
    let answer = queues(&copy, "POST", ASSIGN, &with_key(1, "three"));
    assert!(begun.elapsed() < Duration::from_millis(900), "{answer}");
    assert_eq!(copy.state(), "syncing");
    relay.set([]);
    is_in_sync(&main, &copy, &relay);
    let made = main.get("/v1/changes?limit=3");
    let made = made["changes"].as_array().unwrap();
    assert!(
        made.iter()
            .all(|one| one["did"] == "Assigned 1.00 to Groceries")
    );
    assert_eq!(rows(&copy), ["saved"; 3]);
    for key in ["one", "two", "three"] {
        assert_eq!(times(&main, key), 1);
    }
    assert_eq!(asked_for(&relay, "/v1/copy/file"), 1, "only as it joined");
}

/// The main server is there and does not want this computer any more, which is as good as away. What was
/// changed goes there once it has a new file.
#[test]
fn a_copy_that_was_revoked_goes_on_alone() {
    let (main, copy, relay) = two();
    revoke_all(&main);
    until("it is revoked", || {
        copy.state() == "needs_attention revoked"
    });
    queues(&copy, "POST", ASSIGN, &with_key(3, "alone"));
    let sync = copy.sync();
    assert_eq!(
        (&sync["queued"], &sync["reason"]),
        (&json!(1), &json!("revoked"))
    );
    assert_eq!(times(&main, "alone"), 0);
    let file = main.device_for(relay.address());
    let (status, answer) = copy.connect_with(&file, false);
    assert_eq!(status, 200, "{answer}");
    is_in_sync(&main, &copy, &relay);
    assert_eq!(times(&main, "alone"), 1);
}

/// Something is in the way of `offline.db`. What was on its way is safe in the queue and its caller hears so. A
/// new change is refused, since nothing could show it. Once it is away, all goes on.
#[test]
fn a_file_that_cannot_be_made_loses_nothing() {
    let (main, copy, relay) = two();
    let before = assigned(&copy);
    let in_the_way = copy.file("offline.db");
    std::fs::create_dir_all(in_the_way.join("x")).unwrap();
    relay.set([Rule::once(ASSIGN, Does::Loses)]);
    let told = thread::scope(|scope| {
        let first = scope.spawn(|| copy.ask("POST", ASSIGN, &with_key(30, "sent")));
        until("it is on its way", || rows(&copy) == ["sent"]);
        relay.hold();
        first.join().unwrap()
    });
    assert_eq!(told.0, 200, "{}", told.1);
    assert_eq!(
        (&told.1["queued"], &told.1["change"]),
        (&json!(true), &Value::Null)
    );
    assert_eq!(told.1["did"], "Assigned 30.00 to Groceries");
    until("it says so", || copy.state() == "needs_attention unable");
    assert_eq!(assigned(&copy), before, "its figures are not in the budget");
    let refused = copy.ask("POST", ASSIGN, &with_key(1, "new"));
    assert_eq!(refusal(&refused).0, "internal", "{}", refused.1);
    assert_eq!(rows(&copy), ["sent"]);

    std::fs::remove_dir_all(&in_the_way).unwrap();
    copy.sync_now();
    until("it is shown", || assigned(&copy) == before + 30);
    // This computer can write again, whether the main server answers or not.
    assert_eq!(copy.state(), "offline");
    queues(&copy, "POST", ASSIGN, &with_key(1, "new"));
    assert_eq!(assigned(&copy), before + 31);
    relay.close();
    relay.set([]);
    is_in_sync(&main, &copy, &relay);
    assert_eq!((times(&main, "sent"), times(&main, "new")), (1, 1));
}

/// An `offline.db` is served, and a change cannot be put into the queue, as on a disk that fails. Its caller is
/// refused and the status says it too. The next change that works ends that.
#[test]
fn a_change_that_cannot_be_kept_is_told_by_the_status_too() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    queues(&copy, "POST", ASSIGN, &with_key(1, "before"));
    let before = assigned(&copy);
    let queue = Connection::open(copy.file("queue.db")).unwrap();
    let fails = "CREATE TRIGGER fails BEFORE INSERT ON queue
         BEGIN SELECT RAISE(ABORT, 'the disk fails'); END";
    queue.execute_batch(fails).unwrap();
    let refused = copy.ask("POST", ASSIGN, &with_key(2, "after"));
    assert_eq!(refusal(&refused).0, "internal", "{}", refused.1);
    until("it says so", || copy.state() == "needs_attention unable");
    assert_eq!((rows(&copy).len(), assigned(&copy)), (1, before));

    queue.execute_batch("DROP TRIGGER fails").unwrap();
    queues(&copy, "POST", ASSIGN, &with_key(2, "after"));
    until("it is over", || copy.state() == "offline");
    assert_eq!(assigned(&copy), before + 2);
    is_in_sync(&main, &copy, &relay);
}

/// R12: a change is in the queue, and the `offline.db` cannot take it. Nobody can look up there what became of it
/// either. It is answered all the same, and is not made again on the file that comes: without a key
/// nobody could tell that it is the same one.
#[test]
fn a_change_that_only_got_into_the_queue_is_made_once() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    queues(&copy, "POST", ASSIGN, &with_key(5, "before"));
    let (before, opened) = (assigned(&copy), copy.opened());
    let no_keys = "ALTER TABLE applications RENAME COLUMN idempotency_key TO gone";
    let offline = Connection::open(copy.file("offline.db")).unwrap();
    offline.execute_batch(no_keys).unwrap();
    let add = json!({"category": "Groceries", "add": 1});
    let (status, answer) = copy.ask("POST", ASSIGN, &add);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(rows(&copy), ["queued"; 2], "{answer}");
    assert_eq!(answer["did"], "Assigned 1.00 to Groceries");
    assert_eq!(
        (&answer["queued"], &answer["change"]),
        (&json!(true), &Value::Null)
    );
    until("the file is made again", || copy.opened() != opened);
    assert_eq!(assigned(&copy), before + 1);
    is_in_sync(&main, &copy, &relay);
    assert_eq!(assigned(&main), before + 1);
}

/// The `offline.db` is damaged while it is served. Nothing is only in it, so it is made again, whether a read or a
/// change comes upon it, and nobody has to do anything.
#[test]
fn a_file_that_is_damaged_while_it_is_served_is_made_again() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    let mut all = assigned(&copy) + 5;
    queues(&copy, "POST", ASSIGN, &with_key(5, "before"));
    let offline = copy.file("offline.db");
    for (round, comes_upon_it) in ["a read", "a change"].into_iter().enumerate() {
        let opened = copy.opened();
        spoil(&offline);
        // SQLite may still know what it is asked for first.
        until(comes_upon_it, || {
            if comes_upon_it == "a read" {
                let path = "/v1/transactions?text=market";
                copy.ask("GET", path, &Value::Null);
            } else {
                all += 1;
                queues(
                    &copy,
                    "POST",
                    ASSIGN,
                    &json!({"category": "Groceries", "add": 1}),
                );
            }
            copy.opened() != opened
        });
        assert_eq!(assigned(&copy), all, "{round}");
        assert!(kanz_store::can_be_read(&offline).unwrap());
        assert_eq!(copy.state(), "offline");
    }
    is_in_sync(&main, &copy, &relay);
    assert_eq!(assigned(&main), all);
}

/// Several look at the same moment, and all of them find that the file is damaged before another one is there. It is
/// made again for the first one. The others say so of a file that is gone, and nobody is told to look after a disk
/// that is fine: not for a moment, and not until somebody asks.
#[test]
fn several_who_find_a_damaged_file_call_for_nobody() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    queues(&copy, "POST", ASSIGN, &with_key(5, "before"));
    let before = assigned(&copy);
    let is_over = AtomicBool::new(false);
    let seen = thread::scope(|scope| {
        let end = SetsAtTheEnd(&is_over);
        let states = scope.spawn(|| {
            let mut states = BTreeSet::new();
            while !is_over.load(Ordering::Relaxed) {
                states.insert(copy.state());
            }
            states
        });
        // It takes two of them.
        until("two find it at once", || {
            let opened = copy.opened();
            spoil_all(&copy, "offline.db");
            let all = Barrier::new(8);
            let look = || {
                all.wait();
                copy.ask("GET", "/v1/transactions?text=market", &Value::Null)
                    .0
            };
            let told: Vec<_> = thread::scope(|scope| {
                let all: Vec<_> = (0..8).map(|_| scope.spawn(look)).collect();
                all.into_iter().map(|one| one.join().unwrap()).collect()
            });
            until("it is made again", || copy.opened() != opened);
            told.iter().filter(|status| **status == 500).count() >= 2
        });
        // What was said before this is heard before this.
        copy.sync_now();
        drop(end);
        states.join().unwrap()
    });
    assert_eq!(copy.state(), "offline");
    assert_eq!(seen, BTreeSet::from(["offline".to_owned()]));
    assert_eq!(assigned(&copy), before);
    is_in_sync(&main, &copy, &relay);
}

/// R4: it is `kanz.db` that is damaged, under an `offline.db` that is whole. What is shown stays, and changes go on,
/// with a key as well as without. A retry gets the answer that it had (R13). The budget comes again once the
/// main server answers, and what waits is sent after that.
#[test]
fn a_damaged_budget_under_an_offline_file_comes_again() {
    let (main, copy, relay) = two();
    let (status, saved) = copy.ask("POST", ASSIGN, &with_key(1, "saved"));
    assert_eq!(status, 200, "{saved}");
    goes_away(&copy, &relay);
    let before = assigned(&copy);
    let queued = queues(&copy, "POST", ASSIGN, &with_key(5, "before"));
    spoil_all(&copy, "kanz.db");
    let add = json!({"category": "Groceries", "add": 2});
    queues(&copy, "POST", ASSIGN, &add);
    queues(&copy, "POST", ASSIGN, &with_key(3, "after"));
    for (add, key, first) in [(1, "saved", &saved), (5, "before", &queued)] {
        let again = copy.ask("POST", ASSIGN, &with_key(add, key));
        assert_eq!(again, (200, first.clone()));
    }
    let refused = copy.ask("POST", ASSIGN, &with_key(2, "saved"));
    assert_eq!(refusal(&refused).0, "key_reused");
    assert_eq!(assigned(&copy), before + 10);
    assert_eq!(copy.state(), "offline", "no person has to do anything");
    is_in_sync(&main, &copy, &relay);
    assert!(kanz_store::can_be_read(&copy.budget()).unwrap());
    assert_eq!(asked_for(&relay, "/v1/copy/file"), 2);
    assert_eq!(assigned(&main), before + 10);
}

/// Somebody does something to `offline.db`, or removes it. Nothing is only in it, so it is made again: when somebody
/// makes a change, and also when nobody asks for anything. Nothing of it is kept.
#[test]
fn a_file_that_somebody_did_something_to_is_made_again() {
    type Does = fn(&Path, &Path);
    let ways: [(&str, Does); 4] = [
        ("removed", |offline, _| fs::remove_file(offline).unwrap()),
        ("moved", |offline, other| {
            let copy = other.with_file_name("a copy of other.db");
            fs::copy(other, &copy).unwrap();
            fs::rename(copy, offline).unwrap();
        }),
        ("copied", |offline, other| {
            fs::copy(other, offline).unwrap();
        }),
        ("touched", |offline, _| {
            let file = fs::File::options().write(true).open(offline).unwrap();
            file.set_modified(SystemTime::now()).unwrap();
        }),
    ];
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    let mut all = assigned(&copy) + 5;
    queues(&copy, "POST", ASSIGN, &with_key(5, "before"));
    let (offline, other) = (copy.file("offline.db"), copy.file("other.db"));
    kanz_store::copy_file(&copy.budget(), &other).unwrap();
    let backups = copy.names("backups");
    for (how, does) in ways {
        for changes in [true, false] {
            let opened = copy.opened();
            does(&offline, &other);
            if changes {
                all += 1;
                let add = json!({"category": "Groceries", "add": 1});
                assert_eq!(copy.ask("POST", ASSIGN, &add).1["queued"], true, "{how}");
            }
            until(how, || copy.opened() != opened);
            assert_eq!(assigned(&copy), all, "{how}, {changes}");
            assert_eq!(copy.state(), "offline", "{how}, {changes}");
            assert!(kanz_store::can_be_read(&offline).unwrap(), "{how}");
        }
    }
    assert_eq!(copy.names("backups"), backups);
    is_in_sync(&main, &copy, &relay);
    assert_eq!(assigned(&main), all);
}

/// Somebody touches or removes `offline.db` again and again while two others make changes, with a key and without. Each
/// that was answered as queued is on the main server once, and none that was refused.
#[test]
fn no_change_is_doubled_while_the_file_is_made_again_and_again() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    let before = assigned(&copy);
    queues(&copy, "POST", ASSIGN, &with_key(1, "before"));
    let offline = copy.file("offline.db");
    let is_over = AtomicBool::new(false);
    let queued = AtomicI64::new(0);
    let made: i64 = thread::scope(|scope| {
        let disturbs = scope.spawn(|| {
            let mut times = 0;
            while !is_over.load(Ordering::Relaxed) {
                let before = queued.load(Ordering::Relaxed);
                times += 1;
                if times % 4 == 0 {
                    let _ = fs::remove_file(&offline);
                } else if let Ok(file) = fs::File::options().write(true).open(&offline) {
                    let _ = file.set_modified(SystemTime::now());
                }
                thread::sleep(Duration::from_millis(60));
                // Every other time at any moment, and otherwise after a change got through. A slow computer needs
                // longer than that to make the file again.
                while times % 2 == 0
                    && queued.load(Ordering::Relaxed) == before
                    && !is_over.load(Ordering::Relaxed)
                {
                    thread::sleep(Duration::from_millis(5));
                }
            }
        });
        let writes = [true, false].map(|has_a_key| {
            let (copy, queued) = (&copy, &queued);
            scope.spawn(move || {
                let (mut made, begun) = (0, Instant::now());
                for number in 0.. {
                    if made == 12 || begun.elapsed() > Duration::from_secs(60) {
                        break;
                    }
                    let body = match has_a_key {
                        true => with_key(1, &format!("one of {number}")),
                        false => json!({"category": "Groceries", "add": 1}),
                    };
                    let (status, answer) = copy.ask("POST", ASSIGN, &body);
                    assert!(status != 200 || answer["queued"] == true, "{answer}");
                    made += i64::from(status == 200);
                    queued.fetch_add(i64::from(status == 200), Ordering::Relaxed);
                    thread::sleep(Duration::from_millis(20));
                }
                made
            })
        });
        // Whatever fails, the other one ends.
        let made = writes.map(|writes| writes.join());
        is_over.store(true, Ordering::Relaxed);
        disturbs.join().unwrap();
        made.into_iter().map(Result::unwrap).sum()
    });
    assert!(made > 10, "{made}");
    is_in_sync(&main, &copy, &relay);
    assert_eq!(assigned(&main), before + 1 + made);
}

/// With `kanz.db` lost the `offline.db` is the last whole budget. It is not thrown away because somebody touched it.
#[test]
fn the_last_whole_budget_goes_on_after_a_touch() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    let before = assigned(&copy);
    queues(&copy, "POST", ASSIGN, &with_key(5, "before"));
    let opened = copy.opened();
    spoil_all(&copy, "kanz.db");
    for round in 1..=2 {
        let file = fs::File::options()
            .write(true)
            .open(copy.file("offline.db"));
        file.unwrap().set_modified(SystemTime::now()).unwrap();
        // Longer than until somebody looks at it by itself.
        thread::sleep(Duration::from_secs(3));
        assert_eq!(assigned(&copy), before + 4 + round, "{round}");
        queues(
            &copy,
            "POST",
            ASSIGN,
            &json!({"category": "Groceries", "add": 1}),
        );
        assert_eq!(copy.opened(), opened, "{round}");
    }
    let is_kept = |name: &String| name.starts_with("offline-");
    assert!(!copy.names(".").iter().any(is_kept));
    is_in_sync(&main, &copy, &relay);
    assert_eq!(assigned(&main), before + 7);
}

/// Somebody puts another file in the place of `kanz.db` while an `offline.db` is served. Everybody goes on with that
/// one. The budget comes again with the main server, and what was put there is kept.
#[test]
fn another_file_under_an_offline_file_loses_nothing() {
    type Puts = fn(&Path, &Path);
    let ways: [(&str, Puts); 3] = [
        ("moved", |older, budget| fs::rename(older, budget).unwrap()),
        ("copied", |older, budget| {
            fs::copy(older, budget).unwrap();
        }),
        ("removed", |_, budget| fs::remove_file(budget).unwrap()),
    ];
    for (how, puts) in ways {
        let (main, copy, relay) = two();
        let older = copy.file("older.db");
        kanz_store::copy_file(&copy.budget(), &older).unwrap();
        let content = fs::read(&older).unwrap();
        main.assign(1);
        copy.gets_all_of(&main);
        copy.has_put_them_in();
        goes_away(&copy, &relay);
        let before = assigned(&copy);
        let queued = queues(&copy, "POST", ASSIGN, &with_key(5, "before"));
        puts(&older, &copy.budget());
        // Longer than until somebody looks at it by itself.
        thread::sleep(Duration::from_secs(3));
        let add = json!({"category": "Groceries", "add": 2});
        queues(&copy, "POST", ASSIGN, &add);
        let again = copy.ask("POST", ASSIGN, &with_key(5, "before"));
        assert_eq!(again, (200, queued), "{how}");
        assert_eq!(assigned(&copy), before + 7, "{how}");
        assert_eq!(
            copy.state(),
            "offline",
            "{how}: no person has to do anything"
        );
        is_in_sync(&main, &copy, &relay);
        assert_eq!(assigned(&main), before + 7, "{how}");
        let kept = copy.names("backups");
        let kept = kept.iter().map(|name| copy.file("backups").join(name));
        let has_it = kept
            .filter(|path| fs::read(path).unwrap() == content)
            .count();
        assert_eq!(has_it, usize::from(how != "removed"), "{how}");
    }
}

/// A main server that says nothing at a start holds nobody up: not who reads, and not who makes a change. The
/// first try lasts three seconds then.
#[test]
fn nobody_waits_for_the_main_server_at_a_start() {
    for something_waits in [true, false] {
        let (main, mut copy, relay) = two();
        let before = assigned(&copy);
        goes_away(&copy, &relay);
        if something_waits {
            queues(&copy, "POST", ASSIGN, &with_key(5, "before"));
        }
        copy.stop();
        relay.open();
        relay.hold();
        let begun = Instant::now();
        copy.start();
        // What the page asks for first, and a command.
        copy.get("/v1/snapshot");
        copy.get("/v1/overview");
        let read = begun.elapsed();
        queues(&copy, "POST", ASSIGN, &with_key(7, "at once"));
        let made = begun.elapsed();
        // It is asked how it is, and knows that after the first try.
        assert_eq!(copy.state(), "offline");
        let tried = begun.elapsed();
        eprintln!("read after {read:?}, made after {made:?}, and tried for {tried:?}");
        assert!(tried > Duration::from_secs(2), "{tried:?}");
        assert!(made < tried - Duration::from_millis(500), "{made:?}");
        let all = before + 7 + if something_waits { 5 } else { 0 };
        assert_eq!(assigned(&copy), all);
        relay.close();
        is_in_sync(&main, &copy, &relay);
    }
}

/// R4, step 6: the budget is replaced by a whole one from the main server while something waits. The
/// `offline.db` is made again from that one.
#[test]
fn a_budget_that_comes_again_has_what_waits() {
    let (main, mut copy, relay) = two();
    let before = assigned(&copy);
    lose(&main, &copy, &relay, &with_key(30, "sent"), false);
    queues(&copy, "POST", ASSIGN, &with_key(2, "queued"));
    copy.stop();
    for name in ["kanz.db", "kanz.db-wal", "kanz.db-shm"] {
        let _ = std::fs::remove_file(copy.file(name));
    }
    copy.start();
    assert_eq!(copy.ask("GET", "/v1/overview", &Value::Null).0, 503);
    let refused = copy.ask("POST", ASSIGN, &with_key(1, "none"));
    assert_eq!(refusal(&refused).0, "no_budget");
    // R12, R13: what is in the queue is known without a budget too.
    for (add, key) in [(30, "sent"), (2, "queued")] {
        let (status, answer) = copy.ask("POST", ASSIGN, &with_key(add, key));
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer["did"], format!("Assigned {add}.00 to Groceries"));
        let (queued, change) = (&answer["queued"], &answer["change"]);
        assert_eq!((queued, change), (&json!(true), &Value::Null), "{answer}");
    }
    // It takes a while until the log has brought the first one.
    relay.set([late(LOG)]);
    relay.open();
    until("the budget is here", || {
        copy.ask("GET", "/v1/overview", &Value::Null).0 == 200
    });
    assert_eq!(assigned(&copy), before + 32);
    queues(&copy, "POST", ASSIGN, &with_key(4, "last"));
    relay.set([]);
    is_in_sync(&main, &copy, &relay);
    assert_eq!(assigned(&main), before + 36);
}

/// Everyone goes on while the connection comes and goes, through every swap. Each change that somebody was told
/// of is made once, and whoever was refused is told that nothing was changed.
#[test]
fn nothing_is_lost_while_the_connection_comes_and_goes() {
    let (main, copy, relay) = two();
    let before = assigned(&main);
    let is_over = AtomicBool::new(false);
    let saved = AtomicUsize::new(0);
    let writes = |who: usize| {
        let (mut made, mut refused, mut queued) = (Vec::new(), Vec::new(), 0);
        let mut in_a_row = 0;
        while !is_over.load(Ordering::Relaxed) {
            let key = format!("{who}-{}", made.len() + refused.len());
            let (status, answer) = copy.ask("POST", ASSIGN, &with_key(1, &key));
            let is_queued = answer["queued"] == true;
            if status == 200 {
                queued += usize::from(is_queued);
                saved.fetch_add(usize::from(!is_queued), Ordering::Relaxed);
                made.push(key);
            } else {
                assert_eq!(answer["code"], "busy", "{answer}");
                refused.push(key);
            }
            // What is queued comes slower and slower, or a slow disk would never have sent all of it.
            in_a_row = if is_queued { in_a_row + 1 } else { 0 };
            thread::sleep(Duration::from_millis(50 + 100 * in_a_row));
        }
        (made, refused, queued)
    };
    let all: Vec<_> = thread::scope(|scope| {
        let end = SetsAtTheEnd(&is_over);
        let writers: Vec<_> = (0..3).map(|who| scope.spawn(move || writes(who))).collect();
        for round in 0..4_u64 {
            let so_far = saved.load(Ordering::Relaxed);
            until("the main server has answered somebody", || {
                saved.load(Ordering::Relaxed) > so_far
            });
            // Nobody hears of a short cut, and an answer that is lost is no matter.
            relay.set([Rule::once(ASSIGN, Does::CutsAfter(round * 137))]);
            relay.cut();
            thread::sleep(Duration::from_millis(300));
            goes_away(&copy, &relay);
            thread::sleep(Duration::from_millis(250 * round));
            relay.open();
            if round % 2 == 0 {
                copy.sync_now();
            }
            // For as long as something gets there, however long the disk takes.
            while copy.state() != "connected" {
                let version = main.version();
                until("more of the queue is there", || {
                    main.version() > version || copy.state() == "connected"
                });
            }
        }
        drop(end);
        writers.into_iter().map(|one| one.join().unwrap()).collect()
    });
    is_in_sync(&main, &copy, &relay);
    let keys = keys(&main);
    let times = |key: &String| keys.iter().filter(|one| *one == key).count();
    let mut count = 0;
    for (made, refused, _) in &all {
        count += made.len();
        assert!(made.iter().all(|key| times(key) == 1), "{made:?}");
        assert!(refused.iter().all(|key| times(key) == 0), "{refused:?}");
    }
    assert_eq!(assigned(&main), before + i64::try_from(count).unwrap());
    let queued: usize = all.iter().map(|one| one.2).sum();
    let refused: usize = all.iter().map(|one| one.1.len()).sum();
    eprintln!("{count} were made, {queued} of them queued, and {refused} refused");
    assert!(queued > 0 && queued < count);
}
