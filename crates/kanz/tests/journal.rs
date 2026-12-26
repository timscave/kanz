//! A power cut in the middle of a write to a file of the budget. SQLite has what was there in a
//! `-journal` beside it, and gives nobody the file to read before somebody opened it to write. So each
//! way to the budget is the first one here, and has to open it. The rule is R4 of
//! `docs/architecture/sync.md`.

mod common;
#[path = "../../kanz-store/tests/common/cut.rs"]
mod cut;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use common::{Kanz, Said, again, faults};
use cut::{cut, journal};
use rusqlite::Connection;
use serde_json::Value;

/// All that a person can do first. Each of them reads the budget, or the machine, before it writes.
const DOORS: [&[&str]; 14] = [
    &["serve"],
    &["init"],
    &["migrate"],
    &["status"],
    &["check"],
    &["export", "--to", "all.json"],
    &["log"],
    &["get-overview"],
    &["assign", "--category", "Groceries", "--add", "1"],
    &["sync", "status"],
    &["backups", "list"],
    &["backups", "make"],
    &["backups", "restore", "2026-12-15"],
    &["devices", "list"],
];

/// The sample budget with a backup of today.
fn with_a_backup() -> Kanz {
    let kanz = Kanz::with_the_sample();
    kanz.ask(&["backups", "make"]);
    kanz
}

/// The numbers of the last changes.
fn history(kanz: &Kanz) -> Vec<i64> {
    let log = kanz.ask(&["log", "--limit", "10"]);
    let all = log["changes"].as_array().unwrap().iter();
    all.map(|one| one["id"].as_i64().unwrap()).collect()
}

/// Goes through a door. What it said when it did not open.
fn goes(kanz: &Kanz, door: &[&str]) -> Result<(), Said> {
    if door == ["serve"] {
        let _serving = kanz.serve();
        assert_eq!(kanz.run(&["get-overview"]).code, 0);
        return Ok(());
    }
    let said = kanz.run(door);
    match said.code {
        0 => Ok(()),
        _ => Err(said),
    }
}

/// Goes through every door after something was done to a data directory. `name` is the file that was
/// cut. Everything is as before, but for the change of the one that makes one.
fn every_door_opens(before: &Kanz, name: &str, cut: impl Fn(&Path) + Sync) {
    let whole = history(before);
    let failed = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for doors in DOORS.chunks(4) {
            let (whole, failed, cut) = (&whole, &failed, &cut);
            scope.spawn(move || {
                for door in doors {
                    let kanz = again(before);
                    let file = kanz.file(name);
                    cut(&file);
                    assert!(journal(&file).exists());
                    if let Err(said) = goes(&kanz, door) {
                        let line = format!("{door:?} after a cut in {name}: {}", said.err.trim());
                        failed.lock().unwrap().push(line);
                        continue;
                    }
                    let mut now = history(&kanz);
                    if door[0] == "assign" {
                        now.remove(0);
                    }
                    assert_eq!(now, whole[..now.len()], "{door:?}");
                    assert_eq!(kanz.ask(&["check"])["fine"], true, "{door:?}");
                    if !name.starts_with("backups") {
                        assert!(!journal(&file).exists(), "{door:?}");
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn a_budget_that_was_cut_is_opened_by_whoever_comes_first() {
    every_door_opens(&with_a_backup(), "kanz.db", |file| {
        cut(file, "application_rows")
    });
}

/// `queue.db` is read before anything else is.
#[test]
fn a_cut_in_the_file_of_the_machine_keeps_nobody_out() {
    let kanz = with_a_backup();
    let queue = Connection::open(kanz.file("queue.db")).unwrap();
    // Many lines, so that it writes before the end.
    let lines = "WITH RECURSIVE many (one) AS (SELECT 1 UNION ALL SELECT one + 1 FROM many WHERE one < 5000)
                 INSERT INTO admin_log (at, did) SELECT one, 'Did something, and this is a line' FROM many";
    queue.execute_batch(lines).unwrap();
    drop(queue);
    every_door_opens(&kanz, "queue.db", |file| cut(file, "admin_log"));
}

/// A backup that was copied from a computer whose power went. It is needed when nothing else is left.
#[test]
fn a_backup_that_was_cut_is_put_back() {
    let name = "backups/kanz-2026-12-15.db";
    let kanz = with_a_backup();
    cut(&kanz.file(name), "application_rows");
    let listed = kanz.ask(&["backups", "list"]);
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    let whole = history(&kanz);
    kanz.ask(&["backups", "restore", "2026-12-15"]);
    assert_eq!(history(&kanz), whole);
    assert_eq!(kanz.ask(&["check"])["fine"], true);
}

/// What was there of the backup before is no part of the one that takes its place.
#[test]
fn a_new_backup_gets_nothing_of_one_that_was_cut() {
    let name = "backups/kanz-2026-12-15.db";
    let kanz = with_a_backup();
    for _ in 0..3 {
        kanz.ask(&["assign", "--category", "Groceries", "--add", "1"]);
    }
    let whole = history(&kanz);
    cut(&kanz.file(name), "application_rows");
    kanz.ask(&["backups", "make"]);
    assert!(!journal(&kanz.file(name)).exists());
    kanz.ask(&["backups", "restore", "2026-12-15"]);
    assert_eq!(history(&kanz), whole);
    assert_eq!(kanz.ask(&["check"])["fine"], true);
}

fn is_hot(journal: &Path) -> bool {
    std::fs::read(journal).is_ok_and(|content| content.first().is_some_and(|first| *first != 0))
}

/// The same made by Kanz itself: it is killed when the file is written and the `-journal` not yet gone,
/// each time that it comes to that as it joins. The file is closed and opened there.
#[test]
fn a_kill_as_the_file_is_closed_or_opened_leaves_a_budget_that_opens() {
    let main = Kanz::with_the_sample();
    let port = common::port().to_string();
    let _serving = main.serve_with(&["--host", "127.0.0.1", "--allow-remote", "--port", &port]);
    let added = main.ask(&["devices", "add", "Laptop", "--to", "laptop.kanz"]);
    let file = PathBuf::from(added["file"].as_str().unwrap());
    let connect = ["connect", file.to_str().unwrap(), "--replace"];
    let own = Kanz::empty();
    own.ask(&["init"]);
    own.ask(&["start-budget", "--currency", "MAD"]);

    let (_folder, library) = faults();
    let (mut hot, mut roles) = (0, Vec::new());
    for at in 1.. {
        assert!(at < 50, "it never ends");
        let kanz = again(&own);
        let mut command = kanz.command(&connect);
        command
            .env("LD_PRELOAD", &library)
            .env("KANZ_FAULT_UNLINK", at.to_string());
        let said: Said = command.output().unwrap().into();
        if said.code == 0 {
            break;
        }
        assert_eq!(said.code, 9, "{said:?}");
        if !is_hot(&journal(&kanz.file("kanz.db"))) {
            continue;
        }
        hot += 1;
        let role = |kanz: &Kanz| -> Value { kanz.ask(&["sync", "status"])["role"].take() };
        let nexts: [&[&str]; 5] = [
            &["serve"],
            &["export", "--to", "all.json"],
            &["check"],
            &["migrate"],
            &connect,
        ];
        for next in nexts {
            let kanz = again(&kanz);
            if let Err(said) = goes(&kanz, next) {
                panic!("killed at {at}, then {next:?}: {said:?}");
            }
            let role = role(&kanz);
            let whose = if role == "copy" { &main } else { &own };
            assert_eq!(
                history(&kanz),
                history(whose),
                "killed at {at}, then {next:?}"
            );
            assert_eq!(kanz.ask(&["check"])["fine"], true);
            if next != connect {
                roles.push(role);
            }
        }
    }
    // As it closes its own, and as it opens the one that came.
    assert!(hot >= 2, "{hot}");
    assert!(roles.iter().any(|role| role == "main") && roles.iter().any(|role| role == "copy"));
}
