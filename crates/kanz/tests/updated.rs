//! Two computers with two versions of Kanz, and a change that waits while both are updated (R9, R36 and
//! R38 in `docs/architecture/sync.md`).
//!
//! `KANZ_OLDER` is the program of the older version. `scripts/between-versions.sh` builds it and runs
//! this. Without it both are this one, and then the test says that a change waits for a new start of
//! each.

mod common;

use std::path::PathBuf;
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use common::{Kanz, Said, Serving, again, port, wait};
use kanz_relay::{Does, Relay, Rule};
use kanz_store::open_reader;
use serde_json::{Value, json};

const ASSIGN: &str = "/v1/assign";
const LOG: &str = "/v1/copy/log";

/// A computer whose server runs.
struct Pc {
    kanz: Kanz,
    on: Vec<String>,
    serving: Option<Serving>,
}

impl Pc {
    fn start(kanz: Kanz, on: &[&str]) -> Self {
        let mut pc = Self {
            kanz,
            on: on.iter().map(|&one| one.to_owned()).collect(),
            serving: None,
        };
        pc.serve();
        pc
    }

    fn serve(&mut self) {
        let on: Vec<_> = self.on.iter().map(String::as_str).collect();
        self.serving = Some(self.kanz.serve_with(&on));
    }

    /// Stops it and starts this version on what it left.
    fn update(&mut self) {
        self.serving = None;
        self.kanz.program = Kanz::empty().program;
        self.serve();
    }

    fn sync(&self) -> Value {
        self.kanz.ask(&["sync", "now"])
    }

    fn count(&self, file: &str, says: &str) -> i64 {
        let sql = open_reader(&self.kanz.file(file)).unwrap();
        sql.query_row(says, [], |row| row.get(0)).unwrap()
    }

    fn has(&self, key: &str) -> i64 {
        let says = "SELECT count(*) FROM applications WHERE idempotency_key LIKE '%/";
        self.count("kanz.db", &format!("{says}{key}'"))
    }

    fn history(&self) -> Value {
        self.kanz.ask(&["log", "--limit", "20"])["changes"].take()
    }
}

fn older() -> PathBuf {
    std::env::var_os("KANZ_OLDER").map_or_else(|| Kanz::empty().program, PathBuf::from)
}

fn assign(key: &str) -> [&str; 7] {
    let add = "--add";
    [
        "assign",
        "--category",
        "Groceries",
        add,
        "5",
        "--idempotency-key",
        key,
    ]
}

/// Two computers with the older version, of which one is a copy of the other through a relay.
fn two() -> (Pc, Pc, Relay) {
    let mut kanz = Kanz::empty();
    kanz.program = older();
    kanz.ask(&["seed"]);
    let port = port().to_string();
    let on = ["--host", "127.0.0.1", "--allow-remote", "--port", &port];
    let main = Pc::start(kanz, &on);
    let relay = Relay::start(format!("127.0.0.1:{port}").parse().unwrap()).unwrap();
    let added = main
        .kanz
        .ask(&["devices", "add", "Laptop", "--to", "laptop.kanz"]);
    let file = PathBuf::from(added["file"].as_str().unwrap());
    let mut says: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    says["address"] = json!(format!("http://{}", relay.address()));
    std::fs::write(&file, says.to_string()).unwrap();
    let mut kanz = Kanz::empty();
    kanz.program = older();
    kanz.ask(&["connect", file.to_str().unwrap()]);
    let copy = Pc::start(kanz, &[]);
    assert_eq!(copy.sync()["state"], "connected");
    (main, copy, relay)
}

/// A change of the copy that is on its way when the network goes. With `arrives` the main server has it
/// and the copy does not know.
fn waits(main: &Pc, copy: &Pc, relay: &Relay, arrives: bool) {
    if arrives {
        // The log is late, so that nothing of it is here when the network goes.
        let logs = || {
            let passed = relay.passed();
            passed.iter().filter(|one| one.line.contains(LOG)).count()
        };
        let before = logs();
        relay.set([Rule::always(LOG, Does::Waits(Duration::from_secs(2)))]);
        relay.cut();
        wait(|| logs() > before && copy.sync()["state"] == "connected");
    } else {
        relay.set([Rule::always(ASSIGN, Does::Loses)]);
    }
    let mut command = copy.kanz.command(&assign("waits"));
    let said = command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let said = said.spawn().unwrap();
    wait(|| {
        copy.count(
            "queue.db",
            "SELECT count(*) FROM queue WHERE state = 'sent'",
        ) == 1
    });
    if arrives {
        wait(|| main.has("waits") == 1);
    }
    relay.close();
    relay.set([]);
    let said: Said = said.wait_with_output().unwrap().into();
    assert_eq!(said.code, 0, "{said:?}");
    assert!(said.out.starts_with("Queued"), "{said:?}");
    assert_eq!(main.has("waits"), i64::from(arrives));
}

/// What becomes of the change while the two are of different versions: it is saved, or it waits and the
/// copy says which computer is behind.
fn while_one_is_older(main: &Pc, copy: &Pc, had: i64, behind: &str) {
    let sync = copy.sync();
    if sync["state"] == "connected" {
        assert_eq!(main.has("waits"), 1);
        return;
    }
    let state = [&sync["state"], &sync["reason"]];
    assert_eq!(state, ["needs_attention", "other_format"], "{sync}");
    let next = sync["next"].as_str().unwrap();
    assert!(next.contains(behind), "{sync}");
    assert_eq!(sync["queued"], 1, "{sync}");
    assert_eq!(main.has("waits"), had);
    // The budget is there to look at.
    assert_eq!(copy.kanz.ask(&["check"])["fine"], true);
}

/// Nobody does anything for it but the updates.
fn is_saved_once(main: &Pc, copy: &Pc) {
    let begun = Instant::now();
    let is_saved = || copy.has("waits") == 1;
    while !is_saved() {
        // A copy that needs attention tries every 30 seconds.
        assert!(begun.elapsed() < Duration::from_secs(45), "it never came");
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(main.has("waits"), 1);
    let sync = copy.sync();
    assert_eq!(
        (&sync["state"], &sync["queued"]),
        (&json!("connected"), &json!(0))
    );
    let answer = copy.kanz.ask(&assign("waits"));
    assert_eq!(answer["did"], "Assigned 5.00 to Groceries", "{answer}");
    copy.kanz.ask(&assign("later"));
    assert_eq!((main.has("waits"), main.has("later")), (1, 1));
    assert_eq!(copy.history(), main.history());
    for pc in [main, copy] {
        assert_eq!(pc.kanz.ask(&["check"])["fine"], true);
    }
}

fn copy_first(arrives: bool) {
    let (mut main, mut copy, relay) = two();
    waits(&main, &copy, &relay, arrives);
    copy.update();
    relay.open();
    while_one_is_older(&main, &copy, i64::from(arrives), "on the main server");
    main.update();
    is_saved_once(&main, &copy);
}

fn main_first(arrives: bool) {
    let (mut main, mut copy, relay) = two();
    waits(&main, &copy, &relay, arrives);
    main.update();
    relay.open();
    while_one_is_older(&main, &copy, i64::from(arrives), "on this computer");
    copy.update();
    is_saved_once(&main, &copy);
}

#[test]
fn a_change_waits_while_the_copy_is_updated_first() {
    copy_first(false);
}

#[test]
fn a_change_waits_while_the_main_server_is_updated_first() {
    main_first(false);
}

/// R17: it was saved, and nobody knows on the copy.
#[test]
fn a_change_whose_answer_was_lost_is_not_made_again_after_an_update() {
    thread::scope(|scope| {
        scope.spawn(|| copy_first(true));
        scope.spawn(|| main_first(true));
    });
}

/// R3 and R38: an update that ends while the queue is copied or before it is converted. The next start
/// does it, and leaves nothing of what was cut but the copy.
#[test]
fn an_update_that_is_cut_is_done_again() {
    let (main, mut copy, relay) = two();
    waits(&main, &copy, &relay, false);
    copy.serving = None;
    // No step leads from there to here.
    let sql = rusqlite::Connection::open(copy.kanz.file("queue.db")).unwrap();
    sql.execute("UPDATE queue SET format = 0", []).unwrap();
    drop(sql);
    for step in ["the queue is copied", "the queue is kept"] {
        let kanz = again(&copy.kanz);
        let mut command = kanz.command(&["sync", "status"]);
        let cut: Said = command.env("KANZ_END_AT", step).output().unwrap().into();
        assert_eq!(cut.code, 9, "{step}: {cut:?}");
        let state = || {
            let sql = open_reader(&kanz.file("queue.db")).unwrap();
            let says = "SELECT state || ' ' || coalesce(why, '') FROM queue";
            sql.query_row(says, [], |row| row.get::<_, String>(0))
                .unwrap()
        };
        assert_eq!(state(), "sent ", "{step}");
        let sync = kanz.ask(&["sync", "status"]);
        assert_eq!(
            (&sync["queued"], &sync["conflicts"]),
            (&json!(0), &json!(1))
        );
        assert_eq!(state(), "conflict unreadable", "{step}");
        let names = std::fs::read_dir(kanz.data()).unwrap();
        let names = names.map(|one| one.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.filter(|name| name.contains("queue.db.")).collect();
        names.sort();
        assert_eq!(names, ["queue.db.format-0"], "{step}");
    }
}
