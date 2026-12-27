//! What a connection asked before it was revoked and what still waits: none of it is written once
//! the revocation is answered.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use jiff::tz::TimeZone;
use kanz_commands::admin::admin;
use kanz_commands::{Caller, Commands, Door, Who, sample, token_hash};
use kanz_core::Id;
use kanz_ops::{Code, Problem};
use serde_json::{Value, json};

/// How many ask at once.
const WAITING: usize = 60;

fn ask(commands: &Commands, name: &str, input: Value, who: Who) -> Result<Value, Problem> {
    (admin(name).unwrap().run)(input, commands, who)
}

/// The lines of the admin log, the newest first.
fn logged(commands: &Commands) -> Vec<String> {
    let log = ask(commands, "get_admin_log", json!({}), Who::Owner).unwrap();
    let entries = log["entries"].as_array().unwrap().iter();
    entries
        .map(|entry| entry["did"].as_str().unwrap().to_owned())
        .collect()
}

/// Everything that a connection of this kind can have written, one after the other.
fn asks_for(commands: &Commands, caller: Caller, number: usize) -> Result<Value, Problem> {
    let write = |name, input| commands.call(name, input, caller);
    let assistants = |name, input| ask(commands, name, input, caller.who);
    let is_assistant = matches!(caller.who, Who::Assistant(_));
    match number {
        0 if is_assistant => assistants("add_connection", json!({"name": "Mine"})),
        1 if is_assistant => assistants("check_books", json!({})),
        2 if is_assistant => assistants("export_budget", json!({})),
        3 if is_assistant => assistants("revoke_connection", json!({"connection": 1})),
        4 => write("undo", json!({})),
        5 => write("redo", json!({})),
        _ => write("assign", json!({"category": "Fuel", "add": 1})),
    }
}

fn connection(commands: &Commands, kind: &str) -> (Id, Caller) {
    let id = commands.connect("Gone", kind).unwrap().id;
    let (door, who) = match kind {
        "device" => (Door::Api, Who::Device(id)),
        "mcp" => (Door::Mcp, Who::Assistant(id)),
        _ => (Door::Api, Who::Script(id)),
    };
    (id, Caller { door, who })
}

/// What the owner finds once the revocation is answered.
fn revoke(commands: &Commands, id: Id, caller: Caller) -> (u64, Vec<String>) {
    let (name, input) = match caller.who {
        Who::Device(_) => ("revoke_device", json!({"device": id})),
        _ => ("revoke_connection", json!({"connection": id})),
    };
    ask(commands, name, input, Who::Owner).unwrap();
    (commands.budget().version, logged(commands))
}

/// Has them ask all at once, and the owner revoke the one who asks. How many were refused for it.
/// `is_busy` has all of them come to the budget while a long write has it.
fn round(commands: &Commands, kind: &str, is_busy: bool) -> usize {
    let (id, caller) = connection(commands, kind);
    let refused = AtomicUsize::new(0);
    let found = thread::scope(|scope| {
        let busy = is_busy.then(|| commands.store());
        let pause = || thread::sleep(Duration::from_millis(if is_busy { 100 } else { 1 }));
        for number in 0..WAITING {
            let refused = &refused;
            scope.spawn(move || match asks_for(commands, caller, number) {
                Err(problem) if problem.code == Code::Unauthorized => {
                    refused.fetch_add(1, Ordering::Relaxed);
                }
                // Such as nothing that is left to redo.
                Err(problem) => assert_ne!(problem.code, Code::Internal, "{problem}"),
                Ok(_) => {}
            });
        }
        pause();
        let answered = scope.spawn(|| revoke(commands, id, caller));
        pause();
        // The write that runs may be one of theirs, so it is waited for.
        assert!(!(is_busy && answered.is_finished()));
        drop(busy);
        answered.join().unwrap()
    });
    // All of them have ended by now.
    assert_eq!((commands.budget().version, logged(commands)), found);
    refused.into_inner()
}

#[test]
fn nothing_that_waits_is_written_once_its_sender_is_revoked() {
    let folder = tempfile::tempdir().unwrap();
    let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
    // The one an assistant asks to be revoked, which is no device.
    commands.connect("First", "token").unwrap();
    for kind in ["device", "token", "mcp", "another"] {
        let before = commands.budget().version;
        // Four of them are no write of the budget when an assistant asks.
        let late = round(&commands, kind, true);
        assert!(late >= WAITING - 4, "{late} of a {kind}");
        assert_eq!(commands.budget().version, before, "{kind}");
        round(&commands, kind, false);
    }
    assert_eq!(commands.check().unwrap(), Vec::<String>::new());
    // An export that the log does not have is no export.
    let exports = std::fs::read_dir(folder.path().join("exports"));
    let exports = exports.map_or(0, Iterator::count);
    let written = logged(&commands)
        .iter()
        .filter(|did| did.starts_with("Exported"))
        .count();
    assert_eq!(exports, written);
}

#[test]
fn whoever_was_revoked_is_refused_at_every_write() {
    let folder = tempfile::tempdir().unwrap();
    let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
    let keyed = json!({"category": "Fuel", "add": 1, "idempotency_key": "once"});
    let (id, caller) = connection(&commands, "mcp");
    commands.call("assign", keyed.clone(), caller).unwrap();
    let before = revoke(&commands, id, caller);
    for number in 0..8 {
        let refused = asks_for(&commands, caller, number).unwrap_err();
        assert_eq!(refused.code, Code::Unauthorized, "{number}: {refused}");
    }
    // Neither the first answer again nor what would be done.
    let dry = json!({"category": "Fuel", "add": 1, "dry_run": true});
    for input in [keyed, dry] {
        let refused = commands.call("assign", input, caller).unwrap_err();
        assert_eq!(refused.code, Code::Unauthorized);
    }
    // And not that it was made for another history.
    for (name, input) in [
        ("assign", json!({"category": "Fuel", "add": 1})),
        ("undo", json!({})),
    ] {
        let refused = commands.call_for("another", name, input, caller);
        assert_eq!(refused.unwrap_err().code, Code::Unauthorized, "{name}");
    }
    let refused = ask(&commands, "make_backup", json!({}), caller.who).unwrap_err();
    assert_eq!(refused.code, Code::Unauthorized);
    let backups = std::fs::read_dir(folder.path().join("backups"));
    assert_eq!(backups.map_or(0, Iterator::count), 0);
    // An export would stay when Kanz ends between the file and the log, so it is not even begun.
    assert!(!folder.path().join("exports").exists());
    assert_eq!((commands.budget().version, logged(&commands)), before);
}

/// Another program can lock `queue.db`, and a script that asks then waits for it. The owner's writes do
/// not go by that file.
#[test]
fn the_owner_writes_while_the_file_of_the_machine_is_busy() {
    let folder = tempfile::tempdir().unwrap();
    let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
    let script = commands.connect("Script", "token").unwrap();
    let locks = rusqlite::Connection::open(folder.path().join("queue.db")).unwrap();
    locks.execute_batch("BEGIN IMMEDIATE").unwrap();
    thread::scope(|scope| {
        let asks = scope.spawn(|| commands.connected(&token_hash(&script.token), |_| true));
        thread::sleep(Duration::from_millis(200));
        assert!(!asks.is_finished());
        let (done, is_done) = std::sync::mpsc::channel();
        let commands = &commands;
        scope.spawn(move || {
            let owner = Caller {
                door: Door::App,
                who: Who::Owner,
            };
            for number in 4..8 {
                asks_for(commands, owner, number).unwrap();
            }
            done.send(()).unwrap();
        });
        let written = is_done.recv_timeout(Duration::from_secs(2));
        assert!(!asks.is_finished(), "nothing held it up");
        locks.execute_batch("ROLLBACK").unwrap();
        written.unwrap();
        assert_eq!(asks.join().unwrap().unwrap(), Some(Who::Script(script.id)));
    });
}

/// R3: the apps are those of the machine, whichever budget is open. What a budget knew when it was
/// opened says nothing of who was revoked since.
#[test]
fn a_budget_that_was_opened_before_asks_the_machine() {
    let folder = tempfile::tempdir().unwrap();
    let open = |name| sample::seed(&folder.path().join(name), TimeZone::UTC).unwrap();
    let (first, next) = (open("kanz.db"), open("next.db"));
    first.connect("First", "token").unwrap();
    for kind in ["device", "token", "mcp"] {
        let (id, caller) = connection(&first, kind);
        for number in 4..8 {
            asks_for(&next, caller, number).unwrap();
        }
        revoke(&first, id, caller);
        let before = (next.budget().version, logged(&next));
        for number in 0..8 {
            let refused = asks_for(&next, caller, number).unwrap_err();
            assert_eq!(refused.code, Code::Unauthorized, "{number} of a {kind}");
        }
        assert_eq!((next.budget().version, logged(&next)), before, "{kind}");
    }
}

/// A budget has the devices in memory for those who are not let in. It reads them again before it is
/// served.
#[test]
fn a_budget_that_was_opened_before_reads_the_devices_again() {
    let folder = tempfile::tempdir().unwrap();
    let open = |name| sample::seed(&folder.path().join(name), TimeZone::UTC).unwrap();
    let first = open("kanz.db");
    let add = |name, hash: &str| first.add_device(name, hash).unwrap().device;
    let hashes = ["1", "2", "3"].map(|digit| digit.repeat(64));
    add("Before", &hashes[0]);
    let lost = add("Lost", &hashes[1]);
    let next = open("next.db");
    add("Later", &hashes[2]);
    ask(&first, "revoke_device", json!({"device": lost}), Who::Owner).unwrap();
    next.read_machine().unwrap();
    for commands in [&first, &next, &open("last.db")] {
        let known = hashes
            .each_ref()
            .map(|hash| commands.device(hash).is_some());
        assert_eq!(known, [true, false, true]);
    }
}

#[test]
fn every_revocation_is_told_whatever_its_kind() {
    let folder = tempfile::tempdir().unwrap();
    let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    commands.when_revoked(move |id| tell.send(id).unwrap());
    let connect = |kind| commands.connect(kind, kind).unwrap().id;
    let (script, assistant, device) = (connect("token"), connect("mcp"), connect("device"));
    let owner = |name, input| ask(&commands, name, input, Who::Owner);
    owner("revoke_connection", json!({"connection": script})).unwrap();
    owner("revoke_connection", json!({"connection": script})).unwrap_err();
    owner("revoke_device", json!({"device": device})).unwrap();
    // The one that is connected takes the place of the one before.
    owner("connect_assistant", json!({})).unwrap();
    assert_eq!(
        told.try_iter().collect::<Vec<_>>(),
        [script, device, assistant]
    );
}

/// The note of when a token was last used is no reason to refuse a read: the disk may be full.
#[test]
fn somebody_whose_visit_cannot_be_noted_is_let_in() {
    let folder = tempfile::tempdir().unwrap();
    let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
    let hash = token_hash("laptop");
    let device = Who::Device(commands.add_device("Laptop", &hash).unwrap().device);
    let queue = rusqlite::Connection::open(folder.path().join("queue.db")).unwrap();
    let full = "CREATE TRIGGER full BEFORE UPDATE OF last_used ON connections
                BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END";
    queue.execute_batch(full).unwrap();
    assert_eq!(commands.connected(&hash, |_| true).unwrap(), Some(device));
    queue.execute_batch("DROP TRIGGER full").unwrap();
    assert_eq!(commands.connected(&hash, |_| true).unwrap(), Some(device));
    let noted = "SELECT last_used IS NOT NULL FROM connections";
    assert!(
        queue
            .query_row(noted, [], |row| row.get::<_, bool>(0))
            .unwrap()
    );
}
