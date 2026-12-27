//! A change that is made on a copy goes through its queue to the main server, and is answered from what
//! the log brings (R12 to R17, R26, R31).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use kanz_core::Date;
use kanz_relay::{Does, Relay, Rule};
use kanz_store::{Numbers, REAL_NUMBERS_END};
use serde_json::{Value, json};

use crate::joining::refusal;
use crate::pc::{Pc, TOKEN, agent, hear, until};

pub const ASSIGN: &str = "/v1/assign";
const SETUP: &str = "/v1/setup";
const LOG: &str = "/v1/copy/log";

pub fn two() -> (Pc, Pc, Relay) {
    let (main, copy) = (Pc::with_the_sample(), Pc::empty());
    let relay = copy.follow(&main);
    (main, copy, relay)
}

/// How often the main server was asked for something.
pub fn asked_for(relay: &Relay, of: &str) -> usize {
    let all = relay.passed();
    all.iter().filter(|one| one.line.contains(of)).count()
}

pub fn with_key(add: i64, key: &str) -> Value {
    json!({"category": "Groceries", "add": add, "idempotency_key": key})
}

/// The log of a machine, read.
fn log(pc: &Pc) -> Vec<Value> {
    let all = pc.log();
    all.iter()
        .map(|one| serde_json::from_str(one).unwrap())
        .collect()
}

/// The keys in the log of a machine, as their callers gave them.
pub fn keys(pc: &Pc) -> Vec<String> {
    let all = log(pc);
    let given = |one: &Value| Some(one["key"].as_str()?.split_once('/')?.1.to_owned());
    all.iter().filter_map(given).collect()
}

/// How often a key is in the log of a machine.
pub fn times(pc: &Pc, key: &str) -> usize {
    keys(pc).iter().filter(|one| *one == key).count()
}

/// The states of the queue, in its order, and that no row that is over keeps its input. That one is over is
/// written a moment after the budget has it, and this waits for that.
pub fn rows(pc: &Pc) -> Vec<String> {
    let sql = rusqlite::Connection::open(pc.file("queue.db")).unwrap();
    let mut is_over = sql
        .prepare("SELECT key FROM queue WHERE state = 'sent'")
        .unwrap();
    until("what is in the budget is over in the queue", || {
        let sent = is_over.query_map([], |row| row.get(0)).unwrap();
        let sent: Vec<String> = sent.map(Result::unwrap).collect();
        // Without its budget nobody knows.
        let budget = kanz_store::open_reader(&pc.budget());
        sent.is_empty()
            || budget.is_err()
            || !sent.iter().any(|key| {
                let has = "SELECT count(*) FROM applications WHERE idempotency_key = ?1";
                let many = budget
                    .as_ref()
                    .unwrap()
                    .query_row(has, [key], |row| row.get(0));
                many.unwrap_or(0_i64) > 0
            })
    });
    let says = "SELECT state, version, input FROM queue ORDER BY position";
    let mut read = sql.prepare(says).unwrap();
    let all = read.query_map([], |row| {
        let (state, version): (String, Option<i64>) = (row.get(0)?, row.get(1)?);
        let input: Option<String> = row.get(2)?;
        assert_eq!(state == "saved", input.is_none() && version.is_some());
        Ok(state)
    });
    all.unwrap().map(Result::unwrap).collect()
}

/// R12, R15: the caller gets what the main server made of it, in the words and numbers of the log.
#[test]
fn a_change_on_a_copy_is_made_on_the_main_server() {
    let (main, copy, relay) = two();
    let before = main.version();
    let body = json!({
        "category": "Groceries", "add": 25, "idempotency_key": "one", "reason": "For the week",
        "patch": true, "based_on": before,
    });
    let (status, opened, answer) = copy.hear("POST", ASSIGN, &body);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(opened, copy.opened());
    assert_eq!(answer["did"], "Assigned 25.00 to Groceries");
    assert_eq!(answer["version"], before + 1);
    assert!(answer.get("queued").is_none(), "{answer}");
    assert_eq!(answer["undo"]["change"], answer["change"]);
    assert_eq!(answer["patch"].as_array().unwrap().len(), 1, "{answer}");
    copy.is_like(&main);
    let last = log(&main).pop().unwrap();
    assert_eq!(last["change"]["door"], "app");
    assert_eq!(last["change"]["reason"], "For the week");
    assert_eq!(last["input"]["add"], 25);
    assert_eq!(last["made_on"], "2026-12-15");
    let key = last["key"].as_str().unwrap();
    assert!(key.ends_with("/one") && key.len() == 16 + 4, "{key}");
    assert_eq!(rows(&copy), ["saved"]);

    // R13: a retry gets the first answer, and the main server is not asked again.
    let asked = asked_for(&relay, ASSIGN);
    let again = copy.hear("POST", ASSIGN, &body);
    assert_eq!((again.0, again.2), (200, answer));
    let mut other = body.clone();
    other["add"] = json!(26);
    let refused = copy.ask("POST", ASSIGN, &other);
    assert_eq!(refusal(&refused).0, "key_reused");
    assert_eq!(asked_for(&relay, ASSIGN), asked);

    // Undo and redo go the same way.
    for (path, did) in [("/v1/undo", "Undone: "), ("/v1/redo", "Redone: ")] {
        let (status, answer) = copy.ask("POST", path, &json!({}));
        assert_eq!(status, 200, "{answer}");
        let said = answer["did"].as_str().unwrap();
        assert!(said.starts_with(did), "{said}");
    }
    copy.is_like(&main);
    assert_eq!(rows(&copy), ["saved"; 3]);
    assert_eq!(copy.state(), "connected");
}

/// `Kanz-Door`: History says who made it, on whichever machine that was. Only a device may say so.
#[test]
fn history_says_by_which_door_it_was_made_on_the_copy() {
    let (main, copy, _relay) = two();
    for (says, door) in [
        (None, "app"),
        (Some("cli"), "cli"),
        (Some("mcp"), "mcp"),
        // The owner on this computer is no script.
        (Some("api"), "app"),
        (Some("budget"), "app"),
    ] {
        let request = agent()
            .post(format!("{}{ASSIGN}", copy.here()))
            .header("authorization", format!("Bearer {}", crate::pc::TOKEN));
        let request = match says {
            Some(says) => request.header("kanz-door", says),
            None => request,
        };
        let body = json!({"category": "Groceries", "add": 1}).to_string();
        assert_eq!(request.send(body).unwrap().status(), 200);
        let last = log(&main).pop().unwrap();
        assert_eq!(last["change"]["door"], door, "{says:?}");
    }
    let (status, script) = copy.ask(
        "POST",
        "/v1/admin/connections",
        &json!({"name": "Quarterly sheet"}),
    );
    assert_eq!(status, 200, "{script}");
    let ask = |add: i64| {
        let answer = agent()
            .post(format!("{}{ASSIGN}", copy.here()))
            .header(
                "authorization",
                format!("Bearer {}", script["token"].as_str().unwrap()),
            )
            .send(json!({"category": "Groceries", "add": add}).to_string());
        let mut answer = answer.unwrap();
        let text = answer.body_mut().read_to_string().unwrap();
        let body: Value = serde_json::from_str(&text).unwrap();
        (answer.status().as_u16(), body)
    };
    assert_eq!(ask(1).0, 200);
    assert_eq!(log(&main).pop().unwrap()["change"]["door"], "api");

    // R34: it is held to its limits here, and nothing of it reaches the main server.
    let version = main.version();
    let over = ask(6000);
    assert_eq!(refusal(&over).0, "over_limit");
    assert_eq!(rows(&copy).len(), 6);
    assert_eq!(main.version(), version);
}

/// R31: the caller gets the refusal, and nothing is left of the change.
#[test]
fn a_refusal_goes_to_the_caller_and_the_row_goes() {
    let (main, copy, relay) = two();
    let version = main.version();
    let transaction = copy.get("/v1/transactions?limit=1")["transactions"][0]["id"].clone();
    let path = format!("/v1/transactions/{transaction}");
    let (status, answer) = copy.ask("DELETE", &path, &json!({}));
    assert_eq!(status, 200, "{answer}");
    let again = copy.ask("DELETE", &path, &json!({}));
    assert_eq!((again.0, refusal(&again).0), (409, "nothing_to_do"));
    let unknown = json!({"category": "Yachts", "add": 1, "idempotency_key": "y"});
    assert_eq!(copy.ask("POST", ASSIGN, &unknown).0, 404);
    // The same key is free for another write.
    assert_eq!(copy.ask("POST", ASSIGN, &with_key(1, "y")).0, 200);
    // R35: a dry run is answered here.
    let mut dry = with_key(5, "dry");
    dry["dry_run"] = json!(true);
    let (status, answer) = copy.ask("POST", ASSIGN, &dry);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer, main.ask("POST", ASSIGN, &dry).1);
    // A `based_on` that is behind is compared here (R26).
    let stale = json!({"category": "Groceries", "amount": 5, "based_on": version});
    assert_eq!(refusal(&copy.ask("POST", ASSIGN, &stale)).0, "stale");
    assert_eq!(rows(&copy), ["saved", "saved"]);
    assert_eq!(asked_for(&relay, ASSIGN), 1);
    assert_eq!(main.version(), version + 2);
    copy.is_like(&main);
}

/// R12 to R15: an answer that is lost at any byte loses nothing and doubles nothing. The log brings the
/// change, or it is sent again with its key.
#[test]
fn an_answer_that_is_cut_anywhere_is_no_matter() {
    let (main, copy, relay) = two();
    copy.assign(1);
    let whole = relay.passed();
    let whole = whole.iter().rfind(|one| one.line.contains(ASSIGN)).unwrap();
    let all = whole.answered;
    let mut lost = 0;
    for bytes in (0..all).step_by(23) {
        let key = format!("cut-{bytes}");
        relay.set([Rule::once(ASSIGN, Does::CutsAfter(bytes))]);
        let (status, answer) = copy.ask("POST", ASSIGN, &with_key(1, &key));
        assert_eq!(status, 200, "{bytes} of {all}: {answer}");
        assert!(answer["change"].is_i64(), "{bytes} of {all}: {answer}");
        assert_eq!(times(&main, &key), 1, "{bytes} of {all}");
        lost += 1;
    }
    assert!(lost > 10);
    copy.gets_all_of(&main);
    copy.is_like(&main);
    assert!(rows(&copy).iter().all(|state| state == "saved"));
}

/// From now on the log is two seconds behind. The one that was open is not.
pub fn has_a_late_log(copy: &Pc, relay: &Relay) {
    let logs = asked_for(relay, LOG);
    relay.set([Rule::always(LOG, Does::Waits(Duration::from_secs(2)))]);
    relay.cut();
    until("the log is open again", || asked_for(relay, LOG) > logs);
    until("it is connected", || copy.state() == "connected");
}

/// Has a change on its way when the network goes, before or after the main server has it. Two ask for it
/// and are told that it is queued, at the same time (R13). It is in the budget of the copy by then.
pub fn lose(main: &Pc, copy: &Pc, relay: &Relay, add: &Value, arrives: bool) {
    let key = add["idempotency_key"].as_str().unwrap();
    if arrives {
        // Nothing of it is here when the network goes.
        has_a_late_log(copy, relay);
    } else {
        relay.set([Rule::once(ASSIGN, Does::Loses)]);
    }
    let (first, retry) = thread::scope(|scope| {
        let first = scope.spawn(|| copy.ask("POST", ASSIGN, add));
        until("it is on its way", || rows(copy) == ["sent"]);
        let retry = scope.spawn(|| copy.ask("POST", ASSIGN, add));
        if arrives {
            until("it is saved there", || times(main, key) == 1);
        }
        relay.hold();
        (first.join().unwrap(), retry.join().unwrap())
    });
    // What is still on its way gets nowhere.
    relay.close();
    relay.set([]);
    assert_eq!(first, retry);
    let (status, answer) = first;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["queued"], true, "{answer}");
    assert_eq!(answer["did"], "Assigned 30.00 to Groceries");
    let change = Numbers::TEMPORARY.change;
    assert_eq!(answer["undo"]["change"], change, "{answer}");
    assert_eq!(copy.get("/v1/changes")["changes"][0]["id"], change);
    assert_eq!(rows(copy), ["sent"]);
}

/// The answer and the log are lost: its caller is told that it is queued, and it goes on alone. A retry
/// an hour and a restart later gets the first answer (R13). The changes that are made meanwhile are sent
/// after it (R16).
#[test]
fn a_change_whose_answer_never_comes_is_queued_and_saved_once() {
    for arrives in [true, false] {
        let (main, mut copy, relay) = two();
        let add = with_key(30, "lost");
        lose(&main, &copy, &relay, &add, arrives);
        let sync = copy.sync();
        assert_eq!(sync["text"], "Offline, 1 change queued", "{sync}");
        assert_eq!(sync["queued"], 1);
        let later = copy.ask("POST", ASSIGN, &with_key(1, "later")).1;
        assert_eq!(later["queued"], true, "{later}");
        assert_eq!(rows(&copy), ["sent", "queued"]);
        assert_eq!(copy.ask("POST", ASSIGN, &add).1["queued"], true);
        copy.stop();
        for pc in [&copy, &main] {
            pc.clock.set(Date::new(2026, 12, 15).unwrap(), 10, 12);
        }
        copy.start();
        assert_eq!(copy.ask("POST", ASSIGN, &add).1["queued"], true);
        relay.open();
        copy.sync_now();
        until("it is up to date", || copy.sync()["text"] == "Up to date");
        assert_eq!(rows(&copy), ["saved", "saved"]);
        assert_eq!((times(&main, "lost"), times(&main, "later")), (1, 1));
        let (status, answer) = copy.ask("POST", ASSIGN, &add);
        assert_eq!(status, 200, "{answer}");
        assert!(answer.get("queued").is_none(), "{answer}");
        assert_eq!(answer["did"], "Assigned 30.00 to Groceries");
        let all = log(&main);
        let [first, second] = all.last_chunk().unwrap();
        assert!(first["key"].as_str().unwrap().ends_with("/lost"));
        assert_eq!(answer["change"], first["change"]["id"]);
        for one in [first, second] {
            // They were made an hour ago.
            assert_eq!(one["made_at"], 1_797_325_920);
        }
        copy.is_like(&main);
    }
}

/// R14, R20: the number that the copy would have guessed is another account's by the time the change is saved.
/// So what a queued change adds has a temporary one, and the one of the main server later.
#[test]
fn a_queued_answer_has_a_number_that_nothing_else_gets() {
    let (main, copy, relay) = two();
    let named = |answer: &Value, name: &str| {
        let all = answer["effect"]["accounts"].as_array().unwrap();
        let one = all.iter().find(|one| one["name"] == name);
        one.unwrap_or_else(|| panic!("{name}: {answer}")).clone()
    };
    let add = |name: &str| json!({"action": "add", "what": "account", "kind": "cash", "name": name, "balance": 500});
    let mut asks = add("Holiday cash");
    let mut guess = asks.clone();
    guess["dry_run"] = json!(true);
    let guess = named(&copy.ask("POST", SETUP, &guess).1, "Holiday cash");
    assert!(guess["id"].as_i64() <= Some(REAL_NUMBERS_END), "{guess}");

    asks["idempotency_key"] = json!("waits");
    relay.set([Rule::once(SETUP, Does::Loses)]);
    let (status, first) = thread::scope(|scope| {
        let first = scope.spawn(|| copy.ask("POST", SETUP, &asks));
        until("it is on its way", || rows(&copy) == ["sent"]);
        relay.hold();
        first.join().unwrap()
    });
    relay.close();
    assert_eq!((status, &first["queued"]), (200, &json!(true)), "{first}");
    assert_eq!(first["record"], Numbers::TEMPORARY.record);
    // Its name and its figures are there.
    let mut numbered = guess.clone();
    numbered["id"] = first["record"].clone();
    assert_eq!(named(&first, "Holiday cash"), numbered);

    let (status, other) = main.ask("POST", SETUP, &add("Other bank"));
    assert_eq!(status, 200, "{other}");
    assert_eq!(named(&other, "Other bank")["id"], guess["id"]);

    relay.open();
    copy.sync_now();
    until("it is saved", || rows(&copy) == ["saved"]);
    let (status, answer) = copy.ask("POST", SETUP, &asks);
    assert_eq!(status, 200, "{answer}");
    let made = named(&answer, "Holiday cash");
    assert_eq!(made["id"], answer["record"]);
    assert!(made["id"].as_i64() > guess["id"].as_i64(), "{made}");
    assert!(made["id"].as_i64() <= Some(REAL_NUMBERS_END), "{made}");
    assert_eq!(times(&main, "waits"), 1);
    until("it is up to date", || copy.state() == "connected");
    copy.is_like(&main);
}

/// R13: an older file is put in the place of the copy's `kanz.db` by hand. A change that was saved is told
/// as one that is not known yet, until the log has brought it again. When a backup took it away on the main
/// server too, that is said, once the copy has everything.
#[test]
fn a_change_that_is_not_here_yet_is_not_taken_for_a_lost_one() {
    let (mut main, mut copy, relay) = two();
    let [older, before] = [copy.file("older.db"), main.file("before.db")];
    kanz_store::copy_file(&copy.budget(), &older).unwrap();
    kanz_store::copy_file(&main.budget(), &before).unwrap();
    let add = with_key(30, "once");
    let (status, first) = copy.ask("POST", ASSIGN, &add);
    assert_eq!(status, 200, "{first}");

    copy.stop();
    std::fs::remove_file(copy.budget()).unwrap();
    std::fs::rename(&older, copy.budget()).unwrap();
    relay.close();
    copy.start();
    until("it is offline", || copy.state() == "offline");
    let (status, answer) = copy.ask("POST", ASSIGN, &add);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        (&answer["queued"], &answer["did"]),
        (&json!(true), &first["did"])
    );
    relay.open();
    // It waits for the log now.
    let (status, answer) = until_it_is_known(&copy, &add);
    assert_eq!(
        (status, &answer["change"]),
        (200, &first["change"]),
        "{answer}"
    );
    assert_eq!(times(&main, "once"), 1);
    copy.is_like(&main);

    main.stop();
    kanz_commands::restore(&main.budget(), &before, main.clock.now()).unwrap();
    main.start();
    drop(relay);
    let again = Relay::start(main.network()).unwrap();
    let file = main.device_for(again.address());
    let (status, answer) = copy.connect_with(&file, false);
    assert_eq!(status, 200, "{answer}");
    copy.gets_all_of(&main);
    // Whoever asks again is led to where a person chooses about it.
    let gone = copy.ask("POST", ASSIGN, &add);
    let (_, message, next) = refusal(&gone);
    assert_eq!(message, "The budget does not have this change.");
    assert!(
        next.starts_with("It is kept under Conflicts, with the number "),
        "{next}"
    );
    assert_eq!((times(&main, "once"), times(&copy, "once")), (0, 0));
}

/// The file of the budget is lost while a change waits, and the main server does not answer. Another
/// budget does not take the change along without a word. Once somebody said so, the answer names where the
/// list is.
#[test]
fn what_waits_for_a_budget_that_is_lost_is_asked_about() {
    for is_damaged in [false, true] {
        let (main, mut copy, relay) = two();
        lose(&main, &copy, &relay, &with_key(30, "waits"), false);
        copy.stop();
        std::fs::remove_file(copy.budget()).unwrap();
        if is_damaged {
            std::fs::write(copy.budget(), "This was a budget once.").unwrap();
        }
        copy.start();
        until("it is offline", || copy.state() == "offline");
        let another = Pc::with_another();
        let file = another.device_for(another.network());
        let before = copy.names("backups");
        let refused = copy.connect_with(&file, false);
        let (code, message, next) = refusal(&refused);
        assert_eq!(code, "needs_choice");
        assert_eq!(
            message,
            "This computer has another budget, and the file of it is missing or damaged. 1 change is \
             queued. If you replace the budget, it is never sent and leaves the list."
        );
        assert!(next.starts_with("To keep it, let this computer get its budget"));
        assert_eq!(rows(&copy), ["sent"]);
        assert_eq!(copy.names("backups"), before);

        if is_damaged {
            // What `next` says to do.
            relay.open();
            assert_eq!(copy.sync_now()["state"], "connected");
            until("it is saved", || rows(&copy) == ["saved"]);
            assert_eq!(times(&main, "waits"), 1);
            copy.is_like(&main);
            continue;
        }
        let (status, answer) = copy.connect_with(&file, true);
        assert_eq!(status, 200, "{answer}");
        assert_eq!(
            (&answer["kept"], &answer["sync"]["queued"]),
            (&Value::Null, &json!(0))
        );
        let queue = std::path::Path::new(answer["kept_queue"].as_str().unwrap());
        assert_eq!(queue.parent().unwrap(), copy.file("backups"));
        let queue = rusqlite::Connection::open(queue).unwrap();
        let waits = "SELECT count(*) FROM queue WHERE state = 'sent' AND input IS NOT NULL";
        let waits: i64 = queue.query_row(waits, [], |row| row.get(0)).unwrap();
        assert_eq!(waits, 1);
        assert!(rows(&copy).is_empty());
        copy.is_like(&another);

        // Nothing waits now, and a budget that is lost is no reason to ask.
        copy.stop();
        std::fs::remove_file(copy.budget()).unwrap();
        copy.start();
        let file = main.device_for(main.network());
        let (status, answer) = copy.connect_with(&file, false);
        assert_eq!(status, 200, "{answer}");
        assert_eq!(
            (&answer["kept"], &answer["kept_queue"]),
            (&Value::Null, &Value::Null)
        );
        copy.is_like(&main);
    }
}

/// Asks with the same key until the answer is no `queued` any more.
fn until_it_is_known(pc: &Pc, asks: &Value) -> (u16, Value) {
    let mut last = (0, Value::Null);
    until("it is known", || {
        last = pc.ask("POST", ASSIGN, asks);
        assert_eq!(last.0, 200, "{}", last.1);
        last.1.get("queued").is_none()
    });
    last
}

/// R17, R26: the main server saves something of its own before the change comes there. The copy
/// compares it again by itself, whether the log or the answer is first, with no other change there.
#[test]
fn a_change_that_comes_late_goes_on_by_itself() {
    let log_is_late = Rule::always(LOG, Does::Waits(Duration::from_millis(200)));
    let answer_is_later = Rule::once(ASSIGN, Does::Waits(Duration::from_millis(700)));
    for rules in [
        vec![log_is_late.clone()],
        vec![log_is_late, answer_is_later],
    ] {
        let (main, copy, relay) = two();
        relay.set(rules);
        relay.cut();
        until("the log is open again", || asked_for(&relay, LOG) == 2);
        assert_eq!(copy.sync_now()["state"], "connected");
        main.assign(7);
        let (status, answer) = copy.ask("POST", ASSIGN, &with_key(3, "late"));
        assert_eq!(status, 200, "{answer}");
        assert!(answer.get("queued").is_none(), "{answer}");
        assert_eq!(asked_for(&relay, ASSIGN), 2, "it was not late");
        assert_eq!(times(&main, "late"), 1);
        assert_eq!(main.version(), copy.version());
        copy.is_like(&main);
    }

    // What its caller had not seen is in the way, and the caller hears of it (R26).
    let (main, copy, relay) = two();
    relay.set([Rule::always(LOG, Does::Waits(Duration::from_millis(200)))]);
    relay.cut();
    until("the log is open again", || asked_for(&relay, LOG) == 2);
    assert_eq!(copy.sync_now()["state"], "connected");
    let version = copy.version();
    main.assign(7);
    let set = json!({"category": "Groceries", "amount": 5, "based_on": version});
    let refused = copy.ask("POST", ASSIGN, &set);
    assert_eq!(refusal(&refused).0, "stale");
    assert_eq!(refused.1["changes"][0]["did"], "Assigned 7.00 to Groceries");
    assert!(rows(&copy).is_empty());
    assert_eq!(main.version(), version + 1);
}

/// R47: two that are made at once on a copy see each other, as on one machine, and none is lost while
/// the main server is changed too.
#[test]
fn changes_that_are_made_at_once_go_one_after_the_other() {
    let (main, copy, _relay) = two();
    let version = copy.version();
    let set = |amount: i64| {
        let body = json!({"category": "Groceries", "amount": amount, "based_on": version});
        copy.ask("POST", ASSIGN, &body)
    };
    let (one, two) = thread::scope(|scope| {
        let one = scope.spawn(|| set(310));
        let two = scope.spawn(|| set(320));
        (one.join().unwrap(), two.join().unwrap())
    });
    let mut both = [one.0, two.0];
    both.sort_unstable();
    assert_eq!(both, [200, 409], "{} {}", one.1, two.1);
    let refused = if one.0 == 409 { &one } else { &two };
    assert_eq!(refusal(refused).0, "stale");
    assert_eq!(refused.1["changes"].as_array().unwrap().len(), 1);

    thread::scope(|scope| {
        for who in 0..4 {
            let (copy, main) = (&copy, &main);
            scope.spawn(move || {
                for turn in 0..10 {
                    let pc = if who == 3 { main } else { copy };
                    let key = format!("{who}-{turn}");
                    let (status, answer) = pc.ask("POST", ASSIGN, &with_key(1, &key));
                    assert_eq!(status, 200, "{answer}");
                    assert!(answer.get("queued").is_none(), "{answer}");
                }
            });
        }
    });
    for who in 0..4 {
        for turn in 0..10 {
            assert_eq!(times(&main, &format!("{who}-{turn}")), 1);
        }
    }
    copy.gets_all_of(&main);
    copy.is_like(&main);
    assert_eq!(rows(&copy), ["saved"; 31]);
}

/// Asks for a change with one key three times, while another one is on its way. None of the three has a
/// row by then. Whoever asks is told once the machine at `url` answers, also when that one stops.
fn three_at_once(url: &str, key: &str) -> Vec<thread::JoinHandle<(u16, Value)>> {
    let ask = |_| {
        let (url, body) = (url.to_owned(), with_key(30, key));
        thread::spawn(move || {
            let (status, _, answer) = hear(&url, "POST", ASSIGN, &body);
            (status, answer)
        })
    };
    (0..3).map(ask).collect()
}

/// What all of them were told, which has to be the same.
fn told(all: Vec<thread::JoinHandle<(u16, Value)>>) -> (u16, Value) {
    let mut all: Vec<_> = all.into_iter().map(|one| one.join().unwrap()).collect();
    let last = all.pop().unwrap();
    assert!(all.iter().all(|one| *one == last), "{all:?} and {last:?}");
    last
}

/// R13: a retry that comes while its first try still waits for its turn, and has no row yet. Whatever ends
/// it, nobody is told that nothing was changed when the change is in the queue.
#[test]
fn a_retry_that_waits_with_its_first_try_is_told_the_same() {
    thread::scope(|scope| {
        for ends in ["it is saved", "the server stops", "the connection goes"] {
            scope.spawn(move || a_retry_until(ends));
        }
    });
}

fn a_retry_until(ends: &str) {
    let (main, mut copy, relay) = two();
    let long = Does::Waits(Duration::from_secs(1));
    let mut rules = vec![Rule::once(ASSIGN, long), Rule::always(LOG, long)];
    if ends != "it is saved" {
        // The second one gets nowhere.
        rules.push(Rule::always(ASSIGN, Does::Loses));
    }
    let logs = asked_for(&relay, LOG);
    relay.set(rules);
    relay.cut();
    until("the log is open again", || asked_for(&relay, LOG) > logs);
    until("it is connected", || copy.state() == "connected");
    let url = copy.here();
    let first = {
        let url = url.clone();
        thread::spawn(move || hear(&url, "POST", ASSIGN, &with_key(1, "first")))
    };
    until("it is on its way", || rows(&copy) == ["sent"]);
    let all = three_at_once(&url, "retried");
    until("they have their turn", || rows(&copy).len() == 2);
    assert_eq!(first.join().unwrap().0, 200, "{ends}");
    match ends {
        "the server stops" => copy.stop(),
        "the connection goes" => relay.close(),
        _ => {}
    }
    let (status, answer) = told(all);
    assert_eq!(status, 200, "{ends}: {answer}");
    assert_eq!(answer["did"], "Assigned 30.00 to Groceries");
    assert_eq!(
        answer.get("queued").is_some(),
        ends != "it is saved",
        "{ends}"
    );
    assert_eq!(times(&main, "retried"), usize::from(ends == "it is saved"));

    relay.set([]);
    match ends {
        "the server stops" => copy.start(),
        "the connection goes" => relay.open(),
        _ => {}
    }
    assert_eq!(copy.sync_now()["state"], "connected", "{ends}");
    until("all is saved", || rows(&copy) == ["saved", "saved"]);
    let (status, answer) = copy.ask("POST", ASSIGN, &with_key(30, "retried"));
    assert_eq!(status, 200, "{ends}: {answer}");
    assert!(answer["change"].is_i64(), "{ends}: {answer}");
    assert_eq!(times(&main, "retried"), 1, "{ends}");
    copy.is_like(&main);
}

/// R13, R31: the same when the main server refuses it. All are told so, and none of them makes it after all.
#[test]
fn a_retry_that_waits_with_its_first_try_is_refused_with_it() {
    let (main, copy, relay) = two();
    let transaction = copy.get("/v1/transactions?limit=1")["transactions"][0]["id"].clone();
    let path = format!("/v1/transactions/{transaction}");
    // The deletion is slow, and the next change fails for good.
    let (at, asked) = fails(main.network(), 3);
    relay.leads_to(at);
    let long = Does::Waits(Duration::from_secs(1));
    let logs = asked_for(&relay, LOG);
    relay.set([Rule::always(&path, long), Rule::always(LOG, long)]);
    relay.cut();
    until("the log is open again", || asked_for(&relay, LOG) > logs);
    until("it is connected", || copy.state() == "connected");
    let url = copy.here();
    let first = {
        let url = url.clone();
        thread::spawn(move || hear(&url, "DELETE", &path, &json!({})))
    };
    until("it is on its way", || rows(&copy) == ["sent"]);
    let all = three_at_once(&url, "retried");
    assert_eq!(first.join().unwrap().0, 200);
    let (status, answer) = told(all);
    assert!(status >= 500, "{answer}");
    assert_eq!(asked.load(Ordering::SeqCst), 3);
    assert_eq!(
        (times(&main, "retried"), rows(&copy)),
        (0, vec!["saved".to_owned()])
    );
    // It is a new change from here on.
    assert_eq!(copy.ask("POST", ASSIGN, &with_key(30, "retried")).0, 200);
    assert_eq!(times(&main, "retried"), 1);
}

/// R13: the change has its row and is on its way when the retry comes. That one is told the same, and is no
/// new change once the row is gone.
#[test]
fn a_retry_of_a_change_on_its_way_is_refused_with_it() {
    let (main, copy, relay) = two();
    let (at, asked) = fails(main.network(), 3);
    relay.leads_to(at);
    let add = with_key(30, "retried");
    let (first, retry) = thread::scope(|scope| {
        let first = scope.spawn(|| copy.ask("POST", ASSIGN, &add));
        until("it is on its way", || rows(&copy) == ["sent"]);
        let retry = scope.spawn(|| copy.ask("POST", ASSIGN, &add));
        (first.join().unwrap(), retry.join().unwrap())
    });
    assert!(first.0 >= 500, "{}", first.1);
    assert_eq!(first, retry);
    assert_eq!(asked.load(Ordering::SeqCst), 3);
    assert_eq!((times(&main, "retried"), rows(&copy).len()), (0, 0));
}

/// The log is behind from now on, so that the copy does not know what the main server does.
pub fn log_is_behind(relay: &Relay, copy: &Pc, by: Duration) {
    let logs = asked_for(relay, LOG);
    relay.set([Rule::always(LOG, Does::Waits(by))]);
    relay.cut();
    until("the log is open again", || asked_for(relay, LOG) > logs);
    until("it is connected", || copy.state() == "connected");
}

/// R13, R31: the first caller gives up, and a retry waits when the change is refused. The refusal goes to
/// that one, and nothing is left of the change.
#[test]
fn a_retry_that_waits_when_the_first_try_gave_up_is_told_of_a_refusal() {
    let (main, copy, relay) = two();
    let slow = Duration::from_millis(500);
    log_is_behind(&relay, &copy, slow);
    let version = copy.version();
    main.assign(7);
    relay.set([
        Rule::always(LOG, Does::Waits(slow)),
        Rule::once(ASSIGN, Does::Waits(2 * slow)),
    ]);
    let set = json!({
        "category": "Groceries", "amount": 5, "based_on": version, "idempotency_key": "given-up"
    });
    let body = set.to_string();
    let here = copy.here();
    let at = here.strip_prefix("http://").unwrap();
    let head = format!(
        "POST {ASSIGN} HTTP/1.1\r\nhost: {at}\r\nauthorization: Bearer {TOKEN}\r\n\
         content-type: application/json\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    let mut first = TcpStream::connect(at).unwrap();
    first.write_all((head + &body).as_bytes()).unwrap();
    until("it is on its way", || rows(&copy) == ["sent"]);
    drop(first);
    let refused = copy.ask("POST", ASSIGN, &set);
    assert_eq!(refusal(&refused).0, "stale");
    assert_eq!(copy.sync()["conflicts"], 0);
    assert!(rows(&copy).is_empty());
    assert_eq!(times(&main, "given-up"), 0);
}

/// R26: a change is checked again on its exact input, which has what was looked up here. Its caller hears
/// of it in the words that it sent.
#[test]
fn a_change_that_does_not_fit_any_more_is_refused_in_the_words_of_its_caller() {
    let (main, copy, relay) = two();
    let there = |path: &str, body: Value| {
        let (status, answer) = main.ask("POST", path, &body);
        assert_eq!(status, 200, "{answer}");
    };
    let slow = Duration::from_millis(400);
    let delete = |name: &str| json!({"action": "delete", "what": "category", "target": name, "into": "Eating out"});

    log_is_behind(&relay, &copy, slow);
    there(SETUP, delete("Groceries"));
    let refused = copy.ask("POST", ASSIGN, &json!({"category": "Groceries", "add": 5}));
    let (code, message, _) = refusal(&refused);
    assert_eq!(
        (code, message),
        ("not_found", "There is no category called \"Groceries\".")
    );

    // An amount that nobody gave: the copy worked it out from what was owed.
    copy.gets_all_of(&main);
    let owed = copy.get("/v1/loans/Car%20loan")["loan"]["owed"]["milli"].clone();
    let all_but_100 = owed.as_i64().unwrap() / 1000 - 100;
    let path = "/v1/loans/Car%20loan/payments";
    log_is_behind(&relay, &copy, slow);
    there(path, json!({"amount": all_but_100}));
    let refused = copy.ask("POST", path, &json!({}));
    let (code, message, next) = refusal(&refused);
    assert_eq!(
        (code, next),
        ("stale", "Make it again if that is right."),
        "{message}"
    );
    assert_eq!(
        message,
        "The budget was changed in the meantime, so nothing was done. It would have been: Recorded a \
         payment of 1\u{202f}450.00 on Car loan. Now it would be: Recorded a payment of 100.00 on Car loan."
    );
    assert!(rows(&copy).is_empty());
    copy.gets_all_of(&main);
    copy.is_like(&main);
}

/// A change that the main server never takes would hold up every other one. It is refused before it is in
/// the queue, and the largest one that is not gets there.
#[test]
fn a_change_that_is_too_large_to_send_is_refused() {
    let (main, copy, relay) = two();
    let with = |reason: usize| {
        json!({
            "category": "Groceries", "add": 1, "idempotency_key": "large",
            "reason": "x".repeat(reason),
        })
    };
    let all = kanz_commands::LARGEST_BODY - with(0).to_string().len();
    // What is added on its way: the name of this computer in the key, the days and the version.
    let mut fits = None;
    for less in (0..400).step_by(20) {
        let answer = copy.ask("POST", ASSIGN, &with(all - less));
        if answer.0 == 200 {
            fits = Some(less);
            break;
        }
        let (code, message, next) = refusal(&answer);
        assert_eq!(code, "invalid_input");
        assert_eq!(message, "This change is larger than the main server takes.");
        assert_eq!(next, "Make it shorter, or make it in parts.");
        assert!(rows(&copy).is_empty());
        assert_eq!(asked_for(&relay, ASSIGN), 0, "{less}");
    }
    assert!(fits > Some(0), "{fits:?}");
    assert_eq!(times(&main, "large"), 1);
    copy.gets_all_of(&main);
}

/// Something between the two that answers the first changes itself, and leads everything else on.
fn fails(to: SocketAddr, times: usize) -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, count) = (stream.unwrap(), Arc::clone(&count));
            thread::spawn(move || {
                let mut said = vec![0; 16 * 1024];
                let read = stream.read(&mut said).unwrap_or(0);
                let is_a_change = said.starts_with(b"POST");
                if is_a_change && count.fetch_add(1, Ordering::SeqCst) < times {
                    let body = r#"{"code":"internal","message":"It failed."}"#;
                    let head =
                        "HTTP/1.1 500 Internal Server Error\r\ncontent-type: application/json";
                    let length = body.len();
                    let _ = write!(stream, "{head}\r\ncontent-length: {length}\r\n\r\n{body}");
                    return;
                }
                let Ok(mut there) = TcpStream::connect(to) else {
                    return;
                };
                there.write_all(&said[..read]).unwrap();
                let (mut from, mut back) =
                    (stream.try_clone().unwrap(), there.try_clone().unwrap());
                thread::spawn(move || std::io::copy(&mut from, &mut there));
                let _ = std::io::copy(&mut back, &mut stream);
                let _ = stream.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    (at, asked)
}

/// R17: it is sent again after a second, three times in all, and only then counts as refused.
#[test]
fn a_main_server_that_fails_is_asked_three_times() {
    for (failures, saved) in [(2, true), (3, false)] {
        let (main, copy) = (Pc::with_the_sample(), Pc::empty());
        let (at, asked) = fails(main.network(), failures);
        let file = main.device_for(at);
        assert_eq!(copy.connect_with(&file, false).0, 200);
        let begun = Instant::now();
        let answer = copy.ask("POST", ASSIGN, &with_key(1, "failed"));
        assert!(begun.elapsed() >= Duration::from_secs(2));
        assert_eq!(asked.load(Ordering::SeqCst), 3);
        assert_eq!(answer.0, if saved { 200 } else { 500 }, "{}", answer.1);
        assert_eq!(times(&main, "failed"), usize::from(saved));
        assert_eq!(rows(&copy).len(), usize::from(saved));
        assert_eq!(copy.state(), "connected");
    }
}

/// R43: a copy that leaves its main server while a change waits makes it itself, once and with its key,
/// whether the main server has it or not.
#[test]
fn a_copy_that_leaves_makes_what_waits_itself() {
    for arrived in [false, true] {
        let (main, copy, relay) = two();
        let add = with_key(30, "waits");
        lose(&main, &copy, &relay, &add, arrived);
        let refused = copy.ask("DELETE", "/v1/sync/main", &Value::Null);
        let (code, message, next) = refusal(&refused);
        assert_eq!(
            (code, message),
            ("needs_choice", "1 change is still queued.")
        );
        assert!(next.contains("`even_if_queued`"), "{next}");
        assert_eq!(rows(&copy), ["sent"]);

        let anyway = json!({"even_if_queued": true});
        let (status, answer) = copy.ask("DELETE", "/v1/sync/main", &anyway);
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer["sync"]["role"], "main");
        assert_eq!(answer["sync"]["queued"], 0);
        assert_eq!(
            (times(&copy, "waits"), rows(&copy)),
            (1, vec!["saved".to_owned()])
        );
        copy.adds_up();
        let (status, answer) = copy.ask("POST", ASSIGN, &add);
        assert_eq!(status, 200, "{answer}");
        assert!(answer["change"].is_i64() && answer.get("queued").is_none());
        assert_eq!(times(&main, "waits"), usize::from(arrived));
        // It is a main server by itself, and what it makes stays here.
        copy.assign(1);
        assert_eq!(rows(&copy), ["saved"]);
    }
}

/// It is decided that the copy leaves, and something after that fails. What waits is made here all the
/// same. When that fails too it still waits, and is made once by whoever asks again.
#[test]
fn what_waits_is_made_also_when_leaving_fails_at_its_end() {
    for is_full in [false, true] {
        let (main, mut copy, relay) = two();
        let add = with_key(30, "waits");
        lose(&main, &copy, &relay, &add, false);
        // The count of `queue.db` is higher, so leaving ends with a write to the budget, which fails.
        let queue = rusqlite::Connection::open(copy.file("queue.db")).unwrap();
        let higher = "UPDATE machine SET replaced = 1, seen = 1";
        assert_eq!(queue.execute(higher, []).unwrap(), 1);
        let budget = rusqlite::Connection::open(copy.budget()).unwrap();
        let fails = |name: &str, what: &str| {
            let says = "BEGIN SELECT RAISE(ABORT, 'the disk is full'); END";
            let sql = format!("CREATE TRIGGER {name} BEFORE {what} {says}");
            budget.execute_batch(&sql).unwrap();
        };
        fails("no_count", "UPDATE OF replaced ON budget");
        if is_full {
            fails("no_change", "INSERT ON changes");
        }
        let anyway = json!({"even_if_queued": true});
        let (status, answer) = copy.ask("DELETE", "/v1/sync/main", &anyway);
        assert!(status >= 400, "{answer}");
        assert_eq!(copy.sync()["role"], "main");
        let made = usize::from(!is_full);
        assert_eq!(
            (times(&copy, "waits"), copy.sync()["queued"].clone()),
            (made, json!(1 - made))
        );
        let works = "DROP TRIGGER no_count; DROP TRIGGER IF EXISTS no_change";
        budget.execute_batch(works).unwrap();

        let (status, answer) = copy.ask("POST", ASSIGN, &add);
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer["did"], "Assigned 30.00 to Groceries");
        copy.stop();
        copy.start();
        assert_eq!(rows(&copy), ["saved"]);
        assert_eq!((times(&copy, "waits"), times(&main, "waits")), (1, 0));
        copy.adds_up();
    }
}

/// Its caller still waits when the copy leaves. It is answered with the change that was made here.
#[test]
fn whoever_waits_while_a_copy_leaves_is_answered() {
    let (main, copy, relay) = two();
    let version = copy.version();
    relay.set([Rule::always(ASSIGN, Does::Loses)]);
    let anyway = json!({"even_if_queued": true});
    let (first, second) = thread::scope(|scope| {
        let first = scope.spawn(|| copy.ask("POST", ASSIGN, &with_key(1, "first")));
        until("it is on its way", || rows(&copy) == ["sent"]);
        // It has not had its turn yet, and is made on the main server that this one is by then.
        let second = scope.spawn(|| copy.ask("POST", ASSIGN, &with_key(2, "second")));
        thread::sleep(Duration::from_millis(100));
        assert_eq!(copy.ask("DELETE", "/v1/sync/main", &anyway).0, 200);
        (first.join().unwrap(), second.join().unwrap())
    });
    relay.close();
    for (answer, version) in [(first, version + 1), (second, version + 2)] {
        assert_eq!(answer.0, 200, "{}", answer.1);
        assert_eq!(answer.1["version"], version);
        assert!(answer.1.get("queued").is_none(), "{}", answer.1);
    }
    assert_eq!((times(&copy, "first"), times(&copy, "second")), (1, 1));
    assert_eq!((times(&main, "first"), times(&main, "second")), (0, 0));
}

/// Its caller still waits when another budget takes the place of this one. The main server from before may
/// have made the change, so it is not asked for as if it had not.
#[test]
fn whoever_waits_while_another_budget_comes_is_told_where_it_may_be() {
    let (main, copy, relay) = two();
    let another = Pc::with_another();
    let file = another.device_for(another.network());
    // It gets there, and nothing of it comes back.
    relay.set([Rule::always(LOG, Does::Waits(Duration::from_secs(2)))]);
    let logs = asked_for(&relay, LOG);
    relay.cut();
    until("the log is open again", || asked_for(&relay, LOG) > logs);
    until("it is connected", || copy.state() == "connected");
    let told = thread::scope(|scope| {
        let asks = scope.spawn(|| copy.ask("POST", ASSIGN, &with_key(1, "waits")));
        until("it is saved there", || times(&main, "waits") == 1);
        let (status, answer) = copy.connect_with(&file, true);
        assert_eq!(status, 200, "{answer}");
        asks.join().unwrap()
    });
    let (code, message, next) = refusal(&told);
    assert_eq!(
        (code, message),
        (
            "stale",
            "The budget was replaced by another one in the meantime."
        )
    );
    assert_eq!(
        next,
        "The main server from before may have your change. Look at the budget here before you make it again."
    );
    assert_eq!((times(&another, "waits"), rows(&copy).len()), (0, 0));
}

/// A row belongs to the main server it was made for. Another budget takes its queue along, and says so
/// before.
#[test]
fn what_waits_never_goes_to_another_budget() {
    let (main, copy, relay) = two();
    lose(&main, &copy, &relay, &with_key(30, "waits"), false);
    let another = Pc::with_another();
    let to_it = Relay::start(another.network()).unwrap();
    let file = another.device_for(to_it.address());
    let refused = copy.connect_with(&file, false);
    let (code, message, next) = refusal(&refused);
    assert_eq!(code, "needs_choice");
    assert!(
        message.ends_with(
            "1 change is queued. If you replace the budget, it is never sent and leaves the list."
        ),
        "{message}"
    );
    assert!(next.starts_with("To have the change in this budget first, keep it and disconnect."));
    assert_eq!(rows(&copy), ["sent"]);

    let (status, answer) = copy.connect_with(&file, true);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["sync"]["queued"], 0);
    assert!(rows(&copy).is_empty());
    copy.gets_all_of(&another);
    copy.is_like(&another);
    assert_eq!(asked_for(&to_it, ASSIGN), 0);
    assert_eq!(copy.ask("POST", ASSIGN, &with_key(1, "new")).0, 200);
    assert_eq!((times(&another, "new"), times(&another, "waits")), (1, 0));

    // The same budget at another address goes on with the queue.
    let (main, copy, relay) = two();
    lose(&main, &copy, &relay, &with_key(30, "waits"), false);
    let other_way = Relay::start(main.network()).unwrap();
    let file = main.device_for(other_way.address());
    let (status, answer) = copy.connect_with(&file, false);
    assert_eq!(status, 200, "{answer}");
    until("it is saved", || rows(&copy) == ["saved"]);
    assert_eq!(times(&main, "waits"), 1);
    copy.is_like(&main);
}
