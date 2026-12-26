//! A machine becomes a copy, with a budget on it or without, and stops to be one.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use kanz_relay::{Does, Relay, Rule};
use kanz_store::{coming_file, open_reader, whole_after};
use serde_json::{Value, json};

use crate::alone::{goes_away, queues};
use crate::cuts::asked_for;
use crate::over::SetsAtTheEnd;
use crate::pc::{Pc, until};
use crate::writing::{ASSIGN, two, with_key};

const ANOTHER: &str = "The budget was replaced by another one in the meantime.";

/// The code, the message and what to do next.
pub fn refusal(answer: &(u16, Value)) -> (&str, &str, &str) {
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
    // It is there under the same name. Nothing waited, so there is nothing to say of it.
    assert_eq!(answer["kept_queue"], Value::Null);
    let queue = kept.with_extension("queue.db");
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

/// A change is made here while the other budget is on its way. It goes with the budget that it was made in, and
/// the answer says where its list is, though nothing waited when somebody asked for this.
#[test]
fn a_change_that_waits_since_the_download_began_is_in_a_list_that_is_named() {
    let (_main, copy, relay) = two();
    goes_away(&copy, &relay);
    // This leaves an `offline.db` with nothing in the queue. A change is made on it at once, also meanwhile.
    let nowhere = json!({"category": "Nowhere", "add": 1});
    assert_eq!(copy.ask("POST", ASSIGN, &nowhere).0, 404);
    assert_eq!(copy.sync()["queued"], 0);
    assert!(copy.file("offline.db").exists());
    let another = Pc::with_another();
    let way = Relay::start(another.network()).unwrap();
    way.set([Rule::always(
        "/v1/copy/file",
        Does::Waits(Duration::from_millis(300)),
    )]);
    let file = another.device_for(way.address());
    let (status, answer) = thread::scope(|scope| {
        let joins = scope.spawn(|| copy.connect_with(&file, true));
        let coming = coming_file(&copy.budget());
        until("it is on its way", || coming.exists());
        queues(&copy, "POST", ASSIGN, &with_key(5, "late"));
        joins.join().unwrap()
    });
    assert_eq!(status, 200, "{answer}");
    copy.is_like(&another);
    let list = answer["kept_queue"].as_str();
    let list = open_reader(list.expect("a list").as_ref()).unwrap();
    let waits = "SELECT count(*) FROM queue WHERE state = 'queued' AND key LIKE '%/late'";
    assert_eq!(list.query_row(waits, [], |row| row.get(0)), Ok(1));
}

/// What only this machine has is kept twice: each change is in the list, and all of them in the file that is
/// kept. So nobody is asked.
#[test]
fn a_copy_that_went_its_own_way_brings_its_changes() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    assert_eq!(copy.ask("DELETE", "/v1/sync/main", &Value::Null).0, 200);
    copy.assign(50);
    let own = copy.log();
    let file = main.device_for(relay.address());
    let (status, answer) = copy.connect_with(&file, false);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["sync"]["conflicts"], 1, "{answer}");
    // Whoever connected is told, at each door.
    assert_eq!(answer["only_here"], 1);
    let did = answer["did"].as_str().unwrap();
    let told = "This computer has a copy of its budget. 1 change that only this computer had is under \
                Conflicts.";
    assert!(did.ends_with(told), "{did}");
    copy.is_like(&main);
    let kept = open_reader(answer["kept"].as_str().unwrap().as_ref()).unwrap();
    assert_eq!(whole_after(&kept, 0).unwrap().len(), own.len());
    let list = copy.get("/v1/sync/conflicts");
    let one = &list["conflicts"][0];
    assert_eq!(one["mine"]["did"], "Assigned 50.00 to Groceries", "{list}");
    assert_eq!(
        (&one["why"], &one["mine"]["here"]),
        (&json!("only_here"), &json!(true))
    );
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

/// Every change that somebody was told is saved is in the budget that was kept, or on the main server
/// when it was made after that. Every other one was refused and is in neither. No write is without an
/// answer.
#[test]
fn a_write_while_it_joins_is_kept_or_refused() {
    let (main, copy) = (Pc::with_the_sample(), Pc::with_another());
    let relay = Relay::start(main.network()).unwrap();
    let file = main.device_for(relay.address());
    let is_over = AtomicBool::new(false);
    let write = |who: usize| {
        let (mut saved, mut refused) = (Vec::new(), Vec::new());
        while !is_over.load(Ordering::Relaxed) {
            let reason = format!("{who} says {}", saved.len() + refused.len());
            let body = json!({"category": "Groceries", "add": 1, "reason": reason});
            let answer = copy.ask("POST", "/v1/assign", &body);
            if answer.0 == 200 {
                assert!(answer.1.get("queued").is_none(), "{}", answer.1);
                saved.push(reason);
            } else {
                // Those that waited were made for the budget that is no more (R53).
                assert_eq!(refusal(&answer).1, ANOTHER);
                refused.push(reason);
            }
        }
        (saved, refused)
    };
    let (saved, refused, answer) = thread::scope(|scope| {
        let end = SetsAtTheEnd(&is_over);
        let writers: Vec<_> = (0..4).map(|who| scope.spawn(move || write(who))).collect();
        until("somebody wrote", || copy.version() > 10);
        let answer = copy.connect_with(&file, true);
        thread::sleep(Duration::from_millis(50));
        drop(end);
        let (mut saved, mut refused) = (Vec::new(), Vec::new());
        for one in writers {
            let (its_saved, its_refused) = one.join().unwrap();
            saved.extend(its_saved);
            refused.extend(its_refused);
        }
        (saved, refused, answer)
    });
    assert_eq!(answer.0, 200, "{}", answer.1);
    copy.is_like(&main);
    let reasons = |path: &Path| -> Vec<String> {
        let sql = open_reader(path).unwrap();
        let all = "SELECT reason FROM changes WHERE reason LIKE '_ says %'";
        let mut all = sql.prepare(all).unwrap();
        let all = all.query_map([], |row| row.get(0)).unwrap();
        all.map(Result::unwrap).collect()
    };
    let kept = reasons(answer.1["kept"].as_str().unwrap().as_ref());
    let there = reasons(&main.budget());
    assert!(!kept.is_empty() && !there.is_empty());
    let mut all: Vec<_> = kept.into_iter().chain(there).collect();
    all.sort();
    let mut saved = saved;
    saved.sort();
    assert_eq!(all, saved, "{refused:?}");
}

/// The same when its own budget is the beginning of the other one. What was saved here before is a
/// change that the main server does not have, so it is in the list. One that came after it is made there.
#[test]
fn a_write_while_the_same_budget_joins_is_never_lost() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let file = main.device_for(relay.address());
    let mut was = [0, 0, 0];
    for round in 0..12 {
        copy.ask("DELETE", "/v1/sync/main", &Value::Null);
        main.assign(1);
        let before = main.version();
        let assign = json!({"category": "Groceries", "add": 1});
        let (wrote, joined) = thread::scope(|scope| {
            let wrote = scope.spawn(|| {
                thread::sleep(Duration::from_millis(round));
                copy.ask("POST", "/v1/assign", &assign)
            });
            let joined = copy.connect_with(&file, false);
            (wrote.join().unwrap(), joined)
        });
        assert_eq!(joined.0, 200, "{}", joined.1);
        if wrote.0 != 200 {
            // It waited while the budget was replaced, and was made for the one before (R53).
            assert_eq!(refusal(&wrote).1, ANOTHER);
            assert_eq!(main.version(), before);
            was[2] += 1;
        } else if main.version() == before {
            let list = copy.get("/v1/sync/conflicts");
            assert_eq!(list["conflicts"].as_array().unwrap().len(), 1, "{list}");
            let path = format!("/v1/sync/conflicts/{}", list["conflicts"][0]["conflict"]);
            let (status, answer) = copy.ask("POST", &path, &json!({"keep": "theirs"}));
            assert_eq!(status, 200, "{answer}");
            was[0] += 1;
        } else {
            assert_eq!(main.version(), before + 1, "it is on the main server, once");
            assert_eq!(copy.sync()["conflicts"], 0);
            was[1] += 1;
        }
        copy.gets_all_of(&main);
        copy.is_like(&main);
    }
    let [before, after, refused] = was;
    eprintln!("{before} were before it, {after} after it, and {refused} refused");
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
