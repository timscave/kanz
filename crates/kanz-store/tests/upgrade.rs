//! A budget file of a release that is out is brought up to this one, with the same figures and
//! every change that can be taken back.

use kanz_core::{Date, Id, Money, Month};
use kanz_store::{Act, How, Store, StoreError};

/// The numbers of the records in the file.
const CURRENT: Id = 1;
const CASH: Id = 3;
const GROCERIES: Id = 6;
const EATING_OUT: Id = 7;

/// The changes in the file: what they did is in their words.
const ADDED_MARKET: Id = 8;
const MARKED: Id = 12;
const CHANGED_BAKERY: Id = 13;
const UNMARKED: Id = 16;
const RECONCILED_CASH: Id = 19;
const ADDED_MEMO: Id = 22;
const RENAMED_MARKET: Id = 23;
const MERGED_KIOSK: Id = 24;

struct Upgraded {
    store: Store,
    _folder: tempfile::TempDir,
}

impl Upgraded {
    fn from_0_1_0() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kanz.db");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(include_str!("files/budget-0.1.0.sql"))
            .unwrap();
        let store = Store::open(&path).unwrap();
        Self {
            store,
            _folder: folder,
        }
    }

    fn balance(&self, account: Id) -> Money {
        self.store.budget().balance(account)
    }

    fn available(&self, category: Id) -> Money {
        let december: Month = "2026-12".parse().unwrap();
        let budget = self.store.budget();
        budget.category_month(category, december).available
    }

    /// The titles there are, by the numbers of the transactions.
    fn titles(&self) -> Vec<(Id, String)> {
        let connection = self.store.connection();
        let mut select = connection
            .prepare("SELECT id, title FROM transactions WHERE title <> '' ORDER BY id")
            .unwrap();
        let rows = select.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.unwrap().map(Result::unwrap).collect()
    }

    fn title(&self, transaction: Id) -> String {
        let mut titles = self.titles().into_iter();
        let of_this = titles.find(|(id, _)| *id == transaction);
        of_this.map(|(_, title)| title).unwrap_or_default()
    }

    fn undo(&mut self, change: Id, how: How) -> Result<(), StoreError> {
        self.store.undo(change, how, &Act::default()).map(|_| ())
    }

    fn sound(&self) {
        let report = self.store.check().unwrap();
        assert_eq!(report.problems, Vec::<String>::new());
    }
}

fn units(amount: i64) -> Money {
    Money::from_milli(amount * 1000)
}

#[test]
fn a_budget_of_0_1_0_keeps_its_figures() {
    let one = Upgraded::from_0_1_0();
    one.sound();
    // The balances count what 0.1.0 said was not cleared.
    assert_eq!(one.balance(CURRENT), units(4590));
    assert_eq!(one.balance(CASH), units(300));
    assert_eq!(one.available(GROCERIES), units(600));
    assert_eq!(one.available(EATING_OUT), units(210));

    let budget = one.store.budget();
    let account = budget.account(CASH).unwrap();
    let day: Date = "2026-12-15".parse().unwrap();
    assert_eq!((account.reconciled, account.matched), (Some(day), None));
}

#[test]
fn the_changes_of_0_1_0_can_be_taken_back() {
    let mut one = Upgraded::from_0_1_0();
    // 0.1.0 locked this one when its account was reconciled.
    one.undo(ADDED_MEMO, How::Alone).unwrap();
    one.undo(ADDED_MARKET, How::Alone).unwrap();
    assert_eq!(one.balance(CURRENT), units(4710));
    one.sound();
    one.store.redo(ADDED_MARKET, &Act::default()).unwrap();
    assert_eq!(one.balance(CURRENT), units(4590));

    one.undo(CHANGED_BAKERY, How::Alone).unwrap();
    assert_eq!(one.available(EATING_OUT), units(215));
    one.sound();

    // The adjustment goes with its reconcile.
    one.undo(RECONCILED_CASH, How::Alone).unwrap();
    assert_eq!(one.balance(CASH), units(310));
    let budget = one.store.budget();
    assert_eq!(budget.account(CASH).unwrap().reconciled, None);
    one.sound();
}

#[test]
fn what_only_marked_a_transaction_stays_in_history_and_changes_nothing() {
    let mut one = Upgraded::from_0_1_0();
    let before = one.store.budget().snapshot();
    assert_eq!(one.store.dependents(MARKED).unwrap().len(), 0);
    one.undo(MARKED, How::Alone).unwrap();
    // This one was undone in 0.1.0.
    one.store.redo(UNMARKED, &Act::default()).unwrap();
    let mut after = one.store.budget().snapshot();
    after.version = before.version;
    assert_eq!(after, before);
    one.sound();
}

#[test]
fn the_payee_and_the_memo_become_the_title() {
    let mut one = Upgraded::from_0_1_0();
    let titles = one.titles();
    let titles: Vec<_> = titles.iter().map(|(id, title)| (*id, &**title)).collect();
    assert_eq!(
        titles,
        [
            (9, "Central market: Fruit for the week"),
            (11, "Bakery: Bread"),
            (12, "Central market"),
            // Its memo said what its payee did.
            (16, "Bakery"),
            (18, "Central market"),
            (19, "For the bakery"),
            (20, "For the bakery"),
        ]
    );
    let budget = one.store.budget();
    let last = budget.last_use("central market").unwrap();
    assert_eq!((last.transaction, last.category), (18, Some(GROCERIES)));
    let mixed = budget.last_use("bakery").unwrap();
    assert_eq!((mixed.transaction, mixed.category), (16, None));

    one.undo(ADDED_MEMO, How::Alone).unwrap();
    assert_eq!(one.title(9), "Central market");
    // A payee that was joined with another had its name on its transactions until then.
    one.undo(MERGED_KIOSK, How::Alone).unwrap();
    assert_eq!(one.title(16), "Kiosk");
    let titles = one.titles();
    one.undo(RENAMED_MARKET, How::Alone).unwrap();
    assert_eq!(one.titles(), titles);
    one.sound();
}
