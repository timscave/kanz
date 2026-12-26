//! Two computers with two versions of Kanz, and a change that waits while both are updated (R9, R36 and
//! R38 in `docs/architecture/sync.md`).
//!
//! `KANZ_OLDER` is the program of the older version. `scripts/between-versions.sh` builds it and runs
//! this. Without it both are this one, and then the test says that a change waits for a new start of
//! each.

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use common::{Kanz, Said, Serving, again, port, wait};
use kanz_commands::DATA_FORMAT;
use kanz_relay::{Does, Relay, Rule};
use kanz_store::open_reader;
use serde_json::{Value, json};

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
        self.kanz.program = Kanz::empty().program.clone();
        self.serve();
    }

    fn sync(&self) -> Value {
        self.kanz.ask(&["sync", "now"])
    }

    fn count(&self, file: &str, says: &str) -> i64 {
        let sql = open_reader(&self.kanz.file(file)).unwrap();
        sql.query_row(says, [], |row| row.get(0)).unwrap()
    }

    /// How many changes of the queue are in a state.
    fn rows(&self, state: &str) -> i64 {
        let says = "SELECT count(*) FROM queue WHERE state = '";
        self.count("queue.db", &format!("{says}{state}'"))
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
    std::env::var_os("KANZ_OLDER").map_or_else(|| Kanz::empty().program.clone(), PathBuf::from)
}

fn assign(key: &str) -> Vec<&str> {
    ASSIGN.with_key(key)
}

/// A change that waits.
struct Change {
    route: &'static str,
    command: &'static [&'static str],
    /// What it does, as History says it.
    did: &'static str,
}

impl Change {
    fn with_key<'a>(&self, key: &'a str) -> Vec<&'a str> {
        [self.command, &["--idempotency-key", key]].concat()
    }
}

const ASSIGN: Change = Change {
    route: "/v1/assign",
    command: &["assign", "--category", "Groceries", "--add", "5"],
    did: "Assigned 5.00 to Groceries",
};

/// The newest step of `STEPS` in `crates/kanz-commands/src/formats.rs` has to change the input of this
/// one: whoever adds a step chooses it, in the words of the version before.
const CONVERTED: Change = Change {
    route: "/v1/transactions",
    command: &[
        "add-transaction",
        "--account",
        "Cash",
        "--amount",
        "48",
        "--title",
        "Marjane",
        "--category",
        "Groceries",
    ],
    did: "Added −48.00 for Marjane in Groceries",
};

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
fn waits(main: &Pc, copy: &Pc, relay: &Relay, change: &Change, arrives: bool) {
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
        relay.set([Rule::always(change.route, Does::Loses)]);
    }
    is_cut_off(copy, relay, &change.with_key("waits"), || {
        !arrives || main.has("waits") == 1
    });
    assert_eq!(main.has("waits"), i64::from(arrives));
}

/// The network goes while a change is on its way.
fn is_cut_off(copy: &Pc, relay: &Relay, args: &[&str], is_there: impl Fn() -> bool) {
    let mut command = copy.kanz.command(args);
    let said = command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let said = said.spawn().unwrap();
    wait(|| copy.rows("sent") == 1 && is_there());
    relay.close();
    relay.set([]);
    let said: Said = said.wait_with_output().unwrap().into();
    assert_eq!(said.code, 0, "{said:?}");
    assert!(said.out.starts_with("Queued"), "{said:?}");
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
fn is_saved_once(main: &Pc, copy: &Pc, change: &Change) {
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
    // It is what was asked for, in the words of either version.
    let history = main.history();
    let mut all = history.as_array().unwrap().iter();
    assert!(all.any(|one| one["did"] == change.did), "{history}");
    if change.route == ASSIGN.route {
        // Its caller asks again. The other one is asked for in other words by now.
        let answer = copy.kanz.ask(&assign("waits"));
        assert_eq!(answer["did"], change.did, "{answer}");
    }
    copy.kanz.ask(&assign("later"));
    assert_eq!((main.has("waits"), main.has("later")), (1, 1));
    assert_eq!(copy.history(), main.history());
    for pc in [main, copy] {
        assert_eq!(pc.kanz.ask(&["check"])["fine"], true);
    }
}

fn copy_first(change: &Change, arrives: bool) {
    let (mut main, mut copy, relay) = two();
    waits(&main, &copy, &relay, change, arrives);
    copy.update();
    relay.open();
    while_one_is_older(&main, &copy, i64::from(arrives), "on the main server");
    main.update();
    is_saved_once(&main, &copy, change);
}

fn main_first(change: &Change, arrives: bool) {
    let (mut main, mut copy, relay) = two();
    waits(&main, &copy, &relay, change, arrives);
    main.update();
    relay.open();
    while_one_is_older(&main, &copy, i64::from(arrives), "on this computer");
    copy.update();
    is_saved_once(&main, &copy, change);
}

fn each_kind(run: fn(&Change, bool)) {
    thread::scope(|scope| {
        for change in [&ASSIGN, &CONVERTED] {
            scope.spawn(move || run(change, false));
        }
    });
}

#[test]
fn a_change_waits_while_the_copy_is_updated_first() {
    each_kind(copy_first);
}

#[test]
fn a_change_waits_while_the_main_server_is_updated_first() {
    each_kind(main_first);
}

/// R17: it was saved, and nobody knows on the copy.
#[test]
fn a_change_whose_answer_was_lost_is_not_made_again_after_an_update() {
    thread::scope(|scope| {
        scope.spawn(|| copy_first(&ASSIGN, true));
        scope.spawn(|| main_first(&ASSIGN, true));
    });
}

/// R30: what the older version set aside is in the list of this one, with the reason that it had. It can be kept
/// once nothing is in its way.
#[test]
fn what_an_older_version_set_aside_can_be_kept() {
    let (mut main, mut copy, relay) = two();
    let found = ["find-transactions", "--text", "Taxi", "--limit", "1"];
    let taxi = main.kanz.ask(&found)["transactions"][0]["id"].to_string();
    relay.set([Rule::always(
        &format!("/v1/transactions/{taxi}"),
        Does::Loses,
    )]);
    let edit = ["edit-transaction", &taxi, "--amount", "48"];
    is_cut_off(&copy, &relay, &edit, || true);
    main.kanz.ask(&["delete-transaction", &taxi]);
    relay.open();
    wait(|| copy.sync()["state"] == "connected" && copy.rows("conflict") == 1);

    main.update();
    copy.update();
    assert_eq!(copy.sync()["conflicts"], 1);
    let list = || copy.kanz.ask(&["conflicts", "list"])["conflicts"][0].take();
    let one = list();
    assert_eq!(
        (&one["why"], &one["message"], &one["choices"]),
        (
            &json!("refused"),
            &json!("This transaction is deleted."),
            &json!(["theirs"])
        )
    );
    main.kanz.ask(&["restore-transaction", &taxi]);
    wait(|| copy.history() == main.history());
    assert_eq!(list()["choices"], json!(["mine", "theirs"]));
    let number = one["conflict"].to_string();
    let settled = (copy.kanz).ask(&["conflicts", "settle", &number, "--keep", "mine"]);
    assert_eq!(
        settled["did"],
        "Changed −48.00 for Taxi in Outings, it was −50.00"
    );
    assert_eq!((copy.rows("conflict"), copy.rows("saved")), (0, 1));
    assert_eq!(copy.history(), main.history());
}

const STEPS: [&str; 3] = [
    "the queue is copied",
    "the copy of the queue has no token",
    "the queue is kept",
];

/// The files in a folder and the ones below that have a text, but for `queue.db`.
fn with_the_text(folder: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for one in std::fs::read_dir(folder).unwrap() {
        let path = one.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if path.is_dir() {
            found.extend(with_the_text(&path, text));
        } else if !["queue.db", "queue.db-wal"].contains(&name) {
            let bytes = std::fs::read(&path).unwrap();
            let mut parts = bytes.windows(text.len());
            if parts.any(|part| part == text.as_bytes()) {
                found.push(path);
            }
        }
    }
    found
}

/// R3 and R38: an update that ends while the queue is copied or before it is converted. The next start
/// does it, and leaves nothing of what was cut but the copy. When it has nothing to convert, as an older
/// version has not, no token is left either.
#[test]
fn an_update_that_is_cut_is_done_again() {
    let (main, mut copy, relay) = two();
    waits(&main, &copy, &relay, &ASSIGN, false);
    copy.serving = None;
    let format = |kanz: &Kanz, format: i64| {
        let sql = rusqlite::Connection::open(kanz.file("queue.db")).unwrap();
        sql.execute("UPDATE queue SET format = ?1", [format])
            .unwrap();
    };
    // No step leads from there to here.
    format(&copy.kanz, 0);
    for step in STEPS {
        let kanz = again(&copy.kanz);
        let one = |says: &str| {
            let sql = open_reader(&kanz.file("queue.db")).unwrap();
            sql.query_row(says, [], |row| row.get::<_, String>(0))
                .unwrap()
        };
        let state = || one("SELECT state || ' ' || coalesce(why, '') FROM queue");
        let token = one("SELECT main_token FROM machine");
        let mut command = kanz.command(&["sync", "status"]);
        let cut: Said = command.env("KANZ_END_AT", step).output().unwrap().into();
        assert_eq!(cut.code, 9, "{step}: {cut:?}");
        assert_eq!(state(), "sent ", "{step}");
        let copies = || {
            let names = std::fs::read_dir(kanz.data()).unwrap();
            let names = names.map(|one| one.unwrap().file_name().into_string().unwrap());
            names
                .filter(|name| name.contains("queue.db."))
                .collect::<Vec<_>>()
        };
        // The token is in what is left of the first step for certain. SQLite may leave it in the second.
        if step == STEPS[0] {
            assert!(!with_the_text(&kanz.data(), &token).is_empty());
        }
        let is_left = copies().iter().any(|name| name.contains(".making"));
        assert_eq!(is_left, step != "the queue is kept", "{step}");

        let older = again(&kanz);
        format(&older, DATA_FORMAT);
        assert_eq!(older.ask(&["sync", "status"])["queued"], 1, "{step}");
        let left = with_the_text(&older.data(), &token);
        assert_eq!(left, Vec::<PathBuf>::new(), "{step}");

        let sync = kanz.ask(&["sync", "status"]);
        assert_eq!(
            (&sync["queued"], &sync["conflicts"]),
            (&json!(0), &json!(1))
        );
        assert_eq!(state(), "conflict unreadable", "{step}");
        assert_eq!(copies(), ["queue.db.format-0"], "{step}");
        let left = with_the_text(&kanz.data(), &token);
        assert_eq!(left, Vec::<PathBuf>::new(), "{step}");
    }
}
