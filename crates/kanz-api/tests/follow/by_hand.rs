//! Somebody puts another file in the place of `kanz.db` by hand while Kanz has it open, or removes it
//! (R4). A copy gets its budget again. A main server says what happened, and changes nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

use kanz_commands::restore;
use kanz_relay::{Does, Relay, Rule};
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
        main.has_put_them_in();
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

/// Somebody made a copy of `kanz.db` by hand, and wants it back after a change. The file that is open and that
/// copy are of the same budget, and with the log of Kanz the two would even add up to all of it.
#[test]
fn an_older_copy_of_the_file_is_not_taken_for_a_touch() {
    type Copies = fn(&mut Pc);
    let made: [(&str, Copies); 2] = [
        ("while Kanz was stopped", |main| {
            main.stop();
            fs::copy(main.budget(), main.file("older.db")).unwrap();
            main.start();
        }),
        ("while Kanz runs", |main| {
            main.has_put_them_in();
            fs::copy(main.budget(), main.file("older.db")).unwrap();
        }),
    ];
    for (when, copies) in made {
        let mut main = Pc::with_another();
        main.assign(5);
        let version = main.version();
        copies(&mut main);
        main.assign(6);
        main.has_put_them_in();
        let events = main.events();
        fs::copy(main.file("older.db"), main.budget()).unwrap();
        assert_eq!(events.last().unwrap().0, "restart", "{when}");
        for (method, path) in [("GET", "/v1/snapshot"), ("POST", "/v1/undo")] {
            let (status, answer) = main.ask(method, path, &json!({}));
            assert_eq!((status, &answer["code"]), (503, &json!("no_budget")));
        }
        main.stop();
        let there = fs::read(main.budget()).unwrap();
        assert!(fs::read(main.file("older.db")).unwrap() == there, "{when}");
        main.start();
        assert_eq!(main.version(), version, "{when}");
        main.adds_up();
    }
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
        copy.has_put_them_in();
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
        copy.has_put_them_in();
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

/// The budget of the main server comes slowly from now on, and is written beside the one here.
fn comes_slowly(relay: &Relay) {
    relay.set([Rule::always(FILE, Does::Waits(Duration::from_millis(200)))]);
}

fn until_it_comes(pc: &Pc) {
    let coming = pc.file("kanz.db.coming");
    until("it comes", || coming.exists());
}

/// What its owner agreed to give up is the budget that was there. So it joins nothing, and the file that
/// was put there stays.
#[test]
fn a_file_that_is_put_there_while_a_main_server_joins_is_not_replaced() {
    for (way, put) in WAYS {
        let (main, joins) = (Pc::with_the_sample(), Pc::with_another());
        let relay = Relay::start(main.network()).unwrap();
        let file = main.device_for(relay.address());
        let backup = backup_of(&joins);
        joins.assign(5);
        joins.has_put_them_in();
        comes_slowly(&relay);
        let (status, answer) = thread::scope(|scope| {
            let joined = scope.spawn(|| joins.connect_with(&file, true));
            until_it_comes(&joins);
            put(&backup, &joins.budget());
            joined.join().unwrap()
        });
        assert_eq!(
            (status, &answer["code"]),
            (503, &json!("no_budget")),
            "{way}: {answer}"
        );
        let message = answer["message"].as_str().unwrap();
        assert!(message.contains("while Kanz was running"), "{message}");
        assert!(!joins.file("kanz.db.coming").exists(), "{way}");
        assert_eq!(joins.budget().exists(), way != "removed");
        if way != "removed" {
            let mut joins = joins;
            joins.stop();
            joins.start();
            assert_eq!(joins.sync()["role"], "main");
            joins.adds_up();
        }
    }
}

/// The main server went back to an older budget, and a person has the copy take it. That takes the place
/// of whatever is there by then, and what was put there is kept.
#[test]
fn a_file_that_is_put_there_while_a_copy_takes_another_budget_is_kept() {
    for (way, put) in WAYS {
        let (mut main, copy) = (Pc::with_another(), Pc::empty());
        let relay = copy.follow(&main);
        let (older, backup) = (backup_of(&main), backup_of(&copy));
        main.assign(5);
        copy.gets_all_of(&main);
        copy.has_put_them_in();
        main.stop();
        restore(&main.budget(), &older, main.clock.now()).unwrap();
        main.start();
        relay.leads_to(main.network());
        let file = main.device_for(relay.address());
        comes_slowly(&relay);
        let content = fs::read(&backup).unwrap();
        let (status, answer) = thread::scope(|scope| {
            let joined = scope.spawn(|| copy.connect_with(&file, true));
            until_it_comes(&copy);
            put(&backup, &copy.budget());
            joined.join().unwrap()
        });
        assert_eq!(status, 200, "{way}: {answer}");
        has_all_and_kept(&copy, &main, &content, usize::from(way != "removed"), way);
    }
}

/// The budget of a copy is gone and comes again, and somebody puts a file there meanwhile.
#[test]
fn a_file_that_is_put_there_while_the_budget_comes_again_is_kept() {
    for (way, put) in WAYS {
        if way == "removed" {
            continue;
        }
        let (main, copy) = (Pc::with_another(), Pc::empty());
        let relay = copy.follow(&main);
        let backup = backup_of(&copy);
        let content = fs::read(&backup).unwrap();
        main.assign(5);
        copy.gets_all_of(&main);
        comes_slowly(&relay);
        fs::remove_file(copy.budget()).unwrap();
        until_it_comes(&copy);
        put(&backup, &copy.budget());
        until("it is a copy again", || {
            let sync = copy.sync();
            assert_ne!(sync["state"], "needs_attention", "{way}: {sync}");
            sync["state"] == "connected" && copy.ask("GET", "/v1/snapshot", &Value::Null).0 == 200
        });
        has_all_and_kept(&copy, &main, &content, 1, way);
    }
}

/// The copy has the budget of the main server and goes on, and has a file with this content in `backups/`.
fn has_all_and_kept(copy: &Pc, main: &Pc, content: &[u8], times: usize, way: &str) {
    copy.gets_all_of(main);
    copy.is_like(main);
    assert!(!copy.file("kanz.db.coming").exists(), "{way}");
    let kept = copy.names("backups");
    let kept = kept.iter().map(|name| copy.file("backups").join(name));
    let has_it = kept.filter(|path| fs::read(path).unwrap() == content);
    assert_eq!(has_it.count(), times, "{way}: {:?}", copy.names("backups"));
    main.assign(9);
    copy.gets_all_of(main);
    copy.is_like(main);
    copy.adds_up();
}
