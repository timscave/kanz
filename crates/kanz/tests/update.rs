//! The first command after an update from 0.2.0, and a restored backup, cut at every step. What
//! belongs to the machine moves out of the budget file then, and nobody may lose any of it. The
//! rules are those of `docs/architecture/sync.md`.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use common::{Kanz, Said, Serving, ask_to_stop};
use kanz_api::client::Client;
use kanz_commands::token_hash;
use kanz_store::STEPS;
use rusqlite::Connection;
use serde_json::Map;

/// Made by 0.2.0 itself. Two apps are let in and one is revoked. The dump has a name in the place of
/// each hash. Two devices are written into it: 0.2.0 makes none, and keeps those it finds.
const OF_0_2_0: &str = include_str!("../../kanz-store/tests/files/budget-0.2.0.sql");
const HASHES: [(&str, &str); 2] = [
    ("hash of the assistant", ASSISTANT),
    ("hash of the sheet", SHEET),
];
const ASSISTANT: &str = "the assistant of the test";
const SHEET: &str = "the sheet of the test";
/// What the file has of the machine beside the hashes, and what no budget file may have.
const SECRETS: [&str; 6] = [
    "Another laptop",
    "Another desk",
    "Assistant on this computer",
    "Budget sheet",
    "Old script",
    "Revoked",
];
const VERSIONS: i64 = 17;

const SERVE: &[&str] = &["serve"];
const MIGRATE: &[&str] = &["migrate"];
const INIT: &[&str] = &["init"];
const RESTORE: &[&str] = &["backups", "restore", "2026-12-14"];
const STATUS: &[&str] = &["status"];
const COMMANDS: [&[&str]; 5] = [SERVE, MIGRATE, INIT, RESTORE, STATUS];

/// The token of a device, which has a form of its own.
fn device(digit: &str) -> String {
    format!("kanz_device_{}", digit.repeat(64))
}

fn laptop() -> String {
    device("1")
}

fn desk() -> String {
    device("2")
}

fn write_0_2_0(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = Connection::open(path).unwrap();
    file.pragma_update(None, "journal_mode", "wal").unwrap();
    let mut dump = OF_0_2_0.to_owned();
    for (name, token) in HASHES {
        assert!(dump.contains(name));
        dump = dump.replace(name, &token_hash(token));
    }
    file.execute_batch(&dump).unwrap();
    file.execute(
        "INSERT INTO connections VALUES
         (1000001, 'Another laptop', 'device', ?1, 1797343444, NULL, NULL),
         (1000002, 'Another desk', 'device', ?2, 1797343444, NULL, NULL)",
        [token_hash(&laptop()), token_hash(&desk())],
    )
    .unwrap();
}

/// A data directory as 0.2.0 leaves it, with a backup of the day before.
fn of_0_2_0() -> Kanz {
    let kanz = Kanz::empty();
    write_0_2_0(&kanz.file("kanz.db"));
    write_0_2_0(&kanz.file("backups/kanz-2026-12-14.db"));
    kanz
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for one in std::fs::read_dir(from).unwrap() {
        let one = one.unwrap();
        let to = to.join(one.file_name());
        if one.file_type().unwrap().is_dir() {
            copy_folder(&one.path(), &to);
        } else {
            std::fs::copy(one.path(), to).unwrap();
        }
    }
}

fn again(from: &Kanz) -> Kanz {
    let kanz = Kanz::empty();
    copy_folder(&from.data(), &kanz.data());
    kanz
}

/// Runs a command that ends at a step. Answers whether it came to it.
fn cut(kanz: &Kanz, args: &[&str], step: &str) -> bool {
    let mut command = kanz.command(args);
    command.env("KANZ_END_AT", step);
    if args == SERVE {
        // It would go on for ever when it does not come to the step.
        let mut serving = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut code = None;
        common::wait(|| {
            code = serving.try_wait().unwrap().map(|status| status.code());
            code.is_some() || kanz.file("server.json").exists()
        });
        if code.is_none() {
            ask_to_stop(&serving.id().to_string());
            assert!(common::ended(&mut serving).success());
        }
        return code == Some(Some(9));
    }
    let said: Said = command.output().unwrap().into();
    assert!(said.code == 9 || said.code == 0, "{step}: {said:?}");
    said.code == 9
}

fn lets_in(url: &str, token: &str) -> bool {
    let client = Client::new(url.to_owned(), token.to_owned(), "api");
    let overview = kanz_commands::operation("get_overview").unwrap();
    client.run(&overview.definition, Map::new()).is_ok()
}

fn number(file: &Path, sql: &str) -> i64 {
    let file = kanz_store::open_reader(file).unwrap();
    file.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn text(file: &Path, sql: &str) -> String {
    let file = kanz_store::open_reader(file).unwrap();
    file.query_row(sql, [], |row| row.get(0)).unwrap()
}

/// Serves the budget to this computer and to devices, both at 127.0.0.1. The two addresses.
fn serve(kanz: &Kanz) -> (Serving, String, String) {
    let port = common::port();
    let on = ["--host", "127.0.0.1", "--port", &port.to_string()];
    let serving = kanz.serve_with(&[&on[..], &["--allow-remote"]].concat());
    let url = kanz.address()["url"].as_str().unwrap().to_owned();
    (serving, url, format!("http://127.0.0.1:{port}"))
}

/// Everything 0.2.0 had is there, and the apps and the devices get in.
fn nothing_is_lost(kanz: &Kanz, about: &str) {
    let (mut serving, url, network) = serve(kanz);
    assert!(lets_in(&url, ASSISTANT), "{about}: the assistant is out");
    assert!(lets_in(&url, SHEET), "{about}: the sheet is out");
    assert!(!lets_in(&url, "a token of nobody"), "{about}");
    // Something else may have had the port for a moment.
    common::wait(|| lets_in(&network, &laptop()));
    assert!(lets_in(&network, &desk()), "{about}: the desk is out");
    assert!(!lets_in(&network, SHEET), "{about}");
    for device in [laptop(), desk()] {
        assert!(!lets_in(&url, &device), "{about}: a device is in here");
    }
    let connections = kanz.ask(&["connections", "list"]);
    let connections: BTreeMap<_, _> = connections
        .as_array()
        .unwrap()
        .iter()
        .map(|one| (one["id"].as_i64().unwrap(), one["revoked"].is_null()))
        .collect();
    let expected = BTreeMap::from([(1, true), (2, true), (3, false)]);
    assert_eq!(connections, expected, "{about}");
    let checked = kanz.ask(&["check"]);
    assert_eq!(checked["fine"], true, "{about}: {checked}");
    ask_to_stop(&serving.0.id().to_string());
    assert!(serving.0.wait().unwrap().success());

    let (budget, queue) = (kanz.file("kanz.db"), kanz.file("queue.db"));
    // All seven lines, each once, with the numbers they had.
    let old = "SELECT count(*) FROM admin_log WHERE id <= 7 AND at <= 1797343446";
    assert_eq!(number(&queue, old), 7, "{about}");
    let twice = "SELECT count(*) - count(DISTINCT id) FROM admin_log";
    assert_eq!(number(&queue, twice), 0, "{about}");
    let versions = number(&budget, "SELECT max(version) FROM applications");
    assert_eq!(versions, VERSIONS, "{about}");
    // The limits of an app count what it did, also before the update.
    let by_apps = "SELECT count(*) FROM applications WHERE connection_id IS NOT NULL";
    assert_eq!(number(&budget, by_apps), 3, "{about}");
    let both = "SELECT budget || replaced || incoming FROM machine";
    let own = "SELECT identity || replaced || 0 FROM budget";
    assert_eq!(text(&queue, both), text(&budget, own), "{about}");
    assert!(!kanz.file("kanz.new.db").exists(), "{about}");
    no_budget_file_has_a_secret(kanz, about);
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for one in std::fs::read_dir(folder).unwrap() {
        let path = one.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// The bytes of every file but `queue.db` and the backup that 0.2.0 made (R3).
fn no_budget_file_has_a_secret(kanz: &Kanz, about: &str) {
    let name = text(&kanz.file("queue.db"), "SELECT name FROM machine");
    let history = text(&kanz.file("queue.db"), "SELECT history FROM machine");
    let tokens = [ASSISTANT.to_owned(), SHEET.to_owned(), laptop(), desk()];
    let hashes = tokens.map(|token| token_hash(&token));
    let hashes = hashes.iter().map(String::as_str);
    let secrets = SECRETS.iter().copied().chain([&*name, &*history]);
    let secrets = secrets.chain(hashes);
    let secrets: Vec<_> = secrets.collect();
    for path in files(&kanz.data()) {
        let file = path.file_name().unwrap().to_str().unwrap();
        if file.starts_with("queue.db") || file == "kanz-2026-12-14.db" {
            continue;
        }
        let content = std::fs::read(&path).unwrap();
        for secret in &secrets {
            let mut parts = content.windows(secret.len());
            let found = parts.any(|part| part == secret.as_bytes());
            assert!(!found, "{about}: {secret} is in {file}");
        }
    }
}

/// Does each of them beside the others, as many at a time as there are processors, and no more
/// than eight.
fn beside<T: Sync>(all: &[T], run: impl Fn(&T) + Sync) {
    let next = Mutex::new(all.iter());
    let many = std::thread::available_parallelism().map_or(2, |many| many.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..many {
            scope.spawn(|| {
                loop {
                    let Some(one) = next.lock().unwrap().next() else {
                        break;
                    };
                    run(one);
                }
            });
        }
    });
}

/// R3, R4: whatever is run first, wherever it is cut, and whatever comes next.
#[test]
fn a_first_command_that_is_cut_loses_nothing() {
    let reached = Mutex::new(BTreeSet::new());
    let firsts: Vec<_> = COMMANDS
        .iter()
        .flat_map(|first| STEPS.map(|step| (*first, step)))
        .collect();
    beside(&firsts, |(first, step)| {
        let kanz = of_0_2_0();
        if !cut(&kanz, first, step) {
            return;
        }
        reached.lock().unwrap().insert((first.join(" "), *step));
        for next in COMMANDS {
            let about = format!(
                "{} cut at \"{step}\", then {}",
                first.join(" "),
                next.join(" ")
            );
            let kanz = again(&kanz);
            if next != SERVE {
                let said = kanz.run(next);
                assert_eq!(said.code, 0, "{about}: {said:?}");
            }
            nothing_is_lost(&kanz, &about);
        }
    });
    let reached = reached.into_inner().unwrap();
    let restore = RESTORE.join(" ");
    // A step that nothing comes to holds nothing. Some are of a later start: see below.
    for step in STEPS.iter().filter(|step| !LATER.contains(step)) {
        assert!(reached.contains(&(restore.clone(), *step)), "{step}");
    }
    for first in COMMANDS {
        for step in STEPS[..6].iter().filter(|step| !LATER.contains(step)) {
            assert!(
                reached.contains(&(first.join(" "), *step)),
                "{first:?} {step}"
            );
        }
    }
}

const OF_A_COUNT: &str = "the count is in queue.db";
const NUMBERS: &str = "the old numbers are free";
const APPS: &str = "the old apps are in queue.db";
/// What a first start after an update does not come to.
const LATER: [&str; 3] = [OF_A_COUNT, NUMBERS, APPS];

/// R40.
#[test]
fn a_start_that_is_cut_between_the_two_counts_is_finished_by_the_next() {
    let kanz = of_0_2_0();
    assert_eq!(kanz.run(MIGRATE).code, 0);
    let budget = Connection::open(kanz.file("kanz.db")).unwrap();
    budget
        .execute("UPDATE budget SET replaced = 5", [])
        .unwrap();
    drop(budget);
    assert!(cut(&kanz, STATUS, OF_A_COUNT));
    let count = |file: &str, table: &str| {
        number(&kanz.file(file), &format!("SELECT replaced FROM {table}"))
    };
    assert_eq!(count("queue.db", "machine"), 5);
    let queue = Connection::open(kanz.file("queue.db")).unwrap();
    queue
        .execute("UPDATE machine SET replaced = 7, seen = 7", [])
        .unwrap();
    drop(queue);
    assert!(cut(&kanz, STATUS, OF_A_COUNT));
    assert_eq!(count("kanz.db", "budget"), 5);
    nothing_is_lost(&kanz, "after the count");
    assert_eq!(
        (count("queue.db", "machine"), count("kanz.db", "budget")),
        (7, 7)
    );
}

/// The same for one that is cut twice, at any two steps.
#[test]
fn a_restore_that_is_cut_twice_loses_nothing() {
    let pairs: Vec<_> = STEPS
        .iter()
        .filter(|step| !LATER.contains(step))
        .flat_map(|first| STEPS.map(|second| (*first, second)))
        .collect();
    beside(&pairs, |(first, second)| {
        let kanz = of_0_2_0();
        assert!(cut(&kanz, RESTORE, first));
        if !cut(&kanz, MIGRATE, second) {
            // That is a restore that is cut once, as above.
            return;
        }
        nothing_is_lost(&kanz, &format!("cut at \"{first}\", then at \"{second}\""));
    });
}

/// R4: in a data directory with no budget, where the new file is all there is for a moment.
#[test]
fn a_restore_in_an_empty_folder_is_finished_once_it_is_decided() {
    let backups = Kanz::empty();
    let backup = backups.file("elsewhere.db");
    write_0_2_0(&backup);
    let restore: &[&str] = &["backups", "restore", backup.to_str().unwrap()];
    let decided = STEPS
        .iter()
        .position(|step| *step == "the replacement is decided");
    let reached = Mutex::new(BTreeSet::new());
    let all: Vec<_> = STEPS.iter().enumerate().collect();
    beside(&all, |(at, step)| {
        let kanz = Kanz::empty();
        if !cut(&kanz, restore, step) {
            return;
        }
        reached.lock().unwrap().insert(**step);
        let is_decided = Some(*at) >= decided;
        for next in [STATUS, MIGRATE, INIT, restore] {
            let about = format!("cut at \"{step}\", then {}", next.join(" "));
            let kanz = again(&kanz);
            let said = kanz.run(next);
            let is_there = is_decided || next == INIT || next == restore;
            assert_eq!(said.code == 0, is_there, "{about}: {said:?}");
            if !is_there {
                assert!(!kanz.file("kanz.db").exists(), "{about}");
                continue;
            }
            let versions = "SELECT coalesce(max(version), 0) FROM applications";
            let expected = if is_decided || next == restore {
                VERSIONS
            } else {
                0
            };
            let budget = kanz.file("kanz.db");
            assert_eq!(number(&budget, versions), expected, "{about}");
            let apps = "SELECT count(*) FROM connections";
            assert_eq!(number(&kanz.file("queue.db"), apps), 0, "{about}");
            assert_eq!(kanz.ask(&["check"])["fine"], true, "{about}");
            assert!(!kanz.file("kanz.new.db").exists(), "{about}");
        }
    });
    let reached = reached.into_inner().unwrap();
    for step in [
        "kanz.new.db is ready",
        "the replacement is decided",
        "the old file is kept",
    ] {
        assert!(reached.contains(step), "{step}: {reached:?}");
    }
}

/// Killed by the system at any moment, and not only at the steps that have a name.
#[test]
fn a_first_command_that_is_killed_loses_nothing() {
    let moments: Vec<_> = (0..30_u64).collect();
    beside(&moments, |moment| {
        let kanz = of_0_2_0();
        let first = COMMANDS[usize::try_from(*moment).unwrap() % COMMANDS.len()];
        let mut command = kanz.command(first);
        command.stdout(Stdio::null()).stderr(Stdio::null());
        let mut running = command.spawn().unwrap();
        std::thread::sleep(Duration::from_millis(moment * 4));
        let _ = running.kill();
        running.wait().unwrap();
        nothing_is_lost(&kanz, &format!("{first:?} killed after {} ms", moment * 4));
    });
}

const AFTER: &str = "the app that was connected after going back";

/// Updated, then back at 0.2.0 with the budget from before the update, where an app was connected
/// under the number of the assistant and made the last change. The sheet and the desk were revoked
/// meanwhile.
fn gone_back() -> Kanz {
    let kanz = of_0_2_0();
    let said = kanz.run(MIGRATE);
    assert_eq!(said.code, 0, "{said:?}");
    let left_out = "without the connected apps and the admin log";
    assert!(said.out.contains(left_out), "{said:?}");
    assert_eq!(kanz.run(&["tokens", "revoke", "2"]).code, 0);
    assert_eq!(kanz.run(&["devices", "revoke", "1000002"]).code, 0);
    std::fs::copy(kanz.file("kanz.db.version-3"), kanz.file("kanz.db")).unwrap();
    let file = Connection::open(kanz.file("kanz.db")).unwrap();
    file.execute(
        "INSERT INTO connections VALUES (1, 'After', 'token', ?1, 1797400000, NULL, NULL)",
        [token_hash(AFTER)],
    )
    .unwrap();
    file.execute_batch(
        "INSERT INTO admin_log VALUES (1, 1797400000, 'Connected After');
         UPDATE applications SET connection_id = 1 WHERE version = 14;
         UPDATE applications SET connection_id = 1, at = 1797400009 WHERE version = 17;",
    )
    .unwrap();
    kanz
}

/// Whoever was let in is let in, and whoever was revoked stays out.
fn the_same_get_in(kanz: &Kanz, about: &str) {
    let (_serving, url, network) = serve(kanz);
    assert!(lets_in(&url, ASSISTANT), "{about}: the assistant is out");
    assert!(lets_in(&url, AFTER), "{about}: the new app is out");
    assert!(!lets_in(&url, SHEET), "{about}: a revoked app is in");
    common::wait(|| lets_in(&network, &laptop()));
    assert!(
        !lets_in(&network, &desk()),
        "{about}: a revoked device is in"
    );
    assert!(!lets_in(&url, &laptop()), "{about}: a device is in here");
}

fn all_of_both_is_there(kanz: &Kanz, about: &str) {
    the_same_get_in(kanz, about);
    let queue = kanz.file("queue.db");
    let count = |sql: &str| number(&queue, sql);
    assert_eq!(count("SELECT count(*) FROM connections"), 6, "{about}");
    let line = "SELECT count(*) FROM admin_log WHERE did = 'Connected After'";
    assert_eq!(count(line), 1, "{about}");
    let after = count("SELECT id FROM connections WHERE name = 'After'");
    assert_eq!(after, 4, "{about}: it is no number of a device");
    let by = |version: i64| {
        let sql = format!("SELECT connection_id FROM applications WHERE version = {version}");
        number(&kanz.file("kanz.db"), &sql)
    };
    assert_eq!((by(14), by(17)), (1, after), "{about}");
    assert_eq!(kanz.ask(&["check"])["fine"], true, "{about}");
}

/// R3: going back to 0.2.0 and updating again, cut at every step.
#[test]
fn updating_again_after_going_back_loses_nothing() {
    let start = gone_back();
    let reached = Mutex::new(BTreeSet::new());
    let steps = [NUMBERS, APPS, STEPS[4], STEPS[5]];
    let firsts: Vec<_> = COMMANDS
        .iter()
        .flat_map(|first| steps.map(|step| (*first, step)))
        .collect();
    beside(&firsts, |(first, step)| {
        let kanz = again(&start);
        if !cut(&kanz, first, step) {
            return;
        }
        reached.lock().unwrap().insert((first.join(" "), *step));
        for next in [MIGRATE, SERVE] {
            let about = format!("{first:?} cut at \"{step}\", then {next:?}");
            let kanz = again(&kanz);
            if next != SERVE {
                let said = kanz.run(next);
                assert_eq!(said.code, 0, "{about}: {said:?}");
            }
            all_of_both_is_there(&kanz, &about);
        }
    });
    assert_eq!(reached.into_inner().unwrap().len(), firsts.len());
}

/// R3: whichever file someone goes back to. The backup that 0.2.0 made still lets in the sheet and
/// the desk, which were revoked after it.
#[test]
fn whoever_was_revoked_stays_out_of_every_file_that_comes_back() {
    let kanz = gone_back();
    assert_eq!(kanz.run(MIGRATE).code, 0);
    let backup = kanz.file("backups/kanz-2026-12-14.db");
    let lets_in = "SELECT count(*) FROM connections WHERE revoked IS NULL";
    assert_eq!(number(&backup, lets_in), 4);
    std::fs::copy(&backup, kanz.file("kanz.db")).unwrap();
    assert_eq!(kanz.run(MIGRATE).code, 0);
    the_same_get_in(&kanz, "back to the backup of 0.2.0");
    let restored = kanz.run(RESTORE);
    assert_eq!(restored.code, 0, "{restored:?}");
    the_same_get_in(&kanz, "with the backup restored");
}

/// A library that is loaded before the C library, and has the disk fail.
fn faults() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let library = folder.path().join("faults.so");
    // SQLite is built with the same compiler, so it is there.
    let built = std::process::Command::new("cc")
        .args(["-shared", "-fPIC", "-O1", "-o"])
        .arg(&library)
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files/faults.c"))
        .arg("-ldl")
        .status();
    assert!(built.unwrap().success());
    (folder, library)
}

fn run_with(kanz: &Kanz, args: &[&str], library: &Path, fault: &str, at: u32) -> Said {
    let mut command = kanz.command(args);
    command
        .env("LD_PRELOAD", library)
        .env("KANZ_FAULT_DIR", kanz.data().canonicalize().unwrap())
        .env(fault, at.to_string());
    command.output().unwrap().into()
}

/// A read that fails says nothing about what is in the file.
#[test]
fn a_read_that_fails_loses_no_app() {
    let (_folder, library) = faults();
    let back = gone_back();
    let failed = Mutex::new(0);
    let all: Vec<u32> = (1..=16).collect();
    beside(&all, |at| {
        let kanz = of_0_2_0();
        let said = run_with(&kanz, RESTORE, &library, "KANZ_FAULT_READ", *at);
        let about = format!("read {at} failed");
        if said.code != 0 {
            *failed.lock().unwrap() += 1;
            let again = kanz.run(RESTORE);
            assert_eq!(again.code, 0, "{about}: {again:?}");
        }
        nothing_is_lost(&kanz, &about);

        let kanz = again(&back);
        if run_with(&kanz, MIGRATE, &library, "KANZ_FAULT_READ", *at).code != 0 {
            assert_eq!(kanz.run(MIGRATE).code, 0, "{about}");
        }
        all_of_both_is_there(&kanz, &about);
    });
    assert!(failed.into_inner().unwrap() >= 6, "the reads did not fail");
}

/// R4: a restore that says it failed did not happen, or says that it will.
#[test]
fn a_restore_on_a_full_disk_says_what_becomes_of_it() {
    let (_folder, library) = faults();
    let works = |at: u32| run_with(&of_0_2_0(), RESTORE, &library, "KANZ_FAULT_FULL", at).code == 0;
    // How many writes it takes. The decision is among the last ones.
    let (mut fails, mut enough) = (1, 4096);
    assert!(!works(fails) && works(enough));
    while enough - fails > 1 {
        let middle = fails.midpoint(enough);
        *(if works(middle) {
            &mut enough
        } else {
            &mut fails
        }) = middle;
    }
    let ends = Mutex::new(BTreeMap::new());
    let last = enough.saturating_sub(30)..enough + 2;
    let all: Vec<u32> = (1..enough).step_by(12).chain(last).collect();
    beside(&all, |at| {
        let kanz = of_0_2_0();
        let said = run_with(&kanz, RESTORE, &library, "KANZ_FAULT_FULL", *at);
        let about = format!("full from write {at}: {said:?}");
        let is_decided = said.err.contains("That is decided");
        let next = kanz.run(STATUS);
        assert_eq!(next.code, 0, "{about}: {next:?}");
        let count = number(&kanz.file("queue.db"), "SELECT replaced FROM machine");
        let happened = said.code == 0 || is_decided;
        assert_eq!(count, i64::from(happened), "{about}");
        nothing_is_lost(&kanz, &about);
        *ends
            .lock()
            .unwrap()
            .entry((said.code == 0, is_decided))
            .or_insert(0) += 1;
    });
    let ends = ends.into_inner().unwrap();
    assert!(ends.contains_key(&(false, false)), "{ends:?}");
    assert!(ends.contains_key(&(false, true)), "{ends:?}");
    println!("done or not, decided or not: {ends:?}");
}
