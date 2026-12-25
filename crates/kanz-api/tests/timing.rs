//! Holds the server to the time budgets of `docs/plan.md`, as a client sees them: over HTTP, on five
//! years and 30 000 transactions.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::Server;
use jiff::tz::TimeZone;
use kanz_commands::{ALL, Clock, Commands, Limits, sample};
use kanz_ops::Method;
use serde_json::{Value, json};

const READ: Duration = Duration::from_millis(5);
const WRITE: Duration = Duration::from_millis(10);
const REPORT: Duration = Duration::from_millis(50);
const OPEN: Duration = Duration::from_millis(250);
const SWAP: Duration = Duration::from_millis(50);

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
    let server = Server::on(|path| sample::seed_large(path, TimeZone::UTC).unwrap());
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
