//! Holds the operations to the time budgets of `docs/plan.md`, on five years and 30 000
//! transactions.

use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use kanz_commands::{ALL, Caller, sample};
use serde_json::{Value, json};

const READ: Duration = Duration::from_millis(5);
const WRITE: Duration = Duration::from_millis(10);

/// The best median of three tries: a busy machine slows one of them, not all.
fn measured(what: &str, budget: Duration, mut run: impl FnMut()) {
    // A busy machine gets the loose bound. CI asks for the strict one.
    let strict = std::env::var_os("KANZ_REQUIRE_TIME_BUDGETS").is_some();
    let bound = if strict { budget } else { budget * 5 };
    let mut best = Duration::MAX;
    for _ in 0..3 {
        let mut runs: Vec<_> = (0..9)
            .map(|_| {
                let start = Instant::now();
                run();
                start.elapsed()
            })
            .collect();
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
fn every_operation_is_fast_on_five_years() {
    let folder = tempfile::tempdir().unwrap();
    let start = Instant::now();
    let commands = sample::seed_large(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
    println!("made in {:?}", start.elapsed());
    let call = |name: &str, input: &Value| {
        commands
            .call(name, input.clone(), Caller::OWNER)
            .unwrap_or_else(|problem| panic!("{name} {input}: {problem}"))
    };
    let found = call("find_transactions", &json!({}));
    assert!(
        found["count"].as_u64().unwrap() > 29_000,
        "{}",
        found["count"]
    );

    let food = "Food, every day";
    let reads = [
        ("get_overview", json!({})),
        ("get_month", json!({})),
        ("get_month", json!({"month": "2022-03"})),
        ("get_category", json!({"category": food})),
        ("list_goals", json!({})),
        ("get_loan", json!({"loan": "House loan"})),
        ("spending_report", json!({})),
        ("spending_report", json!({"months": 24})),
        ("income_report", json!({})),
        ("get_settings", json!({})),
        ("get_setup", json!({})),
        ("search", json!({"text": "market"})),
        ("list_titles", json!({})),
        ("list_titles", json!({"text": "market"})),
        ("find_transactions", json!({})),
        (
            "find_transactions",
            json!({"account": "Current account", "offset": 9000}),
        ),
        ("find_transactions", json!({"text": "market"})),
        ("find_transactions", json!({"text": "north: 99"})),
        ("find_transactions", json!({"text": "nothing has this"})),
        ("find_transactions", json!({"category": food})),
        ("list_changes", json!({})),
        ("list_changes", json!({"month": "2024-03"})),
        ("list_changes", json!({"text": "market"})),
        ("list_changes", json!({"text": "nothing has this"})),
        ("get_change", json!({"change": 20_000})),
        ("explain", json!({})),
        ("explain", json!({"category": food})),
    ];
    for one in ALL.iter().filter(|one| !one.writes()) {
        assert!(
            reads.iter().any(|(name, _)| *name == one.name()),
            "{} is not timed",
            one.name()
        );
    }
    for (name, input) in &reads {
        measured(&format!("{name} {input}"), READ, || {
            call(name, input);
        });
    }
    let add = |date: &str| json!({"amount": 12, "title": "Market North", "account": "Cash", "category": food, "date": date});
    for (name, input) in [
        ("add_transaction", add("2026-12-15")),
        ("add_transaction", add("2022-01-09")),
        ("undo", json!({})),
        ("redo", json!({})),
    ] {
        measured(&format!("{name} {input}"), WRITE, || {
            call(name, &input);
        });
    }
    assert_eq!(commands.check().unwrap(), Vec::<String>::new());
}
