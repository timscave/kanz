//! What a person has to look at, and what a copy tells and keeps to itself.

use std::path::Path;

use kanz_commands::{restore, token_hash};
use kanz_relay::{Does, Relay, Rule};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::cuts::asked_for;
use crate::pc::{Pc, TOKEN, agent, until};

pub fn revoke_all(main: &Pc) {
    for device in main.get("/v1/admin/devices")["devices"].as_array().unwrap() {
        if device["revoked"] != Value::Null {
            continue;
        }
        let path = format!("/v1/admin/devices/{}", device["id"]);
        assert_eq!(main.ask("DELETE", &path, &Value::Null).0, 200);
    }
}

/// The main server would write a line for each try, so there are none by itself.
#[test]
fn a_copy_that_was_revoked_asks_nobody_until_it_has_a_new_file() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    revoke_all(&main);
    until("it is revoked", || {
        copy.state() == "needs_attention revoked"
    });
    let sync = copy.sync();
    assert_eq!(sync["text"], "This computer has lost its access");
    assert_eq!(
        sync["next"],
        "Make a new file on the main server with `kanz devices add`, and connect again with it. What \
         you change meanwhile is kept here."
    );
    let asked = relay.passed().len();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert_eq!(relay.passed().len(), asked);
    // Somebody may ask.
    assert_eq!(copy.sync_now()["reason"], "revoked");
    assert_eq!(relay.passed().len(), asked + 1);

    main.assign(1);
    let file = main.device_for(relay.address());
    let (status, answer) = copy.connect_with(&file, false);
    assert_eq!(status, 200, "{answer}");
    copy.gets_all_of(&main);
    let downloads = |one: &&kanz_relay::Passed| one.line.contains("/v1/copy/file");
    assert_eq!(relay.passed().iter().filter(downloads).count(), 1);
}

/// R40: the main server went back to a day before. The copy keeps what it has.
#[test]
fn a_main_server_with_another_history_needs_a_person() {
    let (mut main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let backup = main.file("before.db");
    kanz_store::copy_file(&main.budget(), &backup).unwrap();
    main.assign(5);
    copy.gets_all_of(&main);
    let before = copy.log();
    main.stop();
    restore(&main.budget(), &backup, main.clock.now()).unwrap();
    main.start();
    relay.leads_to(main.network());
    main.assign(7);
    until("it is replaced", || {
        copy.sync_now();
        copy.state() == "needs_attention replaced"
    });
    assert_eq!(copy.sync()["text"], "The main server has changed");
    assert_eq!(copy.log(), before);
    assert_eq!(copy.sync()["synced"]["version"], before.len());

    let file = main.device_for(relay.address());
    let (_, answer) = copy.connect_with(&file, false);
    assert_eq!(answer["code"], "needs_choice", "{answer}");
    assert_eq!(copy.connect_with(&file, true).0, 200);
    copy.is_like(&main);
}

/// R42: somebody puts back the `kanz.db` that this copy had before it joined again. It is of the history before,
/// and earlier than the version that `queue.db` has of the one that came. The main server knows that one, and
/// that is not enough.
#[test]
fn an_older_file_of_the_history_before_needs_a_person() {
    let (mut main, mut copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let backup = main.file("before.db");
    kanz_store::copy_file(&main.budget(), &backup).unwrap();
    main.assign(5);
    copy.gets_all_of(&main);
    let older = copy.file("older.db");
    kanz_store::copy_file(&copy.budget(), &older).unwrap();
    main.stop();
    restore(&main.budget(), &backup, main.clock.now()).unwrap();
    main.start();
    relay.leads_to(main.network());
    for add in [7, 8, 9] {
        main.assign(add);
    }
    let file = main.device_for(relay.address());
    assert_eq!(copy.connect_with(&file, true).0, 200);
    copy.is_like(&main);

    copy.stop();
    kanz_store::remove_whole(&copy.budget()).unwrap();
    std::fs::rename(&older, copy.budget()).unwrap();
    copy.start();
    until("it is replaced", || {
        copy.state() == "needs_attention replaced"
    });
    let (status, asked) = copy.connect_with(&file, false);
    assert_eq!((status, &asked["code"]), (409, &json!("needs_choice")));
    let (status, answer) = copy.connect_with(&file, true);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(copy.sync_now()["state"], "connected");
    copy.is_like(&main);
    main.assign(1);
    copy.gets_all_of(&main);
}

/// Hello says that all is well, and the log is refused. Whatever made the two differ, nobody may take it for
/// silence: a person hears of it, and it goes on once both say the same.
#[test]
fn a_log_that_is_refused_as_replaced_is_no_silence() {
    let (mut main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let backup = main.file("before.db");
    kanz_store::copy_file(&main.budget(), &backup).unwrap();
    main.assign(5);
    copy.gets_all_of(&main);
    relay.close();
    main.stop();
    let after = main.file("after.db");
    kanz_store::copy_file(&main.budget(), &after).unwrap();
    restore(&main.budget(), &backup, main.clock.now()).unwrap();
    main.start();
    let says_yes = Does::Says("\"known\":false", "\"known\":true ");
    relay.set([Rule::always("/v1/copy/hello", says_yes)]);
    relay.leads_to(main.network());
    relay.open();
    until("it is replaced", || {
        copy.state() == "needs_attention replaced"
    });
    let logs = |relay: &Relay| asked_for(relay, "/v1/copy/log");
    let before = logs(&relay);
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert_eq!(logs(&relay), before, "it does not ask again and again");
    assert_eq!(copy.sync_now()["reason"], "replaced");

    main.stop();
    restore(&main.budget(), &after, main.clock.now()).unwrap();
    main.start();
    relay.leads_to(main.network());
    assert_eq!(copy.sync_now()["state"], "connected");
    copy.is_like(&main);
}

/// The main server restored a backup after its hello and before it was asked for the file, so it refuses that.
/// The next hello says the count of now, and nobody has to do anything.
#[test]
fn a_file_that_is_refused_once_is_asked_for_again() {
    let (mut main, mut copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    copy.is_like(&main);
    copy.stop();
    kanz_store::remove_whole(&copy.budget()).unwrap();
    main.restores_itself();
    let as_before = Does::Says("\"replaced\":1", "\"replaced\":0");
    relay.set([Rule::once("/v1/copy/hello", as_before)]);
    relay.leads_to(main.network());
    copy.start();
    until("it has the budget again", || {
        let state = copy.state();
        assert!(!state.starts_with("needs_attention"), "{state}");
        state == "connected"
    });
    assert!(asked_for(&relay, "/v1/copy/file") >= 2);
    copy.is_like(&main);
}

/// Another budget is served there, such as when its data folder was put back.
#[test]
fn a_main_server_with_another_budget_needs_a_person() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = Relay::start(main.network()).unwrap();
    let file = main.device_for(relay.address());
    assert_eq!(copy.connect_with(&file, false).0, 200);
    let other = Pc::with_the_sample();
    let written: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let token = token_hash(written["token"].as_str().unwrap());
    let device = json!({"name": "Laptop", "token_hash": token});
    assert_eq!(other.ask("POST", "/v1/admin/devices", &device).0, 200);
    relay.leads_to(other.network());
    relay.cut();
    until("it is another", || {
        copy.state() == "needs_attention other_budget"
    });
    assert_eq!(copy.sync()["text"], "The main server has another budget");
    copy.is_like(&main);
    relay.leads_to(main.network());
    main.assign(1);
    assert_eq!(copy.sync_now()["state"], "connected");
    copy.is_like(&main);
}

/// R41: a main server hears from a copy that another one took its place, and says so here too.
#[test]
fn a_main_server_that_was_replaced_says_so() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let _relay = copy.follow(&main);
    let mut events = main.events();
    let queue = Connection::open(copy.file("queue.db")).unwrap();
    let count = "UPDATE machine SET seen = 4";
    assert_eq!(queue.execute(count, []).unwrap(), 1);
    drop(queue);
    // It says so with its next request.
    until("it heard", || {
        copy.sync_now();
        main.sync()["reason"] == "replaced" || {
            copy.ask(
                "PUT",
                "/v1/sync/main",
                &json!({"file": main.device_for(main.network())}),
            );
            false
        }
    });
    let sync = main.sync();
    assert_eq!(sync["role"], "main");
    assert_eq!(
        sync["text"],
        "This computer is not the main server any more"
    );
    let told = events.find(|(name, _)| name == "sync").unwrap().1;
    assert_eq!(told, sync);
    let (status, answer) = main.ask("POST", "/v1/undo", &json!({}));
    assert_eq!((status, &answer["code"]), (409, &json!("replaced")));
    // A stream that begins later has it first.
    assert_eq!(main.events().next(), Some(("sync".to_owned(), sync)));
}

fn change(file: &Path, sql: &str) {
    let file = Connection::open(file).unwrap();
    assert_eq!(file.execute(sql, []).unwrap(), 1, "{sql}");
}

/// R42: it went back to a day after which nothing had changed, so a copy has all of its history.
#[test]
fn a_higher_count_with_the_same_history_is_taken_over() {
    let (mut main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    assert_eq!(copy.counts(), (0, 0));
    main.restores_itself();
    relay.leads_to(main.network());
    main.assign(7);
    copy.sync_now();
    copy.gets_all_of(&main);
    assert_eq!(copy.state(), "connected");
    assert_eq!(
        copy.counts(),
        (1, 1),
        "or an older main server would be followed again"
    );
    assert_eq!(asked_for(&relay, "/v1/copy/file"), 1);
    copy.is_like(&main);
}

/// No budget was ever replaced that often. A machine that believed it could never be a main server
/// again that others follow.
#[test]
fn a_count_that_cannot_be_is_not_believed() {
    let (mut main, mut copy, other) = (Pc::with_another(), Pc::empty(), Pc::empty());
    let relay = copy.follow(&main);
    let file = main.device_for(relay.address());
    let before = copy.log();
    main.stop();
    change(
        &main.budget(),
        &format!("UPDATE budget SET replaced = {}", i64::MAX),
    );
    main.start();
    relay.leads_to(main.network());
    main.assign(1);
    until("it is offline", || copy.state() == "offline");
    assert_eq!(copy.sync_now()["state"], "offline");
    assert_eq!((copy.counts(), copy.log()), ((0, 0), before));
    let (status, answer) = other.connect_with(&file, false);
    assert_eq!(status, 409, "{answer}");
    let says = "What the main server says of its budget cannot be right.";
    assert_eq!(answer["message"], says);
    assert_eq!(asked_for(&relay, "/v1/copy/file"), 1);

    // One that believed it before is no worse for it than any other.
    assert_eq!(copy.ask("DELETE", "/v1/sync/main", &Value::Null).0, 200);
    let queue = format!("UPDATE machine SET replaced = {0}, seen = {0}", i64::MAX);
    change(&copy.file("queue.db"), &queue);
    copy.restores_itself();
    copy.assign(1);
    copy.adds_up();
}

/// R4: the figures of a budget that does not add up would be believed here.
#[test]
fn a_budget_that_does_not_add_up_there_is_not_taken() {
    let (main, copy) = (Pc::with_the_sample(), Pc::with_another());
    let relay = Relay::start(main.network()).unwrap();
    let file = main.device_for(relay.address());
    change(
        &main.budget(),
        "UPDATE category_months SET assigned = assigned + 1000 WHERE (category_id, month) IN
         (SELECT category_id, month FROM category_months WHERE assigned > 0 LIMIT 1)",
    );
    let (before, names) = (copy.log(), copy.names("."));
    let (status, answer) = copy.connect_with(&file, true);
    assert_eq!(status, 409, "{answer}");
    assert_eq!(
        (&answer["message"], &answer["next"]),
        (
            &json!("What came from the main server does not add up."),
            &json!("Run `kanz check` on the main server, then connect again.")
        )
    );
    assert_eq!(asked_for(&relay, "/v1/copy/file"), 1);
    assert_eq!((copy.log(), copy.names(".")), (before, names));
    assert_eq!(copy.sync()["role"], "main");
    copy.assign(1);
}

/// The main server answers, so nobody is told to wait for it, and it does not make the whole file for
/// nothing.
#[test]
fn a_fault_on_this_computer_says_so_and_what_to_do() {
    let (main, mut copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    copy.stop();
    std::fs::remove_file(copy.budget()).unwrap();
    relay.close();
    copy.start();
    let coming = copy.file("kanz.db.coming");
    std::fs::create_dir_all(coming.join("x")).unwrap();
    relay.open();
    let files = asked_for(&relay, "/v1/copy/file");
    let sync = copy.sync_now();
    let folder = copy.folder.path().display();
    assert_eq!(
        (
            &sync["state"],
            &sync["reason"],
            &sync["text"],
            &sync["next"]
        ),
        (
            &json!("needs_attention"),
            &json!("unable"),
            &json!("This computer cannot write the budget"),
            &json!(format!(
                "Look that the folder {folder} and all that is in it are yours, that you may write \
                 there, and that the disk works. Then sync now. No change can be made here until the budget is \
                 here. The budget file on this computer is gone. A new one comes by itself once this computer \
                 syncs again."
            )),
        )
    );
    let (status, answer) = copy.ask("GET", "/v1/overview", &Value::Null);
    assert_eq!((status, &answer["code"]), (503, &json!("no_budget")));
    assert_eq!(answer["next"], sync["next"]);
    assert_eq!(asked_for(&relay, "/v1/copy/file"), files);
    std::fs::remove_dir_all(coming).unwrap();
    assert_eq!(copy.sync_now()["state"], "connected");
    copy.is_like(&main);
}

/// `event: damaged` is an end that no retry repairs. Once the main server is repaired it goes on.
#[test]
fn a_history_that_cannot_be_read_there_needs_a_person() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    relay.close();
    for add in 1..=3 {
        main.assign(add);
    }
    let version = i64::try_from(main.version()).unwrap() - 1;
    let file = Connection::open(main.budget()).unwrap();
    let select = "SELECT effect FROM applications WHERE version = ?1";
    let good: String = file.query_row(select, [version], |row| row.get(0)).unwrap();
    let write = |effect: &str| {
        let update = "UPDATE applications SET effect = ?1 WHERE version = ?2";
        let all = file.execute(update, rusqlite::params![effect, version]);
        assert_eq!(all.unwrap(), 1);
    };
    write("{\"month");
    relay.open();
    until("it is damaged", || {
        copy.state() == "needs_attention damaged"
    });
    assert_eq!(copy.log().len() as i64, version - 1, "what came before it");
    copy.adds_up();
    assert_eq!(
        copy.sync()["text"],
        "What came from the main server does not add up"
    );
    let logs = |_: ()| {
        let all = relay.passed();
        all.iter()
            .filter(|one| one.line.contains("/v1/copy/log"))
            .count()
    };
    let before = logs(());
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert_eq!(logs(()), before, "it does not ask again and again");
    write(&good);
    assert_eq!(copy.sync_now()["state"], "connected");
    copy.is_like(&main);
}

fn has(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

fn every_file(folder: &Path, look: &mut dyn FnMut(&Path)) {
    for one in std::fs::read_dir(folder).unwrap() {
        let path = one.unwrap().path();
        if path.is_dir() {
            every_file(&path, look);
        } else {
            look(&path);
        }
    }
}

/// The token of the device is in `queue.db`, which is the owner's alone, and nowhere else.
#[test]
fn nobody_gets_to_see_the_token() {
    let (main, mut copy) = (Pc::with_the_sample(), Pc::with_another());
    let file = main.device_for(main.network());
    let written: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let token = written["token"].as_str().unwrap().to_owned();
    assert_eq!(copy.connect_with(&file, true).0, 200);
    let mut events = copy.events();
    let mut said = vec![events.next().unwrap().1.to_string()];
    main.assign(1);
    copy.gets_all_of(&main);
    for path in [
        "/v1/sync",
        "/v1/snapshot",
        "/v1/overview",
        "/v1/changes",
        "/v1/admin/log",
        "/v1/admin/status",
        "/v1/admin/devices",
        "/v1/openapi.json",
    ] {
        said.push(copy.get(path).to_string());
        said.push(main.get(path).to_string());
    }
    for (method, path, body) in [
        ("POST", "/v1/sync/now", Value::Null),
        ("POST", "/v1/admin/backups", Value::Null),
        ("POST", "/v1/admin/export", json!({"format": "json"})),
        (
            "PUT",
            "/v1/sync/main",
            json!({"file": file, "replace": false}),
        ),
    ] {
        said.push(copy.ask(method, path, &body).1.to_string());
    }
    // Another main server takes the place of this one, so the queue is kept with the old budget.
    let other = Pc::with_another();
    let another = other.device_for(other.network());
    let (status, answer) = copy.connect_with(&another, true);
    assert_eq!(status, 200, "{answer}");
    said.push(answer.to_string());
    revoke_all(&other);
    until("it is revoked", || copy.state().contains("revoked"));
    said.push(copy.sync().to_string());
    said.push(copy.get("/v1/admin/log").to_string());
    for one in said {
        assert!(!one.contains(&token), "{one}");
    }

    assert_eq!(copy.connect_with(&file, true).0, 200);
    copy.stop();
    let mut files = 0;
    every_file(copy.folder.path(), &mut |path| {
        let is_queue = path == copy.file("queue.db");
        let is_there = has(&std::fs::read(path).unwrap(), &token);
        assert_eq!(is_there, is_queue, "{}", path.display());
        files += 1;
    });
    assert!(files > 5, "{files}");
    copy.start();
    assert_eq!(copy.ask("DELETE", "/v1/sync/main", &Value::Null).0, 200);
    copy.stop();
    let queue = std::fs::read(copy.file("queue.db")).unwrap();
    assert!(!has(&queue, &token), "it is gone with the main server");
    copy.start();
}

/// A script may see how far it is. Another machine asks its own, and never hears of the main server of
/// this one.
#[test]
fn a_script_only_looks_and_a_device_is_told_nothing() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let _relay = copy.follow(&main);
    let token = |body: Value| {
        let (status, made) = copy.ask("POST", "/v1/admin/connections", &body);
        assert_eq!(status, 200, "{made}");
        made["token"].as_str().unwrap().to_owned()
    };
    let script = token(json!({"name": "Script"}));
    let laptop = copy.device_for(copy.network());
    let laptop: Value = serde_json::from_slice(&std::fs::read(laptop).unwrap()).unwrap();
    let laptop = laptop["token"].as_str().unwrap().to_owned();
    let (here, there) = (copy.here(), format!("http://{}", copy.network()));
    let ask = |at: &str, token: &str, path: &str| {
        let request = agent()
            .get(format!("{at}{path}"))
            .header("authorization", format!("Bearer {token}"));
        request.call().unwrap()
    };
    assert_eq!(ask(&here, TOKEN, "/v1/sync").status(), 200);
    assert_eq!(ask(&here, &script, "/v1/sync").status(), 200);
    let now = agent()
        .post(format!("{here}/v1/sync/now"))
        .header("authorization", format!("Bearer {script}"));
    assert_eq!(now.send_empty().unwrap().status(), 403);
    assert_eq!(ask(&there, &laptop, "/v1/sync").status(), 403);
    let first = |at: &str, token: &str| {
        use std::io::{BufRead, BufReader};
        let answer = ask(at, token, "/v1/events");
        assert_eq!(answer.status(), 200);
        let lines = BufReader::new(answer.into_body().into_reader()).lines();
        let mut lines = lines.map(Result::unwrap).filter(|line| !line.is_empty());
        lines.next().unwrap()
    };
    assert_eq!(first(&here, TOKEN), "event: sync");
    std::thread::scope(|scope| {
        let first = scope.spawn(|| first(&there, &laptop));
        std::thread::sleep(std::time::Duration::from_millis(300));
        main.assign(1);
        assert_ne!(first.join().unwrap(), "event: sync");
    });
}
