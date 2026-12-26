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
use serde_json::{Value, json};

use crate::joining::refusal;
use crate::pc::{Pc, agent, until};

const ASSIGN: &str = "/v1/assign";
const LOG: &str = "/v1/copy/log";

fn two() -> (Pc, Pc, Relay) {
    let (main, copy) = (Pc::with_the_sample(), Pc::empty());
    let relay = copy.follow(&main);
    (main, copy, relay)
}

/// How often the main server was asked for something.
fn asked_for(relay: &Relay, of: &str) -> usize {
    let all = relay.passed();
    all.iter().filter(|one| one.line.contains(of)).count()
}

fn with_key(add: i64, key: &str) -> Value {
    json!({"category": "Groceries", "add": add, "idempotency_key": key})
}

/// The log of a machine, read.
fn log(pc: &Pc) -> Vec<Value> {
    let all = pc.log();
    all.iter()
        .map(|one| serde_json::from_str(one).unwrap())
        .collect()
}

/// How often a key is in the log of a machine.
fn times(pc: &Pc, key: &str) -> usize {
    let ends = format!("/{key}");
    let is_it = |one: &&Value| one["key"].as_str().is_some_and(|key| key.ends_with(&ends));
    log(pc).iter().filter(is_it).count()
}

/// The states of the queue, in its order, and that no row that is over keeps its input.
fn rows(pc: &Pc) -> Vec<String> {
    let sql = rusqlite::Connection::open(pc.file("queue.db")).unwrap();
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

/// The answer and the log are lost: its caller is told that it is queued, and it goes on alone. A retry
/// an hour and a restart later gets the first answer (R13).
#[test]
fn a_change_whose_answer_never_comes_is_queued_and_saved_once() {
    for arrives in [true, false] {
        let (main, mut copy, relay) = two();
        let add = with_key(30, "lost");
        if arrives {
            // The log is two seconds behind, so that nothing of it is here when the network goes.
            relay.set([Rule::always(LOG, Does::Waits(Duration::from_secs(2)))]);
            relay.cut();
            until("the log is open again", || asked_for(&relay, LOG) == 2);
            until("it is connected", || copy.state() == "connected");
        } else {
            relay.hold();
        }
        let (first, retry) = thread::scope(|scope| {
            let first = scope.spawn(|| copy.ask("POST", ASSIGN, &add));
            until("it is on its way", || rows(&copy) == ["sent"]);
            // R13: it gets the same as the first one, at the same time.
            let retry = scope.spawn(|| copy.ask("POST", ASSIGN, &add));
            if arrives {
                until("it is saved there", || times(&main, "lost") == 1);
                relay.hold();
            }
            (first.join().unwrap(), retry.join().unwrap())
        });
        relay.close();
        assert_eq!(first.0, 200, "{}", first.1);
        assert_eq!(first, retry);
        assert_eq!(first.1["queued"], true, "{}", first.1);
        assert_eq!(first.1["did"], "Assigned 30.00 to Groceries");
        assert!(first.1["change"].is_null(), "{}", first.1);
        assert_eq!(rows(&copy), ["sent"]);
        let sync = copy.sync();
        assert_eq!(sync["text"], "Offline, 1 change queued", "{sync}");
        assert_eq!(sync["queued"], 1);
        // Nothing new is taken meanwhile, and nothing of it is kept.
        let refused = copy.ask("POST", ASSIGN, &with_key(1, "later"));
        assert_eq!(
            refusal(&refused).1,
            "The main server does not answer, so nothing was changed."
        );
        assert_eq!(copy.ask("POST", ASSIGN, &add).1["queued"], true);
        copy.stop();
        for pc in [&copy, &main] {
            pc.clock.set(Date::new(2026, 12, 15).unwrap(), 10, 12);
        }
        copy.start();
        assert_eq!(copy.ask("POST", ASSIGN, &add).1["queued"], true);
        relay.set([]);
        relay.open();
        assert_eq!(copy.sync_now()["text"], "Up to date");
        until("it is saved", || rows(&copy) == ["saved"]);
        assert_eq!(times(&main, "lost"), 1);
        let (status, answer) = copy.ask("POST", ASSIGN, &add);
        assert_eq!(status, 200, "{answer}");
        assert!(answer.get("queued").is_none(), "{answer}");
        assert_eq!(answer["did"], "Assigned 30.00 to Groceries");
        let last = log(&main).pop().unwrap();
        assert_eq!(answer["change"], last["change"]["id"]);
        // It was made an hour ago.
        assert_eq!(last["made_at"], 1_797_325_920);
        copy.is_like(&main);
    }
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
