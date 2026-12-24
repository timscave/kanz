//! The store as a whole: what is written is what is read, every change can be taken back, and what
//! does not add up is refused.

use std::sync::Arc;

use kanz_core::{
    Account, AccountKind, Broken, Budget, Category, CategoryTarget, Change, Cleared, Counts, Date,
    DateFormat, Group, Id, Line, Money, Month, Note, NumberFormat, Payee, READY_TO_ASSIGN,
    Settings, Snapshot, TargetKind, Transaction, TransactionKind, Transfer, Weekday, from_number,
};
use kanz_store::{Act, Area, Entry, How, Outcome, Store, StoreError};
use proptest::prelude::*;

const CASH: Id = 1;
const CURRENT: Id = 2;
const GROUP: Id = 3;
const FOOD: Id = 4;
const FUN: Id = 5;
const MARKET: Id = 6;
const FIRST_FREE: Id = 7;

struct Budgeted {
    store: Store,
    _folder: tempfile::TempDir,
}

fn entry(did: &str) -> Entry {
    Entry {
        operation: "test".into(),
        area: Area::Budget,
        did: did.into(),
        reason: None,
        automatic: false,
        door: "app".into(),
    }
}

fn units(units: i64) -> Money {
    Money::units(units)
}

fn month(text: &str) -> Month {
    text.parse().unwrap()
}

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

fn category(id: Id, name: &str) -> Category {
    Category {
        id,
        group: GROUP,
        name: name.into(),
        position: id,
        hidden: false,
        pinned: None,
        note: String::new(),
    }
}

fn spent(id: Id, on: &str, category: Option<Id>, amount: Money) -> Transaction {
    Transaction {
        id,
        date: date(on),
        account: CASH,
        payee: Some(MARKET),
        memo: String::new(),
        amount,
        cleared: Cleared::Uncleared,
        kind: TransactionKind::Normal,
        transfer: None,
        deleted: None,
        lines: vec![Line {
            category: from_number(category),
            amount,
            memo: String::new(),
        }],
    }
}

fn transfer(id: Id, on: &str, amount: Money) -> [Change; 2] {
    let side = |id, other, account, to, amount| {
        let mut side = spent(id, on, None, amount);
        side.payee = None;
        side.lines.clear();
        side.account = account;
        side.transfer = Some(Transfer {
            transaction: other,
            account: to,
        });
        Change::new(side)
    };
    [
        side(id, id + 1, CASH, CURRENT, -amount),
        side(id + 1, id, CURRENT, CASH, amount),
    ]
}

impl Budgeted {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("budget.db")).unwrap();
        let account = |id, name: &str, kind| Account {
            id,
            name: name.into(),
            kind,
            on_budget: true,
            position: id,
            closed: false,
            added: date("2026-01-01"),
            reconciled: None,
        };
        let changes = vec![
            Change::new(Settings {
                currency: "MAD".into(),
                numbers: NumberFormat::default(),
                dates: DateFormat::default(),
                week_starts: Weekday::Monday,
                began: month("2026-10"),
            }),
            Change::new(account(CASH, "Cash", AccountKind::Cash)),
            Change::new(account(CURRENT, "Current account", AccountKind::Current)),
            Change::new(Group {
                id: GROUP,
                name: "Everyday".into(),
                colour: "#0C787C".into(),
                position: 0,
                hidden: false,
            }),
            Change::new(category(FOOD, "Groceries")),
            Change::new(category(FUN, "Eating out")),
            Change::new(Payee {
                id: MARKET,
                name: "Marché central".into(),
                hidden: false,
            }),
        ];
        store
            .commit(&entry("Started the budget"), &Act::default(), changes, None)
            .unwrap();
        assert_eq!(store.next_id(), FIRST_FREE);
        Self {
            store,
            _folder: folder,
        }
    }

    fn make(&mut self, did: &str, changes: Vec<Change>) -> Id {
        self.store
            .commit(&entry(did), &Act::default(), changes, None)
            .unwrap()
            .change
    }

    fn assign(&mut self, category: Id, amount: i64) -> Id {
        let change = self
            .budget()
            .assignment(category, month("2026-12"), units(amount));
        self.make(&format!("Assigned {amount}"), change.into_iter().collect())
    }

    fn budget(&self) -> Arc<Budget> {
        self.store.budget()
    }

    fn available(&self, category: Id) -> Money {
        self.budget()
            .category_month(category, month("2026-12"))
            .available
    }

    fn undo(&mut self, change: Id, how: How) -> Result<(), StoreError> {
        self.store.undo(change, how, &Act::default()).map(|_| ())
    }

    fn sound(&self) {
        let report = self.store.check().unwrap();
        assert_eq!(report.problems, Vec::<String>::new());
    }
}

/// Everything but the version and the suggestions, which no undo takes back.
fn facts(budget: &Budget) -> Snapshot {
    Snapshot {
        version: 0,
        last_uses: vec![],
        ..budget.snapshot()
    }
}

fn names(error: StoreError) -> Vec<String> {
    match error {
        StoreError::Depends(later) | StoreError::Stale(later) => {
            later.into_iter().map(|head| head.did).collect()
        }
        other => panic!("{other}"),
    }
}

#[test]
fn a_budget_is_read_back_as_it_was_written() {
    let mut one = Budgeted::new();
    let mut lunch = spent(10, "2026-12-13", Some(FUN), units(-64));
    lunch.memo = "Déjeuner".into();
    one.make(
        "Added",
        vec![
            Change::new(lunch),
            Change::new(spent(11, "2026-12-14", None, units(-85))),
        ],
    );
    one.make(
        "Paid",
        vec![Change::new(spent(
            12,
            "2026-12-01",
            Some(READY_TO_ASSIGN),
            units(900),
        ))],
    );
    one.make("Moved", transfer(13, "2026-12-10", units(200)).to_vec());
    one.assign(FOOD, 300);
    one.make(
        "Set",
        vec![
            Change::new(CategoryTarget {
                category: FOOD,
                kind: TargetKind::ByDate,
                amount: units(900),
                by: Some(month("2027-02")),
                yearly: true,
                loan: None,
                paused: false,
                since: month("2026-12"),
            }),
            Change::new(Note {
                month: month("2026-12"),
                text: "Gifts".into(),
            }),
        ],
    );
    one.sound();
    let path = one.store.path().to_owned();
    let before = one.budget();
    let next = one.store.next_id();
    drop(one.store);
    let again = Store::open(&path).unwrap();
    assert_eq!(*again.budget(), *before);
    assert_eq!(again.next_id(), next);
    assert_eq!(again.budget().needs_category().count(), 1);
}

#[test]
fn what_does_not_add_up_leaves_nothing_behind() {
    let mut one = Budgeted::new();
    let before = one.budget();
    let [alone, _] = transfer(10, "2026-12-10", units(200));
    let refused = one
        .store
        .commit(&entry("Half"), &Act::default(), vec![alone], None)
        .unwrap_err();
    assert!(
        matches!(refused, StoreError::Broken(Broken::Identity(..))),
        "{refused}"
    );
    assert_eq!(*one.budget(), *before);
    // The file refuses a transaction that is not as the change found it.
    let ghost = spent(10, "2026-12-10", Some(FOOD), units(-5));
    let refused = one
        .store
        .commit(
            &entry("Ghost"),
            &Act::default(),
            vec![Change::remove(ghost)],
            None,
        )
        .unwrap_err();
    assert!(matches!(refused, StoreError::Broken(Broken::Moved(..))));
    one.sound();
}

#[test]
fn undoing_an_assignment_keeps_the_later_one() {
    let mut one = Budgeted::new();
    let first = one.assign(FOOD, 300);
    one.assign(FOOD, 450);
    one.undo(first, How::Alone).unwrap();
    assert_eq!(one.available(FOOD), units(150));
    one.store.redo(first, &Act::default()).unwrap();
    assert_eq!(one.available(FOOD), units(450));
    assert!(matches!(
        one.store.redo(first, &Act::default()),
        Err(StoreError::NotUndone(_))
    ));
    one.sound();
}

#[test]
fn undoing_one_field_keeps_a_later_change_to_another() {
    let mut one = Budgeted::new();
    let groceries = category(FOOD, "Groceries");
    let renamed = Category {
        name: "Food".into(),
        ..groceries.clone()
    };
    let noted = Category {
        note: "Weekly".into(),
        ..renamed.clone()
    };
    let rename = one.make("Renamed", vec![Change::replace(groceries, renamed.clone())]);
    let note = one.make("Noted", vec![Change::replace(renamed, noted)]);
    one.undo(rename, How::Alone).unwrap();
    let now = one.budget().category(FOOD).cloned().unwrap();
    assert_eq!(
        (now.name.as_str(), now.note.as_str()),
        ("Groceries", "Weekly")
    );
    one.undo(note, How::Alone).unwrap();
    assert!(matches!(
        one.undo(note, How::Alone),
        Err(StoreError::AlreadyUndone(_))
    ));
    one.sound();
}

#[test]
fn an_undo_that_later_changes_depend_on_is_a_choice() {
    let edited = |one: &mut Budgeted| {
        let first = spent(10, "2026-12-13", Some(FUN), units(-64));
        let mut dearer = first.clone();
        (dearer.amount, dearer.lines[0].amount) = (units(-70), units(-70));
        let locked = Transaction {
            cleared: Cleared::Reconciled,
            ..dearer.clone()
        };
        let added = one.make("Added", vec![Change::new(first.clone())]);
        one.make("Edited", vec![Change::replace(first, dearer.clone())]);
        one.make("Reconciled", vec![Change::replace(dearer, locked)]);
        added
    };

    let mut one = Budgeted::new();
    let start = facts(&one.budget());
    let added = edited(&mut one);
    let later: Vec<_> = one
        .store
        .dependents(added)
        .unwrap()
        .into_iter()
        .map(|head| head.did)
        .collect();
    assert_eq!(later, ["Reconciled", "Edited"]);
    assert_eq!(names(one.undo(added, How::Alone).unwrap_err()), later);

    // Undo those too.
    one.undo(added, How::WithLater).unwrap();
    assert_eq!(facts(&one.budget()), start);
    one.sound();

    // Or add a balancing change: the first 64 comes back, and what came after stays.
    let mut two = Budgeted::new();
    let added = edited(&mut two);
    two.undo(added, How::Balance(date("2026-12-15"))).unwrap();
    assert_eq!(two.available(FUN), units(-6));
    assert_eq!(two.budget().balance(CASH).working, units(-6));
    assert_eq!(two.budget().balance(CASH).cleared, units(-70));
    two.sound();
    two.store.redo(added, &Act::default()).unwrap();
    assert_eq!(two.available(FUN), units(-70));
    two.sound();
}

#[test]
fn a_category_that_is_used_since_goes_with_what_uses_it() {
    let mut one = Budgeted::new();
    let start = facts(&one.budget());
    let made = one.make("Created", vec![Change::new(category(20, "Books"))]);
    one.make(
        "Added",
        vec![Change::new(spent(21, "2026-12-08", Some(20), units(-45)))],
    );
    one.assign(20, 80);
    let blocked = names(one.undo(made, How::Alone).unwrap_err());
    assert_eq!(blocked, ["Assigned 80", "Added"]);
    assert!(matches!(
        one.undo(made, How::Balance(date("2026-12-15"))),
        Err(StoreError::NoBalance)
    ));
    let Outcome {
        budget: after,
        heads: undone,
        ..
    } = one.store.preview_undo(made, How::WithLater).unwrap();
    assert_eq!(undone.len(), 3);
    one.undo(made, How::WithLater).unwrap();
    assert_eq!(facts(&one.budget()), facts(&after));
    assert_eq!(facts(&one.budget()), start);
    one.sound();
}

#[test]
fn a_payee_that_others_use_stays_when_its_first_transaction_goes() {
    let mut one = Budgeted::new();
    let at = |id| Transaction {
        payee: Some(30),
        ..spent(id, "2026-12-08", Some(FUN), units(-5))
    };
    let payee = Payee {
        id: 30,
        name: "Librairie".into(),
        hidden: false,
    };
    let first = one.make("First", vec![Change::new(payee), Change::new(at(31))]);
    let second = one.make("Second", vec![Change::new(at(32))]);
    one.undo(first, How::Alone).unwrap();
    assert!(one.budget().payee(30).is_some());
    one.undo(second, How::Alone).unwrap();
    one.store.redo(first, &Act::default()).unwrap();
    assert_eq!(one.available(FUN), units(-5));
    one.sound();
}

#[test]
fn a_transfer_goes_back_on_both_sides() {
    let mut one = Budgeted::new();
    let moved = one.make("Moved", transfer(10, "2026-12-10", units(200)).to_vec());
    one.undo(moved, How::Balance(date("2026-12-15"))).unwrap();
    for account in [CASH, CURRENT] {
        assert_eq!(one.budget().balance(account).working, Money::ZERO);
        assert_eq!(one.budget().balance(account).uncleared, 2);
    }
    one.sound();
}

#[test]
fn a_write_based_on_an_old_version_is_refused_only_for_what_it_touches() {
    let mut one = Budgeted::new();
    let seen = one.budget().version;
    one.assign(FOOD, 300);
    let elsewhere = one
        .budget()
        .assignment(FUN, month("2026-12"), units(20))
        .unwrap();
    one.store
        .commit(
            &entry("Elsewhere"),
            &Act::default(),
            vec![elsewhere],
            Some(seen),
        )
        .unwrap();
    let same = one
        .budget()
        .assignment(FOOD, month("2026-12"), units(10))
        .unwrap();
    let refused = one
        .store
        .commit(&entry("Same"), &Act::default(), vec![same], Some(seen))
        .unwrap_err();
    assert_eq!(names(refused), ["Assigned 300"]);
}

#[test]
fn check_finds_what_was_changed_behind_its_back() {
    let mut one = Budgeted::new();
    one.make(
        "Added",
        vec![Change::new(spent(10, "2026-12-13", Some(FUN), units(-64)))],
    );
    one.sound();
    for (sql, back) in [
        (
            "UPDATE category_months SET activity = activity + 10",
            "UPDATE category_months SET activity = activity - 10",
        ),
        (
            "UPDATE balances SET cleared = 5",
            "UPDATE balances SET cleared = 0",
        ),
        (
            "UPDATE transactions SET memo = 'x'",
            "UPDATE transactions SET memo = ''",
        ),
        (
            "UPDATE categories SET note = 'x'",
            "UPDATE categories SET note = ''",
        ),
    ] {
        one.store.connection().execute(sql, []).unwrap();
        assert!(!one.store.check().unwrap().problems.is_empty(), "{sql}");
        one.store.connection().execute(back, []).unwrap();
        one.sound();
    }
}

#[derive(Clone, Debug)]
enum Step {
    Spend {
        day: i32,
        category: Option<Id>,
        amount: i64,
    },
    Transfer {
        day: i32,
        amount: i64,
    },
    Edit {
        which: usize,
        day: i32,
        amount: i64,
    },
    Delete {
        which: usize,
    },
    Assign {
        category: Id,
        month: i32,
        amount: i64,
    },
    Rename {
        category: Id,
        name: String,
    },
}

fn any_step() -> impl Strategy<Value = Step> {
    let amount = || -90_000i64..90_000;
    let category = prop_oneof![Just(None), Just(Some(0)), Just(Some(FOOD)), Just(Some(FUN))];
    prop_oneof![
        4 => (0i32..120, category, amount())
            .prop_map(|(day, category, amount)| Step::Spend { day, category, amount }),
        1 => (0i32..120, 1i64..90_000).prop_map(|(day, amount)| Step::Transfer { day, amount }),
        2 => (any::<usize>(), 0i32..120, amount())
            .prop_map(|(which, day, amount)| Step::Edit { which, day, amount }),
        1 => any::<usize>().prop_map(|which| Step::Delete { which }),
        3 => (FOOD..=FUN, 0i32..4, amount())
            .prop_map(|(category, month, amount)| Step::Assign { category, month, amount }),
        1 => (FOOD..=FUN, "[a-z]{1,4}")
            .prop_map(|(category, name)| Step::Rename { category, name }),
    ]
}

/// The changes of a step, given the transactions there are.
fn changes(step: Step, one: &Budgeted, ids: &mut Vec<Id>) -> Vec<Change> {
    let day = |offset: i32| date("2026-10-01").plus_days(offset).unwrap().to_string();
    let next = one.store.next_id();
    let pick = |ids: &[Id], which: usize| {
        let id = *ids.get(which % ids.len().max(1))?;
        kanz_store::transaction(one.store.connection(), id).unwrap()
    };
    match step {
        Step::Spend {
            day: on,
            category,
            amount,
        } => {
            ids.push(next);
            vec![Change::new(spent(
                next,
                &day(on),
                category,
                Money::from_milli(amount),
            ))]
        }
        Step::Transfer { day: on, amount } => {
            transfer(next, &day(on), Money::from_milli(amount)).to_vec()
        }
        Step::Edit {
            which,
            day: on,
            amount,
        } => {
            let Some(before) = pick(ids, which) else {
                return vec![];
            };
            let mut after = before.clone();
            after.date = date(&day(on));
            after.amount = Money::from_milli(amount);
            after.lines = vec![Line {
                category: Counts::Category(FUN),
                amount: after.amount,
                memo: "edited".into(),
            }];
            vec![Change::replace(before, after)]
        }
        Step::Delete { which } => {
            let Some(before) = pick(ids, which) else {
                return vec![];
            };
            let deleted = Some(before.date);
            vec![Change::replace(
                before.clone(),
                Transaction { deleted, ..before },
            )]
        }
        Step::Assign {
            category,
            month: at,
            amount,
        } => one
            .budget()
            .assignment(
                category,
                month("2026-10").plus(at),
                Money::from_milli(amount),
            )
            .into_iter()
            .collect(),
        Step::Rename { category, name } => {
            let before = one.budget().category(category).cloned().unwrap();
            vec![Change::replace(before.clone(), Category { name, ..before })]
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn everything_undone_is_the_start_and_everything_redone_the_end(
        steps in prop::collection::vec(any_step(), 1..14),
        single in any::<usize>(),
    ) {
        let mut one = Budgeted::new();
        let start = facts(&one.budget());
        let mut ids = Vec::new();
        let mut made = Vec::new();
        for step in steps {
            let changes = changes(step, &one, &mut ids);
            made.push(one.make("Step", changes));
        }
        let end = facts(&one.budget());
        for &change in made.iter().rev() {
            one.undo(change, How::Alone).unwrap();
        }
        prop_assert_eq!(&facts(&one.budget()), &start);
        for &change in &made {
            one.store.redo(change, &Act::default()).unwrap();
        }
        prop_assert_eq!(&facts(&one.budget()), &end);

        // Any one of them can be undone, with those that lean on it, and the budget adds up.
        one.undo(made[single % made.len()], How::WithLater).unwrap();
        one.sound();
        let path = one.store.path().to_owned();
        let kept = facts(&one.budget());
        drop(one.store);
        prop_assert_eq!(facts(&Store::open(&path).unwrap().budget()), kept);
    }
}
