//! A copy of the budget on another computer, as two programs: `kanz connect`, `kanz disconnect` and
//! `kanz sync`, and a program that ends at any step of joining. The rules are those of
//! `docs/architecture/sync.md`.

mod common;

use std::collections::BTreeSet;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use common::copying::{Main, beside, came_to_it, cut, history, serve_until, times, with_a_copy};
use common::session::Session;
use common::{Kanz, again, ended, wait};
use kanz_api::client::Client;
use kanz_commands::sync::{SYNC, syncing};
use kanz_commands::{TOGETHER, operation};
use kanz_relay::{Does, Rule};
use kanz_store::{STEPS, STEPS_OF_A_CHANGE, STEPS_OF_A_COPY, open_reader};
use serde_json::{Map, Value, json};

/// A budget of its own.
fn with_another() -> Kanz {
    let kanz = Kanz::empty();
    kanz.ask(&["init"]);
    kanz.ask(&["start-budget", "--currency", "MAD"]);
    kanz
}

fn role(kanz: &Kanz) -> String {
    let sync = kanz.ask(&["sync", "status"]);
    sync["role"].as_str().unwrap().to_owned()
}

/// The app needs no window for it: `kanz serve` is all that runs.
#[test]
fn a_copy_follows_with_no_window_and_says_the_same_at_every_door() {
    let main = Main::new();
    let copy = Kanz::empty();
    // Beside the file, as a person would name it.
    std::fs::create_dir_all(copy.data()).unwrap();
    std::fs::copy(&main.file, copy.data().with_file_name("laptop.kanz")).unwrap();
    let said = copy.run(&["connect", "laptop.kanz"]);
    assert_eq!(said.code, 0, "{said:?}");
    let mut lines = said.out.lines();
    let did = lines.next().unwrap();
    assert!(did.starts_with("Connected to the main server at http://127.0.0.1:"));
    assert_eq!(lines.next(), Some("Up to date"), "{said:?}");

    let serving = copy.serve();
    for _ in 0..3 {
        main.assign();
        let begun = Instant::now();
        wait(|| history(&copy) == history(&main.kanz));
        // Two programs were started to look.
        assert!(begun.elapsed().as_secs() < 2, "{:?}", begun.elapsed());
    }

    let at_the_command_line = copy.ask(&["sync", "status"]);
    assert_eq!(at_the_command_line["state"], "connected");
    assert_eq!(copy.ask(&["sync", "now"]), at_the_command_line);
    let address = copy.address();
    let [url, token] = ["url", "token"].map(|name| address[name].as_str().unwrap());
    let client = Client::new(url.to_owned(), token.to_owned(), "app");
    let get_sync = syncing("get_sync").unwrap().definition;
    let over_http = client.run(&get_sync, Map::new()).unwrap();
    assert_eq!(over_http, at_the_command_line);
    let mut session = Session::start(&copy);
    assert_eq!(session.call("get_sync", json!({})).unwrap(), over_http);
    assert_eq!(session.call("sync_now", json!({})).unwrap(), over_http);
    // What is changed here is on the main server when it is answered.
    let assign = json!({"category": "Groceries", "add": 1});
    let done = session.call("assign", assign).unwrap();
    assert_eq!(done["did"], "Assigned 1.00 to Groceries", "{done}");
    assert_eq!(history(&main.kanz)[0]["id"], done["change"]);
    assert_eq!(last_door(&main.kanz), "mcp");
    let said = copy.run(&["assign", "--category", "Groceries", "--add", "2"]);
    assert_eq!(said.code, 0, "{said:?}");
    assert!(
        said.out.starts_with("Assigned 2.00 to Groceries\n"),
        "{said:?}"
    );
    assert_eq!(last_door(&main.kanz), "cli");
    assert_eq!(history(&copy), history(&main.kanz));

    // And back, over MCP.
    let input = json!({"file": main.file(), "replace": false});
    let gone = session.call("disconnect_main", json!({})).unwrap();
    assert_eq!(gone["sync"]["role"], "main", "{gone}");
    assert_eq!(role(&copy), "main");
    let back = session.call("connect_main", input).unwrap();
    assert_eq!(back["sync"]["role"], "copy", "{back}");
    drop(session);
    drop(serving);
    // Without a server a command asks the main server itself.
    main.assign();
    assert_eq!(copy.ask(&["sync", "now"])["state"], "connected");
    assert_eq!(history(&copy), history(&main.kanz));
    assert_eq!(copy.ask(&["check"])["fine"], true);
}

#[test]
fn every_operation_of_syncing_has_a_command() {
    let main = Main::new();
    let copy = Kanz::empty();
    let settle = ["conflicts", "settle", "1", "--keep", "theirs"];
    let commands: [(&str, &[&str]); 6] = [
        ("connect_main", &["connect", main.file()]),
        ("get_sync", &["sync", "status"]),
        ("sync_now", &["sync", "now"]),
        ("list_conflicts", &["conflicts", "list"]),
        ("settle_conflict", &settle),
        ("disconnect_main", &["disconnect", "--even-if-queued"]),
    ];
    let names: BTreeSet<_> = commands.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, SYNC.iter().map(|one| one.definition.name).collect());
    for (name, args) in commands {
        let said = copy.run(args);
        if args == settle {
            let nothing = "There is no such conflict any more.\nLook at the list again.\n";
            assert_eq!((said.code, &*said.err), (1, nothing), "{said:?}");
        } else {
            assert_eq!(said.code, 0, "{name}: {said:?}");
        }
    }

    let other = with_another();
    let before = history(&other);
    let refused = other.run(&["connect", main.file()]);
    assert_eq!(refused.code, 1, "{refused:?}");
    assert!(
        refused
            .err
            .starts_with("This computer has another budget: 0 accounts and 1 change")
    );
    assert!(
        refused.err.contains("connect with `--replace`"),
        "{refused:?}"
    );
    assert_eq!(history(&other), before);
    let said = other.run(&["connect", main.file(), "--replace"]);
    assert_eq!(said.code, 0, "{said:?}");
    assert!(said.out.contains("\nKept  "), "{said:?}");
    let refused = other.run(&["connect", "nowhere.kanz"]);
    assert_eq!(
        refused.err,
        "This is not a file that `kanz devices add` made.\nChoose the one it made on the main server.\n"
    );
}

fn steps() -> Vec<&'static str> {
    STEPS_OF_A_COPY.iter().chain(&STEPS).copied().collect()
}

/// Nothing is left of what was cut.
fn is_tidy(kanz: &Kanz, about: &str) {
    for name in ["kanz.new.db", "kanz.db.coming"] {
        assert!(!kanz.file(name).exists(), "{about}: {name}");
    }
}

/// R4 and R52, for a machine that joins: it is what it was, or the next start finishes. `kanz export`
/// is a next start like any other.
#[test]
fn a_machine_that_is_killed_while_it_joins_is_what_it_was_or_a_copy() {
    let main = Main::new();
    let whole = history(&main.kanz);
    let empty = Kanz::empty();
    empty.ask(&["init"]);
    let another = with_another();
    let the_same = Kanz::empty();
    the_same.ask(&["connect", main.file()]);
    the_same.ask(&["disconnect"]);
    let all = [
        ("nothing", &empty),
        ("another", &another),
        ("the same", &the_same),
    ];
    // Read before they are copied: a command has files of its own beside the budget while it runs.
    let all = all.map(|(name, kanz)| (name, kanz, history(kanz)));
    let all: Vec<_> = all
        .iter()
        .flat_map(|before| steps().into_iter().map(move |step| (before, step)))
        .collect();
    let reached = Mutex::new(BTreeSet::new());
    beside(&all, |((name, before, own), step)| {
        let kanz = again(before);
        let connect = ["connect", main.file(), "--replace"];
        if !cut(&kanz, &connect, step) {
            return;
        }
        let about = format!("{name}, cut at \"{step}\"");
        // What a person would do next.
        let nexts: [&[&str]; 4] = [
            &["sync", "status"],
            &["export", "--to", "all.json"],
            &["check"],
            &connect,
        ];
        let mut is_copy = BTreeSet::new();
        for next in nexts {
            let kanz = again(&kanz);
            let said = kanz.run(next);
            assert_eq!(said.code, 0, "{about}, then {next:?}: {said:?}");
            is_tidy(&kanz, &about);
            let is_one = role(&kanz) == "copy";
            if next != connect {
                is_copy.insert(is_one);
            }
            let expected = if is_one { &whole } else { own };
            assert_eq!(history(&kanz), *expected, "{about}, then {next:?}");
            assert_eq!(kanz.ask(&["check"])["fine"], true, "{about}");
            if next[0] == "export" {
                let all = std::fs::read(kanz.data().with_file_name("all.json")).unwrap();
                let all: Value = serde_json::from_slice(&all).unwrap();
                let changes = all["changes"].as_array().unwrap().len();
                assert_eq!(
                    changes,
                    usize::try_from(count(expected)).unwrap(),
                    "{about}"
                );
            }
        }
        assert_eq!(is_copy.len(), 1, "{about}: whatever comes next");
        let is_copy = is_copy.contains(&true);
        reached.lock().unwrap().insert((*name, *step, is_copy));
    });
    let reached = reached.into_inner().unwrap();
    let of = |name: &str| -> Vec<_> {
        let all = steps().into_iter();
        all.flat_map(|step| [(step, false), (step, true)])
            .filter(|(step, is_copy)| reached.contains(&(name, *step, *is_copy)))
            .collect()
    };
    let expected = vec![
        ("the budget came", false),
        ("in the middle of closing the budget", false),
        ("in the middle of opening the budget", true),
        ("the count is in queue.db", false),
        ("kanz.new.db is copied", false),
        ("kanz.new.db is ready", false),
        ("the replacement is decided", true),
        ("the old log is kept", true),
        ("the old file is kept", true),
        ("the new file is in its place", true),
    ];
    assert_eq!(of("nothing"), expected);
    let mut with_the_queue = expected;
    for step in [
        "the queue is kept",
        "the copy of the queue has no token",
        "the queue is copied",
    ] {
        with_the_queue.insert(3, (step, false));
    }
    assert_eq!(of("another"), with_the_queue);
    let the_same = [
        ("the machine is a copy", true),
        ("the count is in queue.db", false),
    ];
    assert_eq!(of("the same"), the_same);
}

/// How many changes there were, by the number of the last one.
fn count(history: &Value) -> i64 {
    history[0]["id"].as_i64().unwrap_or(0)
}

#[test]
fn a_machine_that_is_killed_while_it_disconnects_is_one_or_the_other() {
    let main = Main::new();
    let copy = Kanz::empty();
    copy.ask(&["connect", main.file()]);
    let whole = history(&copy);
    let mut reached = Vec::new();
    for step in steps() {
        let kanz = again(&copy);
        if cut(&kanz, &["disconnect"], step) {
            reached.push(step);
            assert_eq!(role(&kanz), "main");
            assert_eq!(history(&kanz), whole);
        }
    }
    let expected = ["the machine is no copy", "the count is in queue.db"];
    assert_eq!(reached, expected);
}

/// R10 and R52: `queue.db` knows a version before `kanz.db` has it, and it is asked for again. A copy
/// that lost its budget gets it again, wherever that was cut.
#[test]
fn a_copy_that_is_killed_while_it_follows_goes_on() {
    let main = Main::new();
    let copy = Kanz::empty();
    copy.ask(&["connect", main.file()]);
    let step = "the last version is in queue.db";
    for _ in 0..2 {
        let mut serving = serve_until(&copy, step);
        wait(|| copy.file("server.json").exists());
        main.assign();
        assert!(came_to_it(&mut serving, || false));
        std::fs::remove_file(copy.file("server.json")).unwrap();
    }
    assert_eq!(copy.ask(&["check"])["fine"], true);
    assert_eq!(copy.ask(&["sync", "now"])["state"], "connected");
    let whole = history(&main.kanz);
    assert_eq!(history(&copy), whole);

    for name in ["kanz.db", "kanz.db-wal", "kanz.db-shm"] {
        let _ = std::fs::remove_file(copy.file(name));
    }
    let refused = copy.run(&["migrate"]);
    assert_eq!(refused.code, 1, "{refused:?}");
    let reached = Mutex::new(BTreeSet::new());
    beside(&steps(), |step| {
        let kanz = again(&copy);
        let mut serving = serve_until(&kanz, step);
        let is_there = || kanz.file("server.json").exists() && kanz.file("kanz.db").exists();
        if !came_to_it(&mut serving, is_there) {
            return;
        }
        reached.lock().unwrap().insert(*step);
        let _ = std::fs::remove_file(kanz.file("server.json"));
        assert_eq!(kanz.ask(&["sync", "now"])["state"], "connected", "{step}");
        assert_eq!(history(&kanz), whole, "{step}");
        assert_eq!(kanz.ask(&["check"])["fine"], true, "{step}");
        is_tidy(&kanz, step);
    });
    let expected = [
        "the budget came",
        "in the middle of opening the budget",
        "kanz.new.db is copied",
        "kanz.new.db is ready",
        "the replacement is decided",
        "the old file is kept",
        "the new file is in its place",
    ];
    assert_eq!(reached.into_inner().unwrap(), BTreeSet::from(expected));
}

/// R10, R42: a copy is killed when `queue.db` knows a version and `kanz.db` does not have it yet, as a power cut
/// does. When the main server takes that version back meanwhile, the copy asks, and sends nothing.
#[test]
fn a_copy_that_was_cut_does_not_take_another_history_for_its_own() {
    let (mut main, copy, relay) = with_a_copy();
    let at = main.kanz.address()["network"]["url"].clone();
    let (_, port) = at.as_str().unwrap().rsplit_once(':').unwrap();
    main.kanz.ask(&["backups", "make"]);
    let mut serving = serve_until(&copy, "the last version is in queue.db");
    wait(|| copy.file("server.json").exists());
    wait(|| copy.ask(&["sync", "status"])["state"] == "connected");
    main.assign();
    assert!(came_to_it(&mut serving, || false));
    std::fs::remove_file(copy.file("server.json")).unwrap();
    let went_on = again(&copy);
    assert_eq!(went_on.ask(&["sync", "now"])["state"], "connected");
    assert_eq!(history(&went_on), history(&main.kanz), "nobody is asked");

    relay.close();
    let own = [
        "assign",
        "--category",
        "Groceries",
        "--amount",
        "500",
        "--idempotency-key",
        "own",
    ];
    assert_eq!(copy.ask(&own)["queued"], true);
    main.stop();
    main.kanz.ask(&["backups", "restore", "2026-12-15"]);
    main.assign();
    let on = ["--host", "127.0.0.1", "--allow-remote", "--port", port];
    main.serving = Some(main.kanz.serve_with(&on));
    relay.open();
    let sync = copy.ask(&["sync", "now"]);
    assert_eq!(
        (&sync["state"], &sync["reason"]),
        (&json!("needs_attention"), &json!("replaced"))
    );
    assert_eq!(times(&main.kanz, "own"), 0);
}

/// A budget that is not there yet is an answer too, whatever was asked.
#[test]
fn a_copy_without_its_budget_says_so_at_the_command_line() {
    let main = Main::new();
    let copy = Kanz::empty();
    copy.ask(&["connect", main.file()]);
    drop(main);
    for name in ["kanz.db", "kanz.db-wal", "kanz.db-shm"] {
        let _ = std::fs::remove_file(copy.file(name));
    }
    let sync = copy.ask(&["sync", "status"]);
    assert_eq!(
        (&sync["role"], &sync["state"]),
        (&json!("copy"), &json!("offline"))
    );
    let status = copy.ask(&["status"]);
    assert_eq!(status["changes"], 0, "{status}");
    let commands: [&[&str]; 8] = [
        &["init"],
        &["get-overview"],
        &["check"],
        &["export"],
        &["log"],
        &["backups", "make"],
        &["disconnect"],
        &["migrate"],
    ];
    for command in commands {
        let refused = copy.run(command);
        assert_eq!(refused.code, 1, "{command:?}: {refused:?}");
        let says = "The budget is not on this computer yet";
        assert!(refused.err.starts_with(says), "{command:?}: {refused:?}");
    }
    assert!(!copy.file("kanz.db").exists(), "nobody made one");
}

/// By which door the last change came, on whatever machine that was.
fn last_door(kanz: &Kanz) -> String {
    let sql = open_reader(&kanz.file("kanz.db")).unwrap();
    let says = "SELECT door FROM changes ORDER BY id DESC LIMIT 1";
    sql.query_row(says, [], |row| row.get(0)).unwrap()
}

/// R12 to R15: a change on a copy that ends at any step is saved once, whether somebody asks for it
/// again or not. The answer and the log come by two connections, and either may be the first.
#[test]
fn a_change_is_saved_once_wherever_the_copy_is_killed() {
    const ASSIGN: &str = "/v1/assign";
    const LOG: &str = "/v1/copy/log";
    let mut steps = BTreeSet::from(STEPS_OF_A_CHANGE);
    // The one of the main server, and the one of a change that has to wait.
    steps.remove("the change of a device is saved");
    steps.remove("the change is queued");
    let each = |late| steps.iter().map(move |step| (late, *step));
    let all: Vec<_> = each(LOG).chain(each(ASSIGN)).collect();
    let reached = Mutex::new(BTreeSet::new());
    beside(&all, |&(late, step)| {
        let at = format!("{step}, and {late} is late");
        // One of its own, so that what the others change does not bring a copy to its step.
        let main = Main::new();
        let kanz = Kanz::empty();
        let (relay, file) = main.by_a_relay();
        kanz.ask(&["connect", &file]);
        relay.set([Rule::always(late, Does::Waits(Duration::from_secs(2)))]);
        let assign = [
            "assign",
            "--category",
            "Groceries",
            "--add",
            "5",
            "--idempotency-key",
            "once",
        ];
        if cut(&kanz, &assign, step) {
            reached.lock().unwrap().insert((late, step));
        }
        relay.set([]);
        // Nobody asks for it again, and the next start sends it.
        let alone = again(&kanz);
        let sync = alone.ask(&["sync", "now"]);
        assert_eq!(sync["state"], "connected", "{at}: {sync}");
        assert_eq!(sync["queued"], 0, "{at}: {sync}");
        assert_eq!(times(&main.kanz, "once"), 1, "{at}");
        assert_eq!(times(&alone, "once"), 1, "{at}");
        // Somebody asks for it again, before or after that.
        for kanz in [&kanz, &alone] {
            let answer = kanz.ask(&assign);
            assert_eq!(answer["did"], "Assigned 5.00 to Groceries", "{at}");
            assert!(answer["change"].is_i64(), "{at}: {answer}");
        }
        assert_eq!(times(&main.kanz, "once"), 1, "{at}");
        for kanz in [&main.kanz, &kanz] {
            assert_eq!(kanz.ask(&["check"])["fine"], true, "{at}");
        }
    });
    let mut expected: BTreeSet<_> = all.into_iter().collect();
    // The log has brought the change by then, and nobody waits for the answer any more.
    expected.remove(&(ASSIGN, "the answer came"));
    assert_eq!(reached.into_inner().unwrap(), expected);
}

/// Has a server run for a moment, and kills it as a computer does that loses its power.
fn serve_for(kanz: &Kanz, moment: Duration) {
    let mut command = kanz.command(&["serve"]);
    let command = command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut serving = command.spawn().unwrap();
    std::thread::sleep(moment);
    serving.kill().unwrap();
    serving.wait().unwrap();
    let _ = std::fs::remove_file(kanz.file("server.json"));
}

/// The versions in the log of a budget, and that it adds up.
fn version_of(kanz: &Kanz, about: &str) -> i64 {
    let version = {
        let sql = open_reader(&kanz.file("kanz.db")).unwrap();
        let says = "SELECT count(*), max(version) FROM applications";
        let (all, last): (i64, i64) = sql
            .query_row(says, [], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        assert_eq!(all, last, "{about}: a part of the log is not there");
        last
    };
    let again = again(kanz);
    assert_eq!(again.ask(&["check"])["fine"], true, "{about}");
    version
}

/// R10, R14: a copy that was away writes many changes together, and one of its own is among them. Wherever it
/// is killed, it has a whole budget, and the next start goes on from there.
#[test]
fn a_copy_that_is_killed_while_it_catches_up_goes_on() {
    let (main, copy, relay) = with_a_copy();
    // The main server has it, and the copy does not know.
    relay.set([Rule::always(
        "/v1/copy/log",
        Does::Waits(Duration::from_secs(2)),
    )]);
    let own = assign_once();
    assert!(cut(&copy, &own, "the answer came"));
    relay.set([]);
    let address = main.kanz.address();
    let [url, token] = ["url", "token"].map(|name| address[name].as_str().unwrap());
    let client = Client::new(url.to_owned(), token.to_owned(), "app");
    let assign = &operation("assign").unwrap().definition;
    let add = json!({"category": "Groceries", "add": 1});
    // More than two parts of what is written together.
    let many = 2 * TOGETHER + 9;
    for _ in 0..many {
        client
            .run(assign, add.as_object().unwrap().clone())
            .unwrap();
    }
    let (before, last) = (version_of(&copy, "before"), version_of(&main.kanz, "main"));
    assert_eq!(last, before + 1 + i64::try_from(many).unwrap());

    let steps = [
        "the last version is in queue.db",
        "the log is in kanz.db",
        "the row is saved",
    ];
    beside(&steps, |step| {
        let kanz = again(&copy);
        let mut version = before;
        let mut ended = 0;
        // It ends there each time it is started, and has more of the log each time.
        while version < last && ended < 5 {
            let mut serving = serve_until(&kanz, step);
            let has_all = || version_now(&kanz) == last;
            let came = came_to_it(&mut serving, has_all);
            let _ = std::fs::remove_file(kanz.file("server.json"));
            let now = version_of(&kanz, step);
            assert!(now >= version, "{step}: {now} after {version}");
            if step == &"the log is in kanz.db" && came {
                assert!(now > version, "{step}: {now}");
            }
            version = now;
            ended += usize::from(came);
        }
        assert!(ended > 0, "{step}");
        is_like_its_main_server(&main.kanz, &kanz, step);
    });

    // And at any other moment.
    let kanz = again(&copy);
    let mut version = before;
    for turn in 0..12 {
        let about = format!("turn {turn}");
        serve_for(&kanz, Duration::from_millis(100 + 25 * turn));
        let now = version_of(&kanz, &about);
        assert!(now >= version, "{about}: {now} after {version}");
        version = now;
    }
    is_like_its_main_server(&main.kanz, &kanz, "at any moment");
}

/// The version of a budget that a server may have open.
fn version_now(kanz: &Kanz) -> i64 {
    let sql = open_reader(&kanz.file("kanz.db")).unwrap();
    let says = "SELECT max(version) FROM applications";
    sql.query_row(says, [], |row| row.get(0)).unwrap()
}

/// The next start brings the rest, and the copy has its own change once.
fn is_like_its_main_server(main: &Kanz, kanz: &Kanz, about: &str) {
    let sync = kanz.ask(&["sync", "now"]);
    assert_eq!(sync["state"], "connected", "{about}: {sync}");
    assert_eq!(sync["queued"], 0, "{about}: {sync}");
    assert_eq!(history(kanz), history(main), "{about}");
    assert_eq!(
        (times(main, "once"), times(kanz, "once")),
        (1, 1),
        "{about}"
    );
    let answer = kanz.ask(&assign_once());
    assert_eq!(answer["did"], "Assigned 5.00 to Groceries", "{about}");
    assert_eq!(times(main, "once"), 1, "{about}");
    assert_eq!(version_of(kanz, about), version_of(main, about), "{about}");
}

fn assign_once() -> [&'static str; 7] {
    [
        "assign",
        "--category",
        "Groceries",
        "--add",
        "5",
        "--idempotency-key",
        "once",
    ]
}

/// The main server ends when it has saved a change and answered nobody.
#[test]
fn a_change_is_saved_once_when_the_main_server_is_killed() {
    let mut main = Main::new();
    let copy = Kanz::empty();
    copy.ask(&["connect", main.file()]);
    let serving = copy.serve();
    let port = main.kanz.address()["network"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let port = port.rsplit_once(':').unwrap().1.to_owned();
    main.stop();
    let on = [
        "serve",
        "--host",
        "127.0.0.1",
        "--allow-remote",
        "--port",
        &port,
    ];
    let mut command = main.kanz.command(&on);
    let command = command.env("KANZ_END_AT", "the change of a device is saved");
    let mut until_then = command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait(|| copy.ask(&["sync", "now"])["state"] == "connected");
    let assign = [
        "assign",
        "--category",
        "Groceries",
        "--add",
        "5",
        "--idempotency-key",
        "once",
    ];
    let said = copy.run(&assign);
    assert_eq!(ended(&mut until_then).code(), Some(9));
    assert_eq!(said.code, 0, "{said:?}");
    assert!(
        said.out
            .starts_with("Queued until the main server answers: Assigned 5.00 to Groceries\n"),
        "{said:?}"
    );
    assert_eq!(copy.ask(&["sync", "status"])["queued"], 1);
    assert_eq!(times(&main.kanz, "once"), 1);

    let _again = main.kanz.serve_with(&on[1..]);
    wait(|| copy.ask(&["sync", "now"])["state"] == "connected");
    assert_eq!(times(&main.kanz, "once"), 1);
    assert_eq!(history(&copy), history(&main.kanz));
    let answer = copy.ask(&assign);
    assert_eq!(answer["change"], history(&copy)[0]["id"], "{answer}");
    drop(serving);
}

/// R43: a copy that leaves with a change that waits makes it once, wherever that is cut.
#[test]
fn a_copy_that_is_killed_while_it_leaves_makes_what_waits_once() {
    let main = Main::new();
    let copy = Kanz::empty();
    copy.ask(&["connect", main.file()]);
    let assign = [
        "assign",
        "--category",
        "Groceries",
        "--add",
        "5",
        "--idempotency-key",
        "once",
    ];
    assert!(cut(&copy, &assign, "the change is marked as sent"));
    let there = again(&main.kanz);
    drop(main);
    let refused = copy.run(&["disconnect"]);
    assert_eq!(refused.code, 1, "{refused:?}");
    assert!(
        refused.err.starts_with("1 change is still queued.\n"),
        "{refused:?}"
    );
    assert!(refused.err.contains("`--even-if-queued`"), "{refused:?}");

    let all: Vec<_> = steps().into_iter().chain(STEPS_OF_A_CHANGE).collect();
    let reached = Mutex::new(BTreeSet::new());
    beside(&all, |step| {
        let kanz = again(&copy);
        let is_cut = cut(&kanz, &["disconnect", "--even-if-queued"], step);
        if is_cut {
            reached.lock().unwrap().insert(*step);
        }
        // Whatever comes next finishes it.
        let answer = kanz.ask(&assign);
        assert_eq!(role(&kanz), "main", "{step}");
        assert!(answer["change"].is_i64(), "{step}: {answer}");
        assert_eq!(times(&kanz, "once"), 1, "{step}");
        assert_eq!(kanz.ask(&["sync", "status"])["queued"], 0, "{step}");
        assert_eq!(kanz.ask(&["check"])["fine"], true, "{step}");
    });
    let expected = [
        "the machine is no copy",
        "the change is marked as sent",
        "the row is saved",
        "the count is in queue.db",
    ];
    assert_eq!(reached.into_inner().unwrap(), BTreeSet::from(expected));
    assert_eq!(times(&there, "once"), 0, "it never arrived");
}
