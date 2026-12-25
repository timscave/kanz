//! A machine becomes a copy, with a budget on it or without, and stops to be one.

use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use kanz_relay::{Does, Relay, Rule};
use kanz_store::{open_reader, whole_after};
use serde_json::{Value, json};

use crate::pc::{Pc, until};

const ANOTHER: &str = "The budget was replaced by another one in the meantime.";
const A_COPY: &str = "This computer has a copy of the budget, so nothing was changed.";

fn asked_for(relay: &Relay, of: &str) -> usize {
    let all = relay.passed();
    all.iter().filter(|one| one.line.contains(of)).count()
}

/// The code, the message and what to do next.
fn refusal(answer: &(u16, Value)) -> (&str, &str, &str) {
    let (status, problem) = answer;
    assert!(*status >= 400, "{problem}");
    let text = |name: &str| problem[name].as_str().unwrap_or_default();
    (text("code"), text("message"), text("next"))
}

/// Step 6: it asks before another budget goes, and keeps it with its queue.
#[test]
fn another_budget_goes_only_when_somebody_says_so_and_is_kept() {
    let (main, copy) = (Pc::with_the_sample(), Pc::with_another());
    let relay = Relay::start(main.network()).unwrap();
    let file = main.device_for(relay.address());
    let before = copy.log();
    let answer = copy.connect_with(&file, false);
    assert_eq!(
        refusal(&answer),
        (
            "needs_choice",
            "This computer has another budget: 1 account and 3 changes, last changed today at 09:12.",
            "To put the one of the main server in its place, connect with `replace`. The one that is \
             here is kept in `backups/`."
        )
    );
    assert_eq!(asked_for(&relay, "/v1/copy/file"), 0);
    assert_eq!(copy.sync()["role"], "main");
    assert_eq!(copy.log(), before);

    let (status, answer) = copy.connect_with(&file, true);
    assert_eq!(status, 200, "{answer}");
    let at = format!("http://{}", relay.address());
    let did =
        format!("Connected to the main server at {at}. This computer has a copy of its budget.");
    assert_eq!(answer["did"], did);
    assert_eq!(answer["sync"]["state"], "connected");
    copy.is_like(&main);
    let kept = std::path::Path::new(answer["kept"].as_str().unwrap());
    assert_eq!(kept.parent().unwrap(), copy.file("backups"));
    let old = whole_after(&open_reader(kept).unwrap(), 0).unwrap();
    let old: Vec<_> = old
        .iter()
        .map(|one| serde_json::to_string(one).unwrap())
        .collect();
    assert_eq!(old, before);
    let queue = kept.with_extension("").with_extension("queue.db");
    let queue = [queue, kept.with_extension("queue.db")]
        .into_iter()
        .find(|one| one.is_file())
        .unwrap_or_else(|| panic!("{:?}", copy.names("backups")));
    let mode = queue.metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    main.assign(1);
    copy.gets_all_of(&main);
}

/// Step 4: what is here is the beginning of what is there, so nothing is downloaded.
#[test]
fn the_same_budget_stays_and_the_log_brings_the_rest() {
    let (main, copy) = (Pc::with_the_sample(), Pc::empty());
    let relay = copy.follow(&main);
    let (status, answer) = copy.ask("DELETE", "/v1/sync/main", &Value::Null);
    assert_eq!(status, 200, "{answer}");
    let did = "Disconnected from the main server. This computer goes on by itself.";
    assert_eq!(answer["did"], did);
    assert_eq!(answer["kept"], Value::Null);
    let sync = json!({
        "role": "main", "state": null, "reason": null, "text": "This computer is the main server",
        "next": null, "main": null, "synced": null, "queued": 0, "sending": null, "conflicts": 0,
    });
    assert_eq!(answer["sync"], sync);
    assert_eq!(copy.sync(), sync);
    let answer = copy.ask("DELETE", "/v1/sync/main", &Value::Null);
    assert_eq!(
        refusal(&answer).1,
        "This computer follows no main server, so there is nothing to disconnect."
    );

    for add in 1..=3 {
        main.assign(add);
    }
    let file = main.device_for(relay.address());
    let (status, answer) = copy.connect_with(&file, false);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["kept"], Value::Null);
    copy.gets_all_of(&main);
    copy.is_like(&main);
    assert_eq!(asked_for(&relay, "/v1/copy/file"), 1, "only the first time");

    // A new file for a machine that is a copy already, such as after it was revoked.
    let other = Relay::start(main.network()).unwrap();
    let file = main.device_for(other.address());
    assert_eq!(copy.connect_with(&file, false).0, 200);
    let at = format!("http://{}", other.address());
    assert_eq!(copy.sync()["main"]["address"], at);
    main.assign(4);
    copy.gets_all_of(&main);
    assert_eq!(asked_for(&other, "/v1/copy/file"), 0);
}

/// Until <https://github.com/timscave/kanz/issues/126> its own changes are only in the file that is
/// kept, so it asks.
#[test]
fn a_copy_that_went_its_own_way_is_asked() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    assert_eq!(copy.ask("DELETE", "/v1/sync/main", &Value::Null).0, 200);
    copy.assign(50);
    let own = copy.log();
    let file = main.device_for(relay.address());
    let answer = copy.connect_with(&file, false);
    let (code, message, _) = refusal(&answer);
    assert_eq!(code, "needs_choice");
    assert_eq!(
        message,
        "The budget here has changes that the main server does not have."
    );
    let (status, answer) = copy.connect_with(&file, true);
    assert_eq!(status, 200, "{answer}");
    copy.is_like(&main);
    let kept = open_reader(answer["kept"].as_str().unwrap().as_ref()).unwrap();
    assert_eq!(whole_after(&kept, 0).unwrap().len(), own.len());
}

/// R3, R10 and R35: nothing but the log changes a copy, and what changes nothing is answered.
#[test]
fn a_copy_is_read_only_and_says_so() {
    let (main, copy) = (Pc::with_the_sample(), Pc::empty());
    let _relay = copy.follow(&main);
    let assign = json!({"category": "Groceries", "add": 5});
    for (path, body) in [("/v1/assign", &assign), ("/v1/undo", &json!({}))] {
        let answer = copy.ask("POST", path, body);
        assert_eq!(
            refusal(&answer),
            (
                "refused",
                A_COPY,
                "Make the change on the main server. The copy has it a moment later."
            )
        );
    }
    let mut dry = assign.clone();
    dry["dry_run"] = json!(true);
    let (status, answer) = copy.ask("POST", "/v1/assign", &dry);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer, main.ask("POST", "/v1/assign", &dry).1);
    copy.is_like(&main);
}

/// Step 8, R31 and R32: the main server makes the interest and the daily backups.
#[test]
fn a_copy_makes_no_interest_and_no_daily_backup() {
    let (mut main, mut copy) = (Pc::with_the_sample(), Pc::empty());
    let relay = copy.follow(&main);
    let (before, backups) = (copy.version(), copy.names("backups"));
    copy.stop();
    main.stop();
    relay.close();
    for pc in [&main, &copy] {
        pc.clock.set("2027-02-10".parse().unwrap(), 9, 0);
    }
    copy.start();
    until("it has looked", || copy.state() == "offline");
    // What it does once a day is done as it starts.
    thread::sleep(Duration::from_millis(300));
    assert_eq!(copy.version(), before);

    main.start();
    until("the interest is there", || main.version() > before);
    until("the backup is there", || !main.names("backups").is_empty());
    relay.leads_to(main.network());
    relay.open();
    copy.sync_now();
    copy.gets_all_of(&main);
    copy.is_like(&main);
    assert_eq!(copy.names("backups"), backups);
}

/// Every change that somebody was told is saved is in the budget that was kept, and every other one
/// was refused. No write is without an answer.
#[test]
fn a_write_while_it_joins_is_kept_or_refused() {
    let (main, copy) = (Pc::with_the_sample(), Pc::with_another());
    let relay = Relay::start(main.network()).unwrap();
    let file = main.device_for(relay.address());
    let is_over = AtomicBool::new(false);
    let write = |who: usize| {
        let (mut saved, mut refused) = (Vec::new(), 0);
        while !is_over.load(Ordering::Relaxed) {
            let reason = format!("{who} says {}", saved.len());
            let body = json!({"category": "Groceries", "add": 1, "reason": reason});
            let answer = copy.ask("POST", "/v1/assign", &body);
            if answer.0 == 200 {
                assert_eq!(refused, 0, "nothing is saved on a copy");
                saved.push(reason);
            } else {
                // Those that waited were made for the budget that is no more (R53).
                let message = refusal(&answer).1;
                assert!(message == A_COPY || message == ANOTHER, "{message}");
                refused += 1;
            }
        }
        assert!(refused > 0);
        saved
    };
    let (saved, answer) = thread::scope(|scope| {
        let writers: Vec<_> = (0..4).map(|who| scope.spawn(move || write(who))).collect();
        until("somebody wrote", || copy.version() > 10);
        let answer = copy.connect_with(&file, true);
        thread::sleep(Duration::from_millis(50));
        is_over.store(true, Ordering::Relaxed);
        let saved = writers.into_iter().flat_map(|one| one.join().unwrap());
        (saved.collect::<Vec<_>>(), answer)
    });
    assert_eq!(answer.0, 200, "{}", answer.1);
    copy.is_like(&main);
    let kept = open_reader(answer.1["kept"].as_str().unwrap().as_ref()).unwrap();
    let all = "SELECT reason FROM changes WHERE reason IS NOT NULL ORDER BY reason";
    let mut all = kept.prepare(all).unwrap();
    let all = all.query_map([], |row| row.get(0)).unwrap();
    let all: Vec<String> = all.map(Result::unwrap).collect();
    let mut saved = saved;
    saved.sort();
    assert_eq!(all, saved);
}

/// The same when its own budget is the beginning of the other one: what was saved here is a change that
/// the main server does not have, so it is asked, or it was too late.
#[test]
fn a_write_while_the_same_budget_joins_is_never_lost() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let file = main.device_for(relay.address());
    let mut was = [0, 0];
    for round in 0..12 {
        copy.ask("DELETE", "/v1/sync/main", &Value::Null);
        main.assign(1);
        let assign = json!({"category": "Groceries", "add": 1});
        let (wrote, joined) = thread::scope(|scope| {
            let wrote = scope.spawn(|| {
                thread::sleep(Duration::from_millis(round));
                copy.ask("POST", "/v1/assign", &assign)
            });
            let joined = copy.connect_with(&file, false);
            (wrote.join().unwrap(), joined)
        });
        if wrote.0 == 200 {
            assert_eq!(refusal(&joined).0, "needs_choice");
            let its_own = wrote.1["version"].as_u64().unwrap();
            assert_eq!(copy.version(), its_own, "it is here");
            assert_eq!(copy.connect_with(&file, true).0, 200);
            was[0] += 1;
        } else {
            assert_eq!(refusal(&wrote).1, A_COPY);
            assert_eq!(joined.0, 200, "{}", joined.1);
            was[1] += 1;
        }
        copy.gets_all_of(&main);
        copy.is_like(&main);
    }
    eprintln!("{} were before it and {} after it", was[0], was[1]);
}

/// Nobody was asked about a budget that was started while the other one came.
#[test]
fn a_budget_that_is_started_meanwhile_is_not_replaced() {
    let (main, copy) = (Pc::with_the_sample(), Pc::empty());
    let relay = Relay::start(main.network()).unwrap();
    let file = main.device_for(relay.address());
    let slow = Does::Waits(Duration::from_millis(100));
    relay.set([Rule::always("/v1/copy/file", slow)]);
    let answer = thread::scope(|scope| {
        let joins = scope.spawn(|| copy.connect_with(&file, false));
        until("it comes", || asked_for(&relay, "/v1/copy/file") == 1);
        copy.set_up("Mine");
        joins.join().unwrap()
    });
    assert_eq!(
        refusal(&answer),
        (
            "stale",
            "The budget here was changed in the meantime, so nothing was done.",
            "Connect again."
        )
    );
    assert_eq!(copy.sync()["role"], "main");
    copy.assign(1);
    assert!(!copy.file("kanz.db.coming").exists());
    assert_eq!(refusal(&copy.connect_with(&file, false)).0, "needs_choice");
}

/// Steps 7 and 10, and the machines that are no main server.
#[test]
fn what_leads_nowhere_changes_nothing() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    // To itself.
    let itself = main.device_for(main.network());
    let answer = main.connect_with(&itself, true);
    assert!(
        refusal(&answer)
            .1
            .starts_with("This file leads back to this computer"),
        "{answer:?}"
    );
    // To one where no budget was started.
    let empty = Pc::empty();
    let answer = copy.connect_with(&empty.device_for(empty.network()), false);
    assert_eq!(
        refusal(&answer).1,
        "There is no budget on the main server yet."
    );
    // To a copy.
    let _relay = empty.follow(&main);
    let answer = copy.connect_with(&empty.device_for(empty.network()), false);
    assert_eq!(refusal(&answer).1, "That computer is not the main server.");
    // With a token that is no more.
    let file = main.device_for(main.network());
    let devices = main.get("/v1/admin/devices");
    let last = &devices["devices"][0];
    let path = format!("/v1/admin/devices/{}", last["id"]);
    assert_eq!(main.ask("DELETE", &path, &Value::Null).0, 200);
    let answer = copy.connect_with(&file, false);
    assert_eq!(
        refusal(&answer).1,
        "The main server does not accept this file."
    );
    // With a file that is none, wherever it is.
    let made = copy.file("made.kanz");
    let token = "kanz-device-this-is-not-for-anyone-to-read";
    let elsewhere = json!({
        "kanz": "device", "name": "Laptop", "address": "http://example.com:4765", "token": token,
    });
    std::fs::write(&made, elsewhere.to_string()).unwrap();
    let no_file = |answer: &(u16, Value)| {
        let (code, message, next) = refusal(answer);
        assert_eq!(code, "refused");
        assert_eq!(message, "This is not a file that `kanz devices add` made.");
        assert_eq!(next, "Choose the one it made on the main server.");
    };
    for file in [
        &*made,
        copy.budget().as_path(),
        "/etc/passwd".as_ref(),
        "x".as_ref(),
    ] {
        no_file(&copy.connect_with(file, false));
    }
    assert_eq!(copy.sync()["role"], "main");
    copy.set_up("Mine");
}
