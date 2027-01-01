//! The store as a whole: what is written is what is read, every change can be taken back, and what
//! does not add up is refused.

mod common;

use std::sync::Arc;

use kanz_core::{
    Account, AccountKind, Broken, Budget, Category, CategoryTarget, Change, Counts, Date,
    DateFormat, Group, Id, Line, Money, Month, Note, NumberFormat, READY_TO_ASSIGN, Settings,
    Snapshot, TargetKind, Transaction, TransactionKind, Transfer, Weekday, fold, from_number,
};
use kanz_store::log::{self, AreaCounts, Listing, Words};
use kanz_store::{
    Act, Area, Entry, How, Logged, Numbers, Outcome, Store, StoreError, copy_file, open_reader,
    to_send, whole_after,
};
use proptest::prelude::*;

const CASH: Id = 1;
const CURRENT: Id = 2;
const GROUP: Id = 3;
const FOOD: Id = 4;
const FUN: Id = 5;
const FIRST_FREE: Id = 6;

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
        title: "Marché central".into(),
        amount,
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
        side.title.clear();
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
            matched: None,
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
        ..budget.snapshot().facts()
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
    lunch.title = "Déjeuner".into();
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
        let noted = Transaction {
            title: "Lunch".into(),
            ..dearer.clone()
        };
        let added = one.make("Added", vec![Change::new(first.clone())]);
        one.make("Edited", vec![Change::replace(first, dearer.clone())]);
        one.make("Noted", vec![Change::replace(dearer, noted)]);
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
    assert_eq!(later, ["Noted", "Edited"]);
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
    assert_eq!(two.budget().balance(CASH), units(-6));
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
fn a_transfer_goes_back_on_both_sides() {
    let mut one = Budgeted::new();
    let moved = one.make("Moved", transfer(10, "2026-12-10", units(200)).to_vec());
    one.undo(moved, How::Balance(date("2026-12-15"))).unwrap();
    for account in [CASH, CURRENT] {
        assert_eq!(one.budget().balance(account), Money::ZERO);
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

/// The numbers of the apps are of this machine. SQLite leaves parts of what it deletes in its pages, so
/// the bytes are searched and not the rows.
#[test]
fn the_number_of_an_app_leaves_no_trace_in_the_file_that_is_sent() {
    const APP: Id = 0x7a5f_3c91_d7e2_b469;
    let mut one = Budgeted::new();
    let act = Act {
        connection: Some(APP),
        ..Act::default()
    };
    for amount in 1..80 {
        let change = one
            .budget()
            .assignment(FOOD, month("2026-12"), units(amount));
        let changes = change.into_iter().collect();
        one.store
            .commit(&entry("Assigned"), &act, changes, None)
            .unwrap();
    }
    let holds = |file: &mut dyn std::io::Read| {
        let mut content = Vec::new();
        file.read_to_end(&mut content).unwrap();
        content.windows(8).any(|part| part == APP.to_be_bytes())
    };
    let copy = one.store.path().with_file_name("copy.db");
    copy_file(one.store.path(), &copy).unwrap();
    assert!(holds(&mut std::fs::File::open(copy).unwrap()));
    assert!(!holds(&mut to_send(one.store.path()).unwrap().file));
}

#[test]
fn a_history_that_cannot_be_read_is_found() {
    let find = |damage: &str| {
        let one = Budgeted::new();
        one.store.connection().execute_batch(damage).unwrap();
        one.store.check().unwrap().problems
    };
    let unread = "Version 1 of the history cannot be read.";
    assert_eq!(find("UPDATE applications SET effect = '{'"), [unread]);
    assert_eq!(
        find("UPDATE applications SET input = 'x', format = 1"),
        [unread]
    );
    let rows = find("UPDATE application_rows SET after = '{' WHERE position = 0");
    assert_eq!(rows, ["The history cannot be read after version 0."]);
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
            "UPDATE balances SET working = working + 5",
            "UPDATE balances SET working = working - 5",
        ),
        (
            "UPDATE transactions SET title = title || 'x'",
            "UPDATE transactions SET title = rtrim(title, 'x')",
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
        common::is_built_again_from_its_log(&path);
    }
}

fn any_words() -> impl Strategy<Value = String> {
    "[aeéÉEbB’' ]{0,8}"
}

fn any_listing() -> impl Strategy<Value = Listing> {
    let between = proptest::option::of((0..12_i64, 0..12_i64));
    (any_words(), any_area(), between, 0..5_u32, 0..5_u32).prop_map(
        |(text, area, between, limit, offset)| Listing {
            area,
            text,
            between,
            limit,
            offset,
        },
    )
}

fn any_area() -> impl Strategy<Value = Option<Area>> {
    let areas = [Area::Transactions, Area::Budget, Area::Accounts];
    proptest::option::of(proptest::sample::select(areas.to_vec()))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// The words are kept from one search to the next, and shared with a reader that is still at an
    /// earlier version. Each search finds what looking at every change of the file finds.
    #[test]
    fn a_search_of_the_log_finds_what_the_file_has(
        steps in prop::collection::vec(
            (any_words(), proptest::option::of(any_words()), any_area(), any_listing()),
            1..12,
        ),
        stays in 0..12_usize,
    ) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("budget.db");
        let mut store = Store::open(&path).unwrap();
        let earlier = open_reader(&path).unwrap();
        let mut words = Words::load(store.connection()).unwrap();
        for (at, (did, reason, area, listing)) in steps.into_iter().enumerate() {
            let entry = Entry {
                area: area.unwrap_or(Area::Budget),
                reason,
                ..entry(&did)
            };
            let act = Act { at: i64::try_from(at).unwrap(), ..Act::default() };
            store.commit(&entry, &act, Vec::new(), None).unwrap();
            if at == stays {
                earlier.execute_batch("BEGIN; SELECT max(id) FROM changes").unwrap();
            }
            for sql in [store.connection(), &earlier] {
                let text = fold(&listing.text);
                let (from, to) = listing.between.unwrap_or((i64::MIN, i64::MAX));
                let mut found = log::heads(sql, "ORDER BY c.id DESC", []).unwrap();
                found.retain(|one| {
                    let said = match &one.reason {
                        Some(reason) => fold(&format!("{} {reason}", one.did)),
                        None => fold(&one.did),
                    };
                    said.contains(&text) && one.at >= from && one.at < to
                });
                let of = |area| {
                    u32::try_from(found.iter().filter(|one| one.area == area).count()).unwrap()
                };
                let counts = AreaCounts {
                    transactions: of(Area::Transactions),
                    budget: of(Area::Budget),
                    accounts: of(Area::Accounts),
                };
                found.retain(|one| listing.area.is_none_or(|area| area == one.area));
                let page: Vec<_> = found
                    .into_iter()
                    .skip(listing.offset as usize)
                    .take(listing.limit as usize)
                    .collect();
                prop_assert_eq!(log::list(sql, &mut words, &listing).unwrap(), (page, counts));
            }
        }
        words.catch_up(store.connection()).unwrap();
        prop_assert_eq!(words, Words::load(store.connection()).unwrap());
    }
}

/// R20.
#[test]
fn what_is_made_away_has_numbers_of_its_own() {
    let mut one = Budgeted::new();
    let first = Numbers::TEMPORARY;
    let real = one.store.next_numbers().unwrap();
    assert_eq!((real.record, real.change, real.version), (FIRST_FREE, 2, 2));
    one.store.number_from(first);
    // The budget has the first version itself.
    assert_eq!(one.budget().version, first.version);
    let next = |one: &Budgeted| one.store.next_numbers().unwrap();
    let after = |records, changes| Numbers {
        record: first.record + records,
        change: first.change + changes,
        version: first.version + 1 + u64::try_from(changes).unwrap(),
    };
    assert_eq!(next(&one), after(0, 0));
    let made = Change::new(spent(first.record, "2026-12-13", Some(FUN), units(-64)));
    let spending = one
        .store
        .commit(&entry("Spent"), &Act::default(), vec![made], None)
        .unwrap();
    assert_eq!(
        (spending.change, spending.version),
        (first.change, first.version + 1)
    );
    one.assign(FOOD, 300);
    assert_eq!(next(&one), after(1, 2));
    // An undo has a version and no number of its own.
    let undone = one.store.undo(spending.change, How::Alone, &Act::default());
    assert_eq!(undone.unwrap()[0].version, first.version + 3);
    assert_eq!(next(&one).change, first.change + 2);
    assert!(one.store.has_temporary_numbers().unwrap());
    one.sound();

    // A change that is made again gets the numbers it had, and a version of its own.
    let again = Numbers {
        record: first.record + 70,
        change: first.change + 90,
        version: first.version,
    };
    one.store.number_from(again);
    assert_eq!(one.budget().version, first.version + 3);
    one.assign(FUN, 20);
    assert_eq!(next(&one).change, again.change + 1);
    assert_eq!(next(&one).record, again.record);
    one.sound();
}

#[test]
fn an_attempt_writes_all_or_nothing() {
    let mut one = Budgeted::new();
    let (budget, next) = (one.budget(), one.store.next_numbers().unwrap());
    let twice = |store: &mut Store, fails: bool| {
        for amount in [300, 200] {
            let budget = store.budget();
            let assigned = budget.assignment(FOOD, month("2026-12"), units(amount));
            let changes = vec![assigned.unwrap()];
            store.commit(&entry("Assigned"), &Act::default(), changes, None)?;
        }
        let id = store.next_id();
        let made = Change::new(spent(id, "2026-12-13", Some(FUN), units(-64)));
        store.commit(&entry("Spent"), &Act::default(), vec![made], None)?;
        store.undo(3, How::Alone, &Act::default())?;
        if fails {
            Err(StoreError::NoBalance)
        } else {
            Ok(())
        }
    };
    let same = |one: &Budgeted| {
        assert_eq!(one.budget().snapshot(), budget.snapshot());
        assert_eq!(one.budget().version, budget.version);
        assert_eq!(one.store.next_numbers().unwrap(), next);
        one.sound();
    };
    let refused = one.store.attempt(true, |store| twice(store, true)).unwrap();
    assert!(matches!(refused, Err(StoreError::NoBalance)));
    same(&one);
    // The numbers that come next go back too, when others were given in between.
    let refused = one.store.attempt(true, |store| -> Result<(), StoreError> {
        store.number_from(Numbers::TEMPORARY);
        let assigned = store
            .budget()
            .assignment(FOOD, month("2026-12"), units(300));
        let act = Act::default();
        let given = store.commit(&entry("Assigned"), &act, vec![assigned.unwrap()], None)?;
        assert_eq!(given.change, Numbers::TEMPORARY.change);
        Err(StoreError::NoBalance)
    });
    assert!(refused.unwrap().is_err());
    same(&one);
    one.store
        .attempt(false, |store| twice(store, false))
        .unwrap()
        .unwrap();
    same(&one);
    let broken = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        one.store.attempt(true, |store| -> Result<(), StoreError> {
            twice(store, false)?;
            panic!("in the middle");
        })
    }));
    assert!(broken.is_err());
    same(&one);
    one.store
        .attempt(true, |store| twice(store, false))
        .unwrap()
        .unwrap();
    assert_eq!(one.budget().version, budget.version + 4);
    one.sound();
}

#[test]
fn what_came_after_a_version_is_not_in_the_way() {
    let mut one = Budgeted::new();
    let seen = one.budget().version;
    one.assign(FOOD, 300);
    let own = one.budget().version;
    one.assign(FOOD, 200);
    let next = one.budget().assignment(FOOD, month("2026-12"), units(10));
    let next = [next.unwrap()];
    let since = |based_on, until| {
        let unchanged = one.store.unchanged_since(&next, based_on, until);
        unchanged.err().map(names).unwrap_or_default()
    };
    assert_eq!(since(seen, u64::MAX), ["Assigned 200", "Assigned 300"]);
    assert_eq!(since(seen, own), ["Assigned 300"]);
    assert!(since(own, own).is_empty());
}

/// What the budget of `one` came by, for another machine.
fn log_of(one: &Budgeted) -> Vec<Logged> {
    whole_after(&open_reader(one.store.path()).unwrap(), 0).unwrap()
}

/// Up to 0.4.2 an undo of what made a transaction asked nothing when two later changes cancelled each other out,
/// and both were left without it. Such a budget can be put right: what made the transaction comes before them,
/// also when it is put back after them.
#[test]
fn what_an_older_version_left_without_its_transaction_can_go() {
    let lunch = spent(10, "2026-12-13", Some(FUN), units(-80));
    let mut dearer = lunch.clone();
    (dearer.amount, dearer.lines[0].amount) = (units(-90), units(-90));
    let left = || {
        let mut one = Budgeted::new();
        let start = facts(&one.budget());
        let added = one.make("Added", vec![Change::new(lunch.clone())]);
        // The undo that the older version made is the one of a budget without the two later changes.
        let mut undone = {
            let mut without = Budgeted::new();
            without.make("Added", vec![Change::new(lunch.clone())]);
            without.undo(added, How::Alone).unwrap();
            log_of(&without).pop().unwrap()
        };
        let there = Change::replace(lunch.clone(), dearer.clone());
        let there = one.make("Dearer", vec![there]);
        one.undo(there, How::Balance(date("2026-12-14"))).unwrap();
        let back = Change::replace(dearer.clone(), lunch.clone());
        let back = one.make("Back", vec![back]);
        undone.version = one.budget().version + 1;
        one.store.accept(&undone).unwrap();
        assert_eq!(one.budget().balance(CASH), units(10), "as it was left");
        one.store.redo(added, &Act::default()).unwrap();
        (one, start, [added, there, back])
    };

    let (mut one, start, [added, ..]) = left();
    let asks = one.undo(added, How::Alone).unwrap_err();
    assert_eq!(names(asks), ["Back", "Dearer"]);
    one.undo(added, How::WithLater).unwrap();
    assert_eq!(facts(&one.budget()), start);
    one.sound();

    // Or one after the other.
    let (mut one, start, [added, there, back]) = left();
    one.undo(back, How::Alone).unwrap();
    one.store.redo(there, &Act::default()).unwrap();
    one.undo(there, How::Alone).unwrap();
    one.undo(added, How::Alone).unwrap();
    assert_eq!(facts(&one.budget()), start);
    one.sound();
}

/// A budget with some changes, and an empty one that has the first of its log.
fn two() -> (Budgeted, Vec<Logged>, Budgeted) {
    let mut there = Budgeted::new();
    for amount in 1..=5 {
        there.assign(FOOD, amount);
    }
    let log = log_of(&there);
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(&folder.path().join("budget.db")).unwrap();
    let mut here = Budgeted {
        store,
        _folder: folder,
    };
    assert_eq!(here.store.accept_all(&log[..1]).unwrap().applied.len(), 1);
    (there, log, here)
}

/// What is in memory is what another program reads in the file.
fn is_in_the_file(one: &Budgeted, version: u64) {
    assert_eq!(one.budget().version, version);
    assert!(one.store.connection().is_autocommit(), "it is all over");
    assert_eq!(log_of(one).len() as u64, version);
    // To open it here would put the log into the file, and that is another program for the one that has it.
    let copy = one.store.path().with_file_name("read.db");
    kanz_store::copy_file(one.store.path(), &copy).unwrap();
    let read = Store::open(&copy).unwrap();
    assert_eq!(read.budget().snapshot(), one.budget().snapshot());
    drop(read);
    std::fs::remove_file(copy).unwrap();
    one.sound();
}

#[test]
fn applications_that_come_together_are_like_those_that_come_alone() {
    let (there, log, mut here) = two();
    let accepted = here.store.accept_all(&log[1..]).unwrap();
    assert!(accepted.stopped.is_none());
    let versions: Vec<_> = accepted.applied.iter().map(|one| one.version).collect();
    assert_eq!(versions, [2, 3, 4, 5, 6]);
    assert!(accepted.applied.iter().all(|one| one.budget.version == 6));
    is_in_the_file(&here, 6);
    assert_eq!(serde_json::json!(log_of(&here)), serde_json::json!(log));
    assert_eq!(facts(&here.budget()), facts(&there.budget()));
    assert!(here.store.accept_all(&[]).unwrap().applied.is_empty());
    is_in_the_file(&here, 6);
}

/// What is wrong with a log.
type Spoils = fn(&mut Vec<Logged>);

/// One that does not follow, one that finds another record than it says, and one that SQLite refuses in the
/// middle.
#[test]
fn what_does_not_fit_leaves_those_before_it_and_nothing_of_its_own() {
    let refuse = "CREATE TEMP TRIGGER refuse BEFORE INSERT ON application_rows WHEN new.version = 4
                  BEGIN SELECT RAISE(ABORT, 'refused'); END";
    let gap: Spoils = |log| drop(log.remove(3));
    let other: Spoils = |log| {
        let right = serde_json::to_string(&log[3]).unwrap();
        let wrong = right.replace("2000", "2001");
        assert_ne!(wrong, right);
        log[3] = serde_json::from_str(&wrong).unwrap();
    };
    let none: Spoils = |_| {};
    let ways = [
        ("a gap", gap, ""),
        ("another record", other, ""),
        ("refused", none, refuse),
    ];
    for (what, spoil, sql) in ways {
        let (_there, whole, mut here) = two();
        let mut log = whole.clone();
        spoil(&mut log);
        here.store.connection().execute_batch(sql).unwrap();
        let accepted = here.store.accept_all(&log[1..]).unwrap();
        assert!(accepted.stopped.is_some(), "{what}");
        let versions: Vec<_> = accepted.applied.iter().map(|one| one.version).collect();
        assert_eq!(versions, [2, 3], "{what}");
        assert!(accepted.applied.iter().all(|one| one.budget.version == 3));
        is_in_the_file(&here, 3);
        // What it should have been goes on from there.
        let again = "DROP TRIGGER IF EXISTS refuse";
        here.store.connection().execute_batch(again).unwrap();
        let rest = here.store.accept_all(&whole[3..]).unwrap();
        assert!(rest.stopped.is_none(), "{what}");
        is_in_the_file(&here, 6);
    }
}

/// SQLite goes back by itself in the middle of it, or refuses the commit. Then none of them is there, in the
/// file or in memory.
#[test]
fn what_does_not_get_to_the_disk_leaves_the_budget_of_before() {
    let in_the_middle = "CREATE TEMP TRIGGER cut BEFORE INSERT ON applications WHEN new.version = 4
                         BEGIN SELECT RAISE(ROLLBACK, 'no room'); END";
    let at_the_end = "CREATE TEMP TRIGGER cut AFTER INSERT ON applications WHEN new.version = 3
                      BEGIN UPDATE categories SET group_id = 900; END";
    for sql in [in_the_middle, at_the_end] {
        let (_there, log, mut here) = two();
        let before = here.budget();
        here.store.connection().execute_batch(sql).unwrap();
        let failed = here.store.accept_all(&log[1..]);
        assert!(failed.is_err(), "{failed:?}");
        assert!(Arc::ptr_eq(&here.budget(), &before) || here.budget().version == 1);
        is_in_the_file(&here, 1);
        here.store
            .connection()
            .execute_batch("DROP TRIGGER cut")
            .unwrap();
        let again = here.store.accept_all(&log[1..]).unwrap();
        assert_eq!((again.applied.len(), again.stopped.is_none()), (5, true));
        is_in_the_file(&here, 6);
    }
}
