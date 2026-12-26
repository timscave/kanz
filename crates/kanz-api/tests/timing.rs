//! Holds the server to the time budgets of `docs/plan.md`, as a client sees them: over HTTP, on five
//! years and 30 000 transactions.

mod common;
#[path = "follow/pc.rs"]
#[allow(dead_code)]
mod pc;

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use common::Server;
use jiff::tz::TimeZone;
use kanz_commands::{ALL, Clock, Commands, Limits, sample};
use kanz_ops::Method;
use kanz_relay::{Does, Rule};
use pc::{Pc, until};
use serde_json::{Value, json};

const READ: Duration = Duration::from_millis(5);
const WRITE: Duration = Duration::from_millis(10);
const REPORT: Duration = Duration::from_millis(50);
const OPEN: Duration = Duration::from_millis(250);
const SWAP: Duration = Duration::from_millis(50);
/// Of the 100 ms from the key press to the confirmed result. The page has the rest, to draw it.
const ON_A_COPY: Duration = Duration::from_millis(80);
/// For the first change without the main server, which has `offline.db` made.
const ALONE: Duration = Duration::from_millis(300);
/// From the start of the server to the budget with what waits in it: the file is opened, and `offline.db` made.
const STARTED_ALONE: Duration = Duration::from_millis(600);
/// How much later each part of an answer comes over a network at home.
const NETWORK: Duration = Duration::from_millis(3);
const LOG: &str = "/v1/copy/log";

struct Large {
    _folder: tempfile::TempDir,
    budget: PathBuf,
    /// The moment of its last change.
    now: i64,
}

/// Five years, made once for all the tests here.
static LARGE: LazyLock<Large> = LazyLock::new(|| {
    let folder = tempfile::tempdir().unwrap();
    let budget = folder.path().join("kanz.db");
    let made = sample::seed_large(&budget, TimeZone::UTC).unwrap();
    let now = made.clock().now().at;
    Large {
        _folder: folder,
        budget,
        now,
    }
});

/// The best median of three tries: a busy machine slows one of them, not all.
fn measured(what: &str, budget: Duration, mut run: impl FnMut()) {
    measured_by(what, budget, || {
        let start = Instant::now();
        run();
        start.elapsed()
    });
}

/// The same, for a run that says itself how long the part took that counts.
fn measured_by(what: &str, budget: Duration, mut run: impl FnMut() -> Duration) {
    // A busy machine gets the loose bound. CI asks for the strict one.
    let strict = std::env::var_os("KANZ_REQUIRE_TIME_BUDGETS").is_some();
    let bound = if strict { budget } else { budget * 5 };
    let mut best = Duration::MAX;
    for _ in 0..3 {
        let mut runs: Vec<_> = (0..9).map(|_| run()).collect();
        runs.sort();
        best = best.min(runs[runs.len() / 2]);
        if best <= bound {
            break;
        }
    }
    println!("{best:>10.2?} of {budget:?}: {what}");
    assert!(best <= bound, "{what} took {best:?}, more than {bound:?}");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "makes 30 000 transactions one by one")]
fn the_server_is_fast_on_five_years() {
    let server = Server::on(|path| {
        kanz_store::copy_file(&LARGE.budget, path).unwrap();
        let at = Clock::fixed(TimeZone::UTC, LARGE.now);
        Commands::open(path, at, Limits::default()).unwrap()
    });
    let path = server.commands.path().to_owned();
    let clock = || Clock::fixed(TimeZone::UTC, server.commands.clock().now().at);
    // On a copy, as a start does: the checked file of the last run.
    let copy = path.with_file_name("copy.db");
    kanz_store::copy_file(&path, &copy).unwrap();
    measured("opening the budget", OPEN, || {
        Commands::open(&copy, clock(), Limits::default()).unwrap();
    });

    let setup = server.get("/v1/setup");
    let loan = setup["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|account| account["kind"] == "loan")
        .map(|account| account["id"].to_string())
        .unwrap();
    let mut reads = vec![
        "/v1/months/2022-03".to_owned(),
        "/v1/transactions?text=market".to_owned(),
        "/v1/transactions?limit=100&offset=9000".to_owned(),
    ];
    for one in ALL.iter().filter(|one| !one.writes()) {
        let path = one.definition.path;
        if path.starts_with("/reports/") {
            continue;
        }
        let path = path
            .replace("{month}", "current")
            .replace("{category}", "Food, every day")
            .replace(' ', "%20")
            .replace("{loan}", &loan)
            .replace("{change}", "20000");
        assert!(!path.contains('{'), "{path}");
        let asks = if path == "/search" {
            "?text=market"
        } else {
            ""
        };
        reads.push(format!("/v1{path}{asks}"));
    }
    for path in &reads {
        measured(path, READ, || {
            server.get(path);
        });
    }
    for path in [
        "/v1/reports/spending?months=6",
        "/v1/reports/income?months=6",
    ] {
        measured(path, REPORT, || {
            server.get(path);
        });
    }
    // What a window waits for once, when it opens.
    measured("/v1/snapshot", REPORT, || {
        server.get("/v1/snapshot");
    });

    let assign = json!({"category": "Food, every day", "add": 1});
    let add = json!({"amount": 12, "title": "Market North", "account": "Cash",
        "category": "Food, every day"});
    let writes: [(&str, &str, &Value); 4] = [
        ("POST", "/v1/assign", &assign),
        ("POST", "/v1/transactions", &add),
        ("POST", "/v1/undo", &json!({})),
        ("POST", "/v1/redo", &json!({})),
    ];
    for (method, path, body) in writes {
        assert_ne!(method, Method::Get.word());
        measured(&format!("{method} {path}"), WRITE, || {
            server.send(method, path, body);
        });
    }

    // Last, since it leaves another file. Between two copies, each with a write that is still in
    // SQLite's log, and with a client that follows.
    let other = path.with_file_name("other.db");
    kanz_store::copy_file(&path, &other).unwrap();
    let mut files = [&copy, &other].into_iter().cycle();
    measured_by("changing to another file", SWAP, || {
        let next = Commands::open(files.next().unwrap(), clock(), Limits::default()).unwrap();
        server.send("POST", "/v1/assign", &assign);
        let events = server.follow(None);
        let start = Instant::now();
        server.swap(Arc::new(next)).unwrap();
        let took = start.elapsed();
        assert_eq!(events.last().unwrap().name, "restart");
        took
    });
}

/// A write on a copy goes to the main server and comes back with the log before it is answered, and it is
/// on the disk of both by then.
#[test]
#[cfg_attr(debug_assertions, ignore = "makes 30 000 transactions one by one")]
fn a_write_on_a_copy_is_confirmed_at_once() {
    let folder = tempfile::tempdir().unwrap();
    kanz_store::copy_file(&LARGE.budget, &folder.path().join("kanz.db")).unwrap();
    let (main, copy) = (Pc::on(folder), Pc::empty());
    let relay = copy.follow(&main);
    // A rule is for connections that are opened later, and the log is what a write waits for.
    let logs = || {
        let all = relay.passed();
        all.iter().filter(|one| one.line.contains(LOG)).count()
    };
    let before = logs();
    relay.set([Rule::always("", Does::Waits(NETWORK))]);
    relay.cut();
    until("the log is open again", || logs() > before);
    until("it is connected", || copy.state() == "connected");
    let version = copy.version();
    let mut writes = 0;
    measured("a write on a copy", ON_A_COPY, || {
        let assign = json!({"category": "Food, every day", "add": 1});
        let start = Instant::now();
        let (status, answer) = copy.ask("POST", "/v1/assign", &assign);
        assert!(start.elapsed() > NETWORK, "it did not come by the network");
        assert_eq!(status, 200, "{answer}");
        writes += 1;
        assert_eq!(answer["version"], version + writes, "{answer}");
    });
    assert_eq!(main.version(), version + writes);
}

/// The main server is away. The first change has the whole budget copied and waits for that, and the next ones
/// are as fast as on a main server. Nobody waits for a try to reach it, also at a start.
#[test]
#[cfg_attr(debug_assertions, ignore = "makes 30 000 transactions one by one")]
fn a_copy_without_its_main_server_is_fast() {
    let folder = tempfile::tempdir().unwrap();
    kanz_store::copy_file(&LARGE.budget, &folder.path().join("kanz.db")).unwrap();
    let (main, mut copy) = (Pc::on(folder), Pc::empty());
    let relay = copy.follow(&main);
    let food = "Food, every day";
    let queue = |copy: &Pc, path: &str, body: &Value| {
        let start = Instant::now();
        let (status, answer) = copy.ask("POST", path, body);
        let took = start.elapsed();
        assert_eq!((status, &answer["queued"]), (200, &json!(true)), "{answer}");
        took
    };
    let assign = json!({"category": food, "add": 1});
    measured_by("the first change without the main server", ALONE, || {
        relay.open();
        copy.sync_now();
        until("nothing waits", || copy.state() == "connected");
        copy.stop();
        relay.close();
        copy.start();
        until("it is offline", || copy.state() == "offline");
        assert!(!copy.file("offline.db").exists());
        queue(&copy, "/v1/assign", &assign)
    });

    let add = json!({"amount": 12, "title": "Market North", "account": "Cash", "category": food});
    for (path, body) in [
        ("/v1/assign", &assign),
        ("/v1/transactions", &add),
        ("/v1/undo", &json!({})),
        ("/v1/redo", &json!({})),
    ] {
        let what = format!("POST {path}, without the main server");
        measured_by(&what, WRITE, || queue(&copy, path, body));
    }
    for path in ["/v1/months/current", "/v1/transactions?text=market"] {
        let what = format!("{path}, without the main server");
        measured(&what, READ, || {
            copy.get(path);
        });
    }

    // It is there and says nothing, so the first try lasts three seconds.
    relay.open();
    relay.hold();
    let waits = copy.sync()["queued"].clone();
    measured_by(
        "the first page at a start, without the main server",
        STARTED_ALONE,
        || {
            copy.stop();
            let start = Instant::now();
            copy.start();
            copy.get("/v1/snapshot");
            start.elapsed()
        },
    );
    assert_eq!(copy.sync()["queued"], waits);
}

/// What lets a test break a rule or listen to each step is in a debug build only. If a release had it,
/// both names would stand for two things, and this would not compile.
#[cfg(not(debug_assertions))]
#[test]
fn a_release_leaves_no_rule_out() {
    mod here {
        pub fn leave_out() {}
        pub fn is_left_out() {}
        pub fn at_each_step() {}
    }
    #[allow(unused_imports)]
    use {here::*, kanz_store::*};
    leave_out();
    is_left_out();
    at_each_step();
}
