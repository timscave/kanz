//! The time budgets of the store (docs/plan.md), on five years and 30 000 transactions.

use std::time::{Duration, Instant};

use kanz_core::{
    Account, AccountKind, Category, Change, Cleared, Group, Id, Line, Money, Month, Payee,
    READY_TO_ASSIGN, Transaction, TransactionKind, from_number,
};
use kanz_store::{Act, Area, Entry, Store};

const TRANSACTIONS: Id = 30_000;
const PAYEES: Id = 200;
const CATEGORIES: Id = 60;

fn entry() -> Entry {
    Entry {
        operation: "test".into(),
        area: Area::Transactions,
        did: "Added a transaction".into(),
        reason: None,
        automatic: false,
        door: "app".into(),
    }
}

fn transaction(id: Id, offset: i32, category: Id, amount: i64) -> Transaction {
    let amount = Money::from_milli(amount);
    Transaction {
        id,
        date: "2022-01-01"
            .parse::<kanz_core::Date>()
            .unwrap()
            .plus_days(offset)
            .unwrap(),
        account: 1 + id % 3,
        payee: Some(100 + id % PAYEES),
        memo: if id % 5 == 0 {
            format!("Note {id}")
        } else {
            String::new()
        },
        amount,
        cleared: Cleared::Reconciled,
        kind: TransactionKind::Normal,
        transfer: None,
        deleted: None,
        lines: vec![Line {
            category: from_number(Some(category)),
            amount,
            memo: String::new(),
        }],
    }
}

fn fill(store: &mut Store) {
    let mut set_up: Vec<_> = (1..=3)
        .map(|id| {
            Change::new(Account {
                id,
                name: format!("Account {id}"),
                kind: AccountKind::Current,
                on_budget: true,
                position: id,
                closed: false,
                added: "2026-01-01".parse().unwrap(),
                reconciled: None,
            })
        })
        .collect();
    set_up.push(Change::new(Group {
        id: 10,
        name: "All".into(),
        colour: "#3B5BC0".into(),
        position: 0,
        hidden: false,
    }));
    set_up.extend((0..CATEGORIES).map(|n| {
        Change::new(Category {
            id: 20 + n,
            group: 10,
            name: format!("Category {n}"),
            position: n,
            hidden: false,
            pinned: None,
            note: String::new(),
        })
    }));
    set_up.extend((0..PAYEES).map(|n| {
        Change::new(Payee {
            id: 100 + n,
            name: format!("Payee {n}"),
            hidden: false,
        })
    }));
    store
        .commit(&entry(), &Act::default(), set_up, None)
        .unwrap();
    let first: Month = "2022-01".parse().unwrap();
    for month in 0..60 {
        let assigned = (0..CATEGORIES)
            .filter_map(|n| {
                store
                    .budget()
                    .assignment(20 + n, first.plus(month), Money::units(300))
            })
            .collect();
        store
            .commit(&entry(), &Act::default(), assigned, None)
            .unwrap();
    }
    let all: Vec<_> = (0..TRANSACTIONS)
        .map(|n| {
            let offset = i32::try_from(n * 1826 / TRANSACTIONS).unwrap();
            Change::new(if n % 250 == 0 {
                transaction(1000 + n, offset, READY_TO_ASSIGN, 20_000_000)
            } else {
                transaction(1000 + n, offset, 20 + n % CATEGORIES, -35_250 - n)
            })
        })
        .collect();
    for some in all.chunks(500) {
        store
            .commit(&entry(), &Act::default(), some.to_vec(), None)
            .unwrap();
    }
}

/// The best median of three tries: a busy machine slows one of them, not all.
fn measured(what: &str, budget: Duration, mut run: impl FnMut()) {
    // A debug build and a busy machine get the loose bound. CI asks for the strict one, in release.
    let strict = !cfg!(debug_assertions) && std::env::var_os("KANZ_REQUIRE_TIME_BUDGETS").is_some();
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
    println!("{what}: {best:?} (budget {budget:?}, bound {bound:?})");
    assert!(best <= bound, "{what} took {best:?}, more than {bound:?}");
}

#[test]
fn a_large_budget_opens_and_writes_in_time() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("budget.db");
    let mut store = Store::open(&path).unwrap();
    let start = Instant::now();
    fill(&mut store);
    println!(
        "filled in {:?}, {} bytes",
        start.elapsed(),
        std::fs::metadata(&path).unwrap().len()
    );
    let last = store.budget().months().next_back().unwrap().0;

    // The latest month, then the oldest, whose change carries through five years.
    for (what, offset) in [("a write this month", 1800), ("a write five years back", 3)] {
        measured(what, Duration::from_millis(10), || {
            let id = store.next_id();
            let new = transaction(id, offset, 25, -12_500);
            store
                .commit(&entry(), &Act::default(), vec![Change::new(new)], None)
                .unwrap();
        });
    }
    let budget = store.budget();
    measured(
        "a month of every category",
        Duration::from_millis(5),
        || {
            let total: Money = budget
                .categories()
                .iter()
                .map(|category| budget.category_month(category.id, last).available)
                .sum();
            assert!(!(total + budget.ready_to_assign(last).amount).is_zero());
        },
    );
    measured(
        "a copy of the budget in memory",
        Duration::from_millis(5),
        || {
            assert_eq!(kanz_core::Budget::clone(&budget).version, budget.version);
        },
    );
    drop(store);
    measured("opening and one read", Duration::from_millis(250), || {
        let store = Store::open(&path).unwrap();
        assert_eq!(store.budget().accounts().len(), 3);
    });
    let store = Store::open(&path).unwrap();
    let start = Instant::now();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    println!("checked in {:?}", start.elapsed());
}
