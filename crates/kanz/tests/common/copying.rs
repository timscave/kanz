//! A main server for a copy, and programs that end at a step.

use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::Mutex;

use kanz_relay::Relay;
use kanz_store::open_reader;
use serde_json::{Value, json};

use super::{Kanz, Said, Serving, ask_to_stop, ended, port, wait};

/// The main server, for as long as the test.
pub struct Main {
    pub kanz: Kanz,
    pub serving: Option<Serving>,
    /// What `kanz devices add` made.
    pub file: PathBuf,
}

impl Main {
    pub fn new() -> Self {
        let kanz = Kanz::with_the_sample();
        let port = port().to_string();
        let on = ["--host", "127.0.0.1", "--allow-remote", "--port", &port];
        let serving = kanz.serve_with(&on);
        let added = kanz.ask(&["devices", "add", "Laptop", "--to", "laptop.kanz"]);
        assert_eq!(added["address_open"], true, "{added}");
        Self {
            file: PathBuf::from(added["file"].as_str().unwrap()),
            kanz,
            serving: Some(serving),
        }
    }

    pub fn stop(&mut self) {
        self.serving = None;
    }

    pub fn file(&self) -> &str {
        self.file.to_str().unwrap()
    }

    /// A network between the main server and a copy, and the file for a copy that goes that way.
    pub fn by_a_relay(&self) -> (Relay, String) {
        let at = self.kanz.address()["network"]["url"].clone();
        let at = at.as_str().unwrap().strip_prefix("http://").unwrap();
        let relay = Relay::start(at.parse().unwrap()).unwrap();
        let mut says: Value = serde_json::from_slice(&std::fs::read(&self.file).unwrap()).unwrap();
        says["address"] = json!(format!("http://{}", relay.address()));
        let file = self.file.with_extension("relay.kanz");
        std::fs::write(&file, says.to_string()).unwrap();
        (relay, file.to_str().unwrap().to_owned())
    }

    pub fn assign(&self) {
        let assign = ["assign", "--category", "Groceries", "--add", "1"];
        self.kanz.ask(&assign);
    }
}

/// A copy of it on a network that can be cut.
pub fn with_a_copy() -> (Main, Kanz, Relay) {
    let main = Main::new();
    let copy = Kanz::empty();
    let (relay, file) = main.by_a_relay();
    copy.ask(&["connect", &file]);
    (main, copy, relay)
}

/// The history as `kanz log` has it.
pub fn history(kanz: &Kanz) -> Value {
    kanz.ask(&["log", "--limit", "10"])["changes"].take()
}

/// How often a change with this key is in the log of a budget, whatever machine made it.
pub fn times(kanz: &Kanz, key: &str) -> i64 {
    let sql = open_reader(&kanz.file("kanz.db")).unwrap();
    let says = "SELECT count(*) FROM applications WHERE idempotency_key LIKE '%/' || ?1";
    sql.query_row(says, [key], |row| row.get(0)).unwrap()
}

/// Runs a command that ends at a step. Answers whether it came to it.
pub fn cut(kanz: &Kanz, args: &[&str], step: &str) -> bool {
    let mut command = kanz.command(args);
    let said: Said = command.env("KANZ_END_AT", step).output().unwrap().into();
    assert!(said.code == 9 || said.code == 0, "{step}: {said:?}");
    said.code == 9
}

/// A server that ends when it comes to a step.
pub fn serve_until(kanz: &Kanz, step: &str) -> Child {
    let mut command = kanz.command(&["serve"]);
    command.env("KANZ_END_AT", step);
    let command = command.stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn().unwrap()
}

/// Whether a server ended at its step before something else was so.
pub fn came_to_it(serving: &mut Child, or: impl Fn() -> bool) -> bool {
    let mut code = None;
    wait(|| {
        code = serving.try_wait().unwrap().map(|status| status.code());
        code.is_some() || or()
    });
    if code.is_none() {
        ask_to_stop(&serving.id().to_string());
        // It may come to the step before it hears of that.
        code = Some(ended(serving).code());
        assert!(matches!(code, Some(Some(0 | 9))), "{code:?}");
    }
    code == Some(Some(9))
}

pub fn beside<T: Sync>(all: &[T], run: impl Fn(&T) + Sync) {
    let next = Mutex::new(all.iter());
    std::thread::scope(|scope| {
        for _ in 0..4 {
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
