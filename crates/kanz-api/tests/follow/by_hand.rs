//! Somebody puts another file in the place of `kanz.db` by hand while Kanz has it open, or removes it
//! (R4). A copy gets its budget again. A main server says what happened, and changes nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

use kanz_store::copy_file;
use serde_json::{Value, json};

use crate::cuts::asked_for;
use crate::pc::{Pc, until};

const FILE: &str = "/v1/copy/file";

/// `mv`, `cp` and `rm`, with the backup of an earlier day.
type Way = fn(&Path, &Path);
const WAYS: [(&str, Way); 3] = [
    ("moved", |backup, budget| {
        fs::rename(backup, budget).unwrap()
    }),
    ("copied", |backup, budget| {
        fs::copy(backup, budget).unwrap();
    }),
    ("removed", |_, budget| fs::remove_file(budget).unwrap()),
];

/// A backup of the budget as it is, and then a change that it does not have.
fn backup_of(pc: &Pc) -> PathBuf {
    let backup = pc.file("of-before.db");
    copy_file(&pc.budget(), &backup).unwrap();
    backup
}

/// Nobody asks for anything, and those who follow hear of it all the same.
#[test]
fn a_main_server_says_what_happened_and_changes_nothing() {
    for (way, put) in WAYS {
        let mut main = Pc::with_another();
        let before = main.version();
        let backup = backup_of(&main);
        main.assign(5);
        let events = main.events();
        put(&backup, &main.budget());
        let there = fs::read(main.budget()).ok();
        let last = events.last().unwrap();
        assert_eq!(last.0, "restart", "{way}");

        let refused = |method: &str, path: &str, body: &Value| {
            let (status, answer) = main.ask(method, path, body);
            assert_eq!(
                (status, &answer["code"]),
                (503, &json!("no_budget")),
                "{path}"
            );
            let message = answer["message"].as_str().unwrap();
            assert!(message.contains("while Kanz was running"), "{message}");
            let next = answer["next"].as_str().unwrap();
            assert!(next.contains("`kanz backups restore`"), "{next}");
            answer
        };
        for path in [
            "/v1/snapshot",
            "/v1/overview",
            "/v1/sync",
            "/v1/admin/export?format=json",
        ] {
            refused("GET", path, &Value::Null);
        }
        let assign = json!({"category": "Groceries", "add": 1});
        let why = refused("POST", "/v1/assign", &assign);
        refused("POST", "/v1/admin/check", &Value::Null);
        let status = main.get("/v1/admin/status");
        let says = json!({"message": why["message"], "next": why["next"]});
        assert_eq!(status["no_budget"], says, "{way}");
        assert!(status["connections"].is_array());

        main.stop();
        assert_eq!(fs::read(main.budget()).ok(), there, "{way}");
        if way == "removed" {
            let kept = main.names("backups");
            let kept = kept.iter().find(|name| name.starts_with("replaced-"));
            fs::copy(main.file("backups").join(kept.unwrap()), main.budget()).unwrap();
        }
        main.start();
        let is_whole = way == "removed";
        assert_eq!(main.version(), before + u64::from(is_whole), "{way}");
        assert_eq!(main.get("/v1/admin/status")["no_budget"], Value::Null);
        main.adds_up();
        main.assign(7);
    }
}

/// A program changed the date of the file. It is found out while nobody asks for anything, or by the first
/// who does, and nobody hears of it.
#[test]
fn a_main_server_goes_on_when_the_file_was_only_touched() {
    let mut main = Pc::with_another();
    main.assign(5);
    let (mut events, version) = (main.events(), main.version());
    let touch = || {
        let file = fs::File::options().write(true).open(main.budget());
        file.unwrap().set_modified(SystemTime::now()).unwrap();
    };
    touch();
    main.assign(6);
    touch();
    // Longer than until somebody looks at the file by itself.
    thread::sleep(Duration::from_secs(4));
    main.assign(7);
    for saved in [version + 1, version + 2] {
        let (event, data) = events.next().unwrap();
        assert_eq!(
            (event.as_str(), &data["version"]),
            ("change", &json!(saved))
        );
    }
    assert_eq!(main.get("/v1/admin/status")["no_budget"], Value::Null);
    assert_eq!(main.names("backups"), Vec::<String>::new());
    main.stop();
    main.start();
    assert_eq!(main.version(), version + 2);
    main.adds_up();
}

/// It has the budget that it had, and waits.
#[test]
fn a_copy_waits_for_a_main_server_without_its_budget() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let _relay = copy.follow(&main);
    main.assign(5);
    copy.gets_all_of(&main);
    let version = copy.version();
    let backup = backup_of(&main);
    fs::rename(backup, main.budget()).unwrap();
    until("it is offline", || copy.state() == "offline");
    assert_eq!(copy.version(), version);
}

/// The main server has the budget. What was put there is kept: somebody meant something by it.
#[test]
fn a_copy_gets_its_budget_again_and_keeps_what_was_put_there() {
    for (way, put) in WAYS {
        let (main, copy) = (Pc::with_another(), Pc::empty());
        let relay = copy.follow(&main);
        let backup = backup_of(&copy);
        let content = fs::read(&backup).unwrap();
        main.assign(5);
        copy.gets_all_of(&main);
        put(&backup, &copy.budget());
        until("the budget is here again", || {
            let sync = copy.sync();
            assert_ne!(sync["state"], "needs_attention", "{sync}");
            sync["state"] == "connected" && copy.ask("GET", "/v1/snapshot", &Value::Null).0 == 200
        });
        copy.is_like(&main);
        assert_eq!(asked_for(&relay, FILE), 2, "{way}");
        let kept = copy.names("backups");
        let kept = kept.iter().map(|name| copy.file("backups").join(name));
        let has_it = kept
            .filter(|path| fs::read(path).unwrap() == content)
            .count();
        assert_eq!(has_it, usize::from(way != "removed"), "{way}");
        main.assign(9);
        copy.gets_all_of(&main);
        copy.is_like(&main);
        copy.adds_up();
    }
}

/// Somebody makes a change right after it. With a key it waits for the budget and is made once, whoever
/// noticed the file first.
#[test]
fn a_change_that_meets_another_file_waits_for_the_budget() {
    for (way, put) in WAYS {
        let (main, copy) = (Pc::with_another(), Pc::empty());
        let _relay = copy.follow(&main);
        let backup = backup_of(&copy);
        main.assign(5);
        copy.gets_all_of(&main);
        let version = main.version();
        put(&backup, &copy.budget());
        let add = json!({"category": "Groceries", "add": 1, "idempotency_key": "meets"});
        for _ in 0..2 {
            let (status, answer) = copy.ask("POST", "/v1/assign", &add);
            assert_eq!(status, 200, "{way}: {answer}");
            assert!(answer["change"].is_i64(), "{way}: {answer}");
        }
        assert_eq!(main.version(), version + 1, "{way}");
        copy.gets_all_of(&main);
        copy.is_like(&main);
        copy.adds_up();
    }
}
