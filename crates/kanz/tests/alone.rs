//! A copy goes on by itself while its main server is away, as programs: the server, the command line and the
//! assistant. The rules are those of `docs/architecture/sync.md`.

mod common;

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use common::copying::{Main, beside, came_to_it, cut, history, serve_until, times, with_a_copy};
use common::session::Session;
use common::{Kanz, PATIENCE, Said, Serving, again, faults, wait};
use kanz_relay::{Does, Relay, Rule};
use kanz_store::{
    Numbers, STEPS_OF_A_CHANGE, STEPS_OF_A_LOSS, STEPS_OFFLINE, can_be_read, open_reader,
};
use rusqlite::Connection;
use serde_json::{Value, json};

const QUEUED: &str = "Queued until the main server answers: ";

/// Assigns something to Groceries.
fn assign<'a>(add: &'a str, key: &'a str) -> [&'a str; 7] {
    [
        "assign",
        "--category",
        "Groceries",
        "--add",
        add,
        "--idempotency-key",
        key,
    ]
}

/// What is assigned to Groceries, as a command says it.
fn assigned(kanz: &Kanz) -> i64 {
    let found = kanz.ask(&["get-category", "Groceries"]);
    found["category"]["assigned"]["milli"].as_i64().unwrap() / 1000
}

/// Each row of the queue: the key as its caller gave it, what is asked and the state.
fn queue(kanz: &Kanz) -> Vec<[String; 3]> {
    let sql = Connection::open(kanz.file("queue.db")).unwrap();
    let says = "SELECT substr(key, instr(key, '/') + 1), coalesce(input, ''), state
         FROM queue ORDER BY position";
    let mut read = sql.prepare(says).unwrap();
    let all = read.query_map([], |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?]));
    all.unwrap().map(Result::unwrap).collect()
}

/// The queue, and the budget as the commands show it.
type All = (Vec<[String; 3]>, Value, Value);

fn all_of(kanz: &Kanz) -> All {
    let month = kanz.ask(&["get-month"]);
    (queue(kanz), history(kanz), month)
}

/// The same for two computers that did it one after the other: the minute on the clock may be another one.
fn but_the_minute((queue, mut history, month): All) -> All {
    for change in history.as_array_mut().unwrap() {
        change.as_object_mut().unwrap().remove("time").unwrap();
    }
    (queue, history, month)
}

/// R2, R12, R14, R20: whichever step the program ends at, the next start has the same budget and the same queue.
/// So has one that ends while it sends what waits, and each change is made once.
#[test]
fn a_copy_that_is_killed_while_it_is_alone_is_as_it_was() {
    let mut steps = BTreeSet::from(STEPS_OF_A_CHANGE);
    // The one of the main server.
    steps.remove("the change of a device is saved");
    steps.extend(STEPS_OFFLINE);
    let steps: Vec<_> = steps.into_iter().collect();
    let reached = Mutex::new(BTreeSet::new());
    let seen = Mutex::new(Vec::new());
    beside(&steps, |step| {
        let (main, copy, relay) = with_a_copy();
        relay.close();
        let first = copy.ask(&assign("3", "first"));
        assert_eq!(first["queued"], true, "{first}");
        // This makes the file with the first one, and changes something on it.
        if cut(&copy, &assign("5", "second"), step) {
            reached.lock().unwrap().insert(("alone", *step));
        }
        let left = all_of(&copy);
        assert_eq!(all_of(&copy), left, "{step}: at each start");
        let second = copy.ask(&assign("5", "second"));
        assert_eq!(second["queued"], true, "{step}: {second}");
        assert_eq!(
            second["change"].as_i64(),
            Some(Numbers::TEMPORARY.change + 1),
            "{step}"
        );
        let all = all_of(&copy);
        assert_eq!(all.0.len(), 2, "{step}: {:?}", all.0);
        assert_eq!(history(&copy)[1]["id"], first["change"], "{step}");
        seen.lock().unwrap().push(but_the_minute(all));

        relay.open();
        let mut serving = serve_until(&copy, step);
        let is_over = || queue(&copy).iter().all(|row| row[2] == "saved");
        if came_to_it(&mut serving, is_over) {
            reached.lock().unwrap().insert(("back", *step));
            let _ = std::fs::remove_file(copy.file("server.json"));
        }
        let sync = copy.ask(&["sync", "now"]);
        assert_eq!(
            (&sync["state"], &sync["queued"]),
            (&json!("connected"), &json!(0)),
            "{step}: {sync}"
        );
        for key in ["first", "second"] {
            assert_eq!(times(&main.kanz, key), 1, "{step}: {key}");
        }
        assert_eq!(history(&copy), history(&main.kanz), "{step}");
        assert!(!copy.file("offline.db").exists(), "{step}");
        for kanz in [&main.kanz, &copy] {
            assert_eq!(kanz.ask(&["check"])["fine"], true, "{step}");
        }
    });
    let seen = seen.into_inner().unwrap();
    assert_eq!(seen.len(), steps.len());
    for one in &seen {
        assert_eq!(*one, seen[0], "it depends on where the program ended");
    }
    let made = [
        "offline.db is copied",
        "the numbers are given",
        "offline.db is made",
    ];
    let alone = ["the change is queued", "the change is in offline.db"];
    let back = [
        "the change is marked as sent",
        "the answer came",
        "the log is in kanz.db",
        "the row is saved",
        "offline.db is left",
    ];
    let mut expected = BTreeSet::new();
    expected.extend(made.iter().chain(&alone).map(|step| ("alone", *step)));
    expected.extend(made.iter().chain(&back).map(|step| ("back", *step)));
    let mut reached = reached.into_inner().unwrap();
    // The answer and the log come by two connections, and the log may be the first.
    reached.insert(("back", "the answer came"));
    assert_eq!(reached, expected);
}

/// An assistant can do all that a person can. It is told that a change waits, and sees it in the figures. So does
/// the command line beside it.
#[test]
fn an_assistant_goes_on_while_the_main_server_is_away() {
    let (main, copy, relay) = with_a_copy();
    let mut session = Session::start(&copy);
    let groceries = json!({"category": "Groceries"});
    let amount = |found: Value| found["category"]["assigned"]["milli"].as_i64().unwrap() / 1000;
    let before = amount(session.call("get_category", groceries.clone()).unwrap());
    relay.close();
    let asks = json!({"category": "Groceries", "add": 25, "idempotency_key": "once"});
    let done = session.call("assign", asks.clone()).unwrap();
    assert_eq!(
        (&done["queued"], &done["did"]),
        (&json!(true), &json!("Assigned 25.00 to Groceries"))
    );
    assert_eq!(done["change"], Numbers::TEMPORARY.change);
    assert_eq!(done["undo"]["change"], done["change"]);
    let now = session.call("get_category", groceries.clone()).unwrap();
    assert!(now.get("budget_replaced").is_none(), "{now}");
    assert_eq!(amount(now), before + 25);

    // The same at the command line.
    let last = history(&copy)[0].clone();
    assert_eq!(
        (&last["id"], &last["queued"]),
        (&done["change"], &json!(true))
    );
    let said = copy.run(&["assign", "--category", "Groceries", "--add", "2"]);
    assert_eq!(said.code, 0, "{said:?}");
    let mut lines = said.out.lines();
    assert_eq!(
        lines.next(),
        Some(&*format!("{QUEUED}Assigned 2.00 to Groceries"))
    );
    let change = Numbers::TEMPORARY.change + 1;
    let back = format!("To take it back: kanz undo --change {change}");
    assert_eq!(lines.last(), Some(&*back), "{said:?}");
    let changes = session.call("list_changes", json!({"limit": 2})).unwrap();
    assert_eq!(changes["changes"][0]["id"], change, "{changes}");
    assert_eq!(
        amount(session.call("get_category", groceries).unwrap()),
        before + 27
    );

    // What it adds has a number at once, and that goes on meaning the same.
    let group = session.call("get_setup", json!({})).unwrap()["groups"][0]["id"].clone();
    let add = json!({"action": "add", "what": "category", "name": "Picnics", "group": group});
    let picnics = session.call("manage_setup", add).unwrap()["record"].clone();
    let buy = json!({"amount": 12, "title": "Bakery", "category": picnics, "account": "Current"});
    assert_eq!(
        session.call("add_transaction", buy).unwrap()["queued"],
        true
    );
    let undone = session
        .call("undo", json!({"change": done["change"]}))
        .unwrap();
    assert_eq!(undone["queued"], true, "{undone}");
    let dry = json!({"category": picnics, "add": 1, "dry_run": true});
    let dry = session.call("assign", dry).unwrap();
    assert!(
        dry["dry_run"] == true && dry.get("queued").is_none(),
        "{dry}"
    );
    let sync = session.call("get_sync", json!({})).unwrap();
    assert_eq!(sync["text"], "Offline, 5 changes queued");

    relay.open();
    wait(|| session.call("sync_now", json!({})).unwrap()["text"] == "Up to date");
    let found = session
        .call("get_category", json!({"category": picnics}))
        .unwrap();
    assert_eq!(found["category"]["name"], "Picnics", "{found}");
    let again = session.call("assign", asks).unwrap();
    assert!(again.get("queued").is_none(), "{again}");
    assert_eq!(times(&main.kanz, "once"), 1);
    assert_eq!(history(&copy), history(&main.kanz));
}

/// The number of a transaction of the sample, and what it cost.
fn found(kanz: &Kanz, title: &str) -> (String, i64) {
    let found = kanz.ask(&["find-transactions", "--text", title]);
    let one = &found["transactions"][0];
    (
        one["id"].to_string(),
        -one["amount"]["milli"].as_i64().unwrap() / 1000,
    )
}

/// R23 to R30: both have changed the same things while they were apart. An assistant and a person at the command
/// line see the same list and can do the same, whether a server runs here or not, and whether the main server is
/// there or not.
#[test]
fn what_both_changed_is_settled_by_an_assistant_and_by_a_command() {
    let (main, copy, relay) = with_a_copy();
    relay.close();
    for title in ["Taxi", "Parking"] {
        let (number, _) = found(&copy, title);
        let edit = |amount| ["edit-transaction", &*number, "--amount", amount];
        assert_eq!(copy.ask(&edit("48"))["queued"], true);
        main.kanz.ask(&edit("45"));
    }
    relay.open();
    let sync = copy.ask(&["sync", "now"]);
    assert_eq!(
        (&sync["state"], &sync["conflicts"]),
        (&json!("connected"), &json!(2)),
        "{sync}"
    );

    // The newest is the first.
    let list = copy.ask(&["conflicts", "list"]);
    let [parking, taxi] = [0, 1].map(|place| list["conflicts"][place]["conflict"].clone());
    let version = &list["version"];
    let said = copy.run(&["conflicts", "list"]);
    for line in [
        format!("{taxi}  Changed twice"),
        format!("To keep mine: kanz conflicts settle {taxi} --keep mine --based-on {version}"),
        format!("To keep theirs: kanz conflicts settle {taxi} --keep theirs"),
    ] {
        assert!(said.out.lines().any(|one| one == line), "{line}: {said:?}");
    }
    let mut session = Session::start(&copy);
    let mut told = session.call("list_conflicts", json!({})).unwrap();
    let marks = told.as_object_mut().unwrap().remove("text_from_outside");
    assert_eq!(marks, Some(json!(["did", "message"])));
    assert_eq!(told, list);
    let mine = json!({"conflict": parking, "keep": "mine", "based_on": version});
    let settled = session.call("settle_conflict", mine).unwrap();
    assert_eq!(
        settled["did"],
        "Changed −48.00 for Parking in Parking and tolls, it was −45.00"
    );
    assert_eq!(
        (&settled["queued"], &settled["conflicts"]),
        (&json!(false), &json!(1)),
        "{settled}"
    );
    assert_eq!(found(&main.kanz, "Parking").1, 48);
    // The same without its number.
    let undone = session.call("undo", json!({})).unwrap();
    assert_eq!(undone["change"], settled["changes"][0]);
    assert_eq!(found(&main.kanz, "Parking").1, 45);
    drop(session);

    // No server runs here now, and the main server is away.
    relay.close();
    let later = ["assign", "--category", "Fuel", "--add", "3"];
    assert_eq!(copy.ask(&later)["queued"], true);
    let taxi = taxi.to_string();
    let settle = |keep| copy.run(&["conflicts", "settle", &taxi, "--keep", keep]);
    let said = settle("theirs");
    assert_eq!(
        said.out, "Kept theirs. 1 change was left out.\n",
        "{said:?}"
    );
    let said = settle("mine");
    let change = Numbers::TEMPORARY.change;
    let did = "Changed −48.00 for Taxi in Outings, it was −45.00";
    assert_eq!(
        said.out,
        format!("{QUEUED}{did}\nTo take it back: kanz undo --change {change}\n"),
        "{said:?}"
    );
    let said = copy.run(&["conflicts", "list"]);
    assert_eq!(said.out, "There are no conflicts.\n", "{said:?}");
    // It was made last, though something else was queued before that choice. An undo that names nothing takes
    // it back, whoever asks.
    let undone = json!(format!("Undone: {did}"));
    assert_eq!(copy.ask(&["undo"])["did"], undone);
    copy.ask(&["redo"]);
    let mut session = Session::start(&copy);
    let listed = session.call("list_changes", json!({"limit": 1})).unwrap();
    assert_eq!(listed["changes"][0]["did"], did);
    assert_eq!(session.call("undo", json!({})).unwrap()["did"], undone);
    session.call("redo", json!({})).unwrap();
    drop(session);
    assert_eq!(
        (found(&copy, "Taxi").1, found(&main.kanz, "Taxi").1),
        (48, 45)
    );
    relay.open();
    assert_eq!(copy.ask(&["sync", "now"])["text"], "Up to date");
    assert_eq!(found(&main.kanz, "Taxi").1, 48);
    assert_eq!(history(&copy), history(&main.kanz));
    let refused = settle("mine");
    assert_eq!(refused.code, 1, "{refused:?}");
    assert_eq!(
        refused.err,
        "This conflict is settled already.\nTo take the change back, undo it in History.\n"
    );
}

/// A server whose disk is full for as long as somebody says so.
struct OnADisk {
    serving: Serving,
    is_full: PathBuf,
}

impl OnADisk {
    fn serve(kanz: &Kanz, library: &Path, args: &[&str]) -> Self {
        let is_full = kanz.data().with_file_name("is-full");
        let mut command = kanz.command(&[&["serve"], args].concat());
        command
            .env("LD_PRELOAD", library)
            .env("KANZ_FAULT_DIR", kanz.data().canonicalize().unwrap())
            .env("KANZ_FAULT_FULL_WHILE", &is_full)
            .stdout(Stdio::null());
        let serving = Serving(command.spawn().unwrap());
        kanz.has_its_ports(serving.0.id(), PATIENCE).unwrap();
        Self { serving, is_full }
    }

    fn is_full(&self) {
        std::fs::write(&self.is_full, "").unwrap();
    }

    fn has_room(&self) {
        std::fs::remove_file(&self.is_full).unwrap();
    }
}

/// R12, R46: the main server has no room for a change while its caller waits. Then this computer has none for
/// the file that would show one. Both callers are told that their change is queued, and it is sent when there
/// is room. A new change that has no room here is refused.
#[test]
fn a_change_that_finds_no_room_is_queued_and_sent_once_there_is() {
    let (mut main, copy, relay) = with_a_copy();
    let port = main.kanz.address()["network"]["url"].clone();
    let port = port
        .as_str()
        .unwrap()
        .rsplit_once(':')
        .unwrap()
        .1
        .to_owned();
    main.stop();
    let on = ["--host", "127.0.0.1", "--allow-remote", "--port", &port];
    let (_folder, library) = faults();
    let there = OnADisk::serve(&main.kanz, &library, &on);
    let here = OnADisk::serve(&copy, &library, &[]);
    let status = || copy.ask(&["sync", "status"]);
    let is_connected = || copy.ask(&["sync", "now"])["state"] == "connected";
    wait(is_connected);
    let before = assigned(&copy);

    there.is_full();
    let said = copy.run(&assign("5", "there"));
    assert_eq!(said.code, 0, "{said:?}");
    assert!(said.out.starts_with(QUEUED), "{said:?}");
    let sync = status();
    assert_eq!(
        sync["text"], "The disk of the main server is full",
        "{sync}"
    );
    assert_eq!(sync["queued"], 1);
    assert_eq!(assigned(&copy), before + 5, "it is in the figures here");
    there.has_room();
    wait(is_connected);
    assert_eq!(times(&main.kanz, "there"), 1);

    // It is on its way, and nothing comes back.
    relay.set([Rule::once("/v1/assign", Does::Loses)]);
    let said = thread::scope(|scope| {
        let first = scope.spawn(|| copy.run(&assign("7", "here")));
        wait(|| queue(&copy).last().is_some_and(|row| row[2] == "sent"));
        here.is_full();
        relay.hold();
        first.join().unwrap()
    });
    assert_eq!(said.code, 0, "{said:?}");
    assert_eq!(
        said.out.lines().next(),
        Some(&*format!("{QUEUED}Assigned 7.00 to Groceries"))
    );
    assert!(!said.out.contains("To take it back"), "{said:?}");
    let sync = status();
    assert_eq!(sync["text"], "The disk of this computer is full", "{sync}");
    assert_eq!(sync["queued"], 1);
    let refused = copy.run(&assign("9", "new"));
    let told =
        "The disk of this computer is full, so nothing was changed.\nMake room on it, then try \
                again.\n"
            .to_owned();
    assert_eq!((refused.code, &refused.err), (1, &told));
    assert_eq!(queue(&copy).len(), 2, "nothing is left of it");

    // The main server is still silent, and this computer can write again.
    here.has_room();
    let new = copy.ask(&assign("9", "new"));
    assert_eq!(new["queued"], true, "{new}");
    assert_eq!(assigned(&copy), before + 5 + 7 + 9);
    wait(|| status()["text"] == "Offline, 2 changes queued");

    // The file is there by now, and the queue has no room for one more.
    here.is_full();
    let refused = copy.run(&assign("1", "full"));
    assert_eq!((refused.code, &refused.err), (1, &told));
    wait(|| status()["text"] == "The disk of this computer is full");
    assert_eq!(assigned(&copy), before + 5 + 7 + 9);
    here.has_room();
    assert_eq!(copy.ask(&assign("1", "full"))["queued"], true);
    wait(|| status()["text"] == "Offline, 3 changes queued");
    relay.set([]);
    relay.open();
    wait(is_connected);
    for key in ["there", "here", "new", "full"] {
        assert_eq!(times(&main.kanz, key), 1, "{key}");
    }
    assert_eq!(history(&copy), history(&main.kanz));
    drop((there.serving, here.serving));
    for kanz in [&main.kanz, &copy] {
        assert_eq!(kanz.ask(&["check"])["fine"], true);
    }
}

/// No server runs on this computer, so each command has the budget for itself. One that only reads asks nobody and
/// waits for nobody. One that changes something, and `kanz sync now`, send what waited.
#[test]
fn a_computer_with_only_commands_sends_what_waits_with_the_next_change() {
    let (main, copy, relay) = with_a_copy();
    // Nobody refuses the connection, and nobody answers.
    relay.hold();
    let before = assigned(&copy);
    let begun = Instant::now();
    let said = copy.run(&assign("5", "alone"));
    assert!(said.out.starts_with(QUEUED), "{said:?}");
    let waited = begun.elapsed();
    assert!(
        waited > Duration::from_secs(2),
        "it has one try: {waited:?}"
    );
    let begun = Instant::now();
    assert_eq!(assigned(&copy), before + 5);
    let read = begun.elapsed();
    assert!(read < waited - Duration::from_secs(1), "{read:?}");

    relay.open();
    assert_eq!(assigned(&copy), before + 5);
    assert_eq!(
        times(&main.kanz, "alone"),
        0,
        "a command that reads sends nothing"
    );
    let next = copy.ask(&assign("2", "next"));
    assert!(next.get("queued").is_none(), "{next}");
    assert_eq!(
        (times(&main.kanz, "alone"), times(&main.kanz, "next")),
        (1, 1)
    );

    relay.close();
    assert_eq!(copy.ask(&assign("1", "last"))["queued"], true);
    relay.open();
    assert_eq!(copy.ask(&["sync", "now"])["text"], "Up to date");
    assert_eq!(times(&main.kanz, "last"), 1);
    assert_eq!(history(&copy), history(&main.kanz));
}

/// Two changes wait on a copy, and its server runs with an `offline.db`.
fn with_two_that_wait() -> (Main, Kanz, Relay, Serving) {
    let (main, copy, relay) = with_a_copy();
    relay.close();
    for (add, key) in [("3", "first"), ("5", "second")] {
        assert_eq!(copy.ask(&assign(add, key))["queued"], true, "{key}");
    }
    let serving = copy.serve();
    (main, copy, relay, serving)
}

/// Nothing of the budget file can be read any more, nor of its log. SQLite reads a file again that another program
/// wrote to.
fn spoil(kanz: &Kanz) {
    let another = Connection::open(kanz.file("kanz.db")).unwrap();
    let writes = "CREATE TABLE another (one); DROP TABLE another";
    another.execute_batch(writes).unwrap();
    for name in ["kanz.db", "kanz.db-wal"] {
        if let Ok(found) = std::fs::metadata(kanz.file(name)) {
            // It stays as long as it was, and is the same file.
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .open(kanz.file(name))
                .unwrap();
            let spoilt = vec![0x55; usize::try_from(found.len()).unwrap()];
            file.write_all(&spoilt).unwrap();
        }
    }
}

/// The last whole budget: its name, and which of the two changes it has. There is one and no other.
fn last_whole(kanz: &Kanz) -> (String, Vec<String>) {
    let names = std::fs::read_dir(kanz.data()).unwrap();
    let names = names.map(|one| one.unwrap().file_name().into_string().unwrap());
    let is_one = |name: &String| name.starts_with("offline") && name.ends_with(".db");
    let mut names: Vec<_> = names.filter(is_one).collect();
    let name = names.pop().unwrap();
    assert!(names.is_empty(), "{name} and {names:?}");
    let path = kanz.file(&name);
    assert!(can_be_read(&path).unwrap(), "{name}");
    let sql = open_reader(&path).unwrap();
    let says = "SELECT substr(idempotency_key, instr(idempotency_key, '/') + 1) FROM applications
         WHERE version >= ?1 ORDER BY version";
    let mut read = sql.prepare(says).unwrap();
    let first = i64::try_from(Numbers::TEMPORARY.version).unwrap();
    let keys = read.query_map([first], |row| row.get(0));
    (name, keys.unwrap().map(Result::unwrap).collect())
}

/// What everyone is told of it.
fn lost(kanz: &Kanz, kept: &str) -> String {
    format!(
        "The budget file on this computer is damaged. The 2 changes that wait are safe, and a new file \
         comes by itself once this computer syncs again. A whole one is kept in {}.",
        kanz.file(kept).display()
    )
}

/// `kanz.db` is damaged while the copy goes on. `kanz status`, `kanz sync status` and an assistant say so in the same
/// words, also after the program was killed and started again. What they name is whole and is no backup.
#[test]
fn a_lost_budget_is_told_by_every_program_in_the_same_words() {
    let (main, copy, relay, serving) = with_two_that_wait();
    let before = assigned(&copy);
    let text = "Offline, 2 changes queued, and the budget file here is damaged";
    let all_say = |lost: &str| {
        let status = copy.run(&["status"]);
        assert!(
            status.out.lines().any(|line| line.ends_with(lost)),
            "{lost}\n{status:?}"
        );
        let sync = copy.run(&["sync", "status"]);
        let said: Vec<_> = sync.out.lines().take(2).collect();
        assert_eq!(said, [text, lost]);
        let mut session = Session::start(&copy);
        let sync = session.call("get_sync", json!({})).unwrap();
        assert_eq!((&sync["text"], &sync["next"]), (&json!(text), &json!(lost)));
        let status = session.call("get_status", json!({})).unwrap();
        assert_eq!(status["damage"], lost);
    };
    assert_eq!(copy.ask(&["sync", "status"])["next"], Value::Null);
    spoil(&copy);
    all_say(&lost(&copy, "offline.db"));
    assert_eq!(assigned(&copy), before, "it is shown all the same");

    drop(serving);
    let _ = std::fs::remove_file(copy.file("server.json"));
    let serving = copy.serve();
    let (kept, keys) = last_whole(&copy);
    assert!(kept.starts_with("offline-2026-12-15-"), "{kept}");
    assert_eq!(keys, ["first", "second"]);
    all_say(&lost(&copy, &kept));
    let refused = copy.run(&["get-category", "Groceries"]);
    assert!(refused.err.contains(&lost(&copy, &kept)), "{refused:?}");
    let backups = copy.run(&["backups", "list"]);
    assert!(!backups.out.contains("offline"), "{backups:?}");
    let path = copy.file(&kept).display().to_string();
    let another = Kanz::with_the_sample();
    let refused = another.run(&["backups", "restore", &path]);
    assert_eq!(refused.code, 1, "{refused:?}");

    relay.open();
    wait(|| copy.ask(&["sync", "now"])["text"] == "Up to date");
    assert_eq!(copy.ask(&["status"])["damage"], Value::Null);
    assert_eq!(assigned(&copy), before);
    assert_eq!(history(&copy), history(&main.kanz));
    assert_eq!(last_whole(&copy), (kept, keys), "nothing removes it");
    drop(serving);
}

/// R2: `kanz promote` finds the damage too. It keeps what is whole, says where, and the copy stays one.
#[test]
fn a_copy_that_lost_its_budget_is_not_promoted_and_says_where_a_whole_one_is() {
    let (_main, copy, _relay, serving) = with_two_that_wait();
    drop(serving);
    let _ = std::fs::remove_file(copy.file("server.json"));
    spoil(&copy);
    for time in ["first", "again"] {
        let refused = copy.run(&["promote", "--yes"]);
        assert_eq!(refused.code, 1, "{time}: {refused:?}");
        let (kept, keys) = last_whole(&copy);
        assert_eq!(keys, ["first", "second"], "{time}");
        assert!(
            refused.err.contains(&lost(&copy, &kept)),
            "{time}: {refused:?}"
        );
        assert_eq!(copy.ask(&["sync", "status"])["role"], "copy", "{time}");
    }
}

/// R2: a start finds the damage and keeps what is whole. It is killed at each step of that, and the disk is full from
/// the first write on, from the second on, and so on. There is always one whole budget with both changes, and the
/// next start says where.
#[test]
fn the_last_whole_budget_stays_whole_wherever_a_start_is_cut() {
    let (main, copy, relay, serving) = with_two_that_wait();
    drop(serving);
    let _ = std::fs::remove_file(copy.file("server.json"));
    spoil(&copy);
    let starts_well = |copy: &Kanz, how: &str| {
        let status = copy.ask(&["status"]);
        let (kept, keys) = last_whole(copy);
        assert_eq!(keys, ["first", "second"], "{how}");
        assert!(kept.starts_with("offline-"), "{how}: {kept}");
        assert_eq!(status["damage"], lost(copy, &kept), "{how}");
    };
    beside(&STEPS_OF_A_LOSS, |step| {
        let copy = again(&copy);
        assert!(cut(&copy, &["status"], step), "{step}");
        assert_eq!(last_whole(&copy).1, ["first", "second"], "{step}");
        starts_well(&copy, step);
    });

    let (_folder, library) = faults();
    // What the file was called after a start that had no room for so many writes.
    let names = Mutex::new(BTreeSet::new());
    let writes: Vec<_> = (1..=80).collect();
    beside(&writes, |first| {
        let copy = again(&copy);
        let mut command = copy.command(&["status"]);
        command
            .env("LD_PRELOAD", &library)
            .env("KANZ_FAULT_DIR", copy.data().canonicalize().unwrap())
            .env("KANZ_FAULT_FULL", first.to_string());
        let said: Said = command.output().unwrap().into();
        let how = format!("full from write {first} on");
        let (name, keys) = last_whole(&copy);
        assert_eq!(keys, ["first", "second"], "{how}: {said:?}");
        names.lock().unwrap().insert(name == "offline.db");
        starts_well(&copy, &how);
    });
    let names = names.into_inner().unwrap();
    assert_eq!(
        names,
        BTreeSet::from([false, true]),
        "it was full too early or too late"
    );

    relay.open();
    wait(|| copy.ask(&["sync", "now"])["text"] == "Up to date");
    assert_eq!(history(&copy), history(&main.kanz));
    assert_eq!(last_whole(&copy).1, ["first", "second"]);
}
