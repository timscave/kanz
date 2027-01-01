//! A budget to walk in, with a client that follows it as the page does.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Clock, Commands, Door, Limits, Published, Who, token_hash};
use kanz_core::{
    Budget, Change, Date, Id, Loan, LoanKind, Snapshot, TransactionKind, monthly_interest,
};
use kanz_ops::{Code, Problem};
use kanz_store::{Follows, MainServer};
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::inputs::{Rolls, Seen};
use crate::rebuilt::is_built_again_from_its_log;

thread_local! {
    static TELLS: Cell<bool> = const { Cell::new(false) };
}

/// From here on, every call of this test is printed.
pub fn tell() {
    TELLS.set(true);
}

/// Another machine of the owner's.
pub const DEVICE: Caller = Caller {
    door: Door::App,
    who: Who::Device(1_000_001),
};

/// What somebody does to `kanz.db` by hand that leaves the very same in it.
#[derive(Clone, Copy, Debug)]
pub enum Touch {
    /// `touch kanz.db`
    Now,
    /// It gets the time that it was last written at.
    Back,
    /// `cp` of what is in it.
    Copied,
    /// The same, with `cp -p`.
    CopiedBack,
}

impl Touch {
    fn does(self, path: &Path) {
        let before = fs::metadata(path).unwrap().modified().unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        if matches!(self, Self::Copied | Self::CopiedBack) {
            fs::write(path, fs::read(path).unwrap()).unwrap();
        }
        file.set_modified(SystemTime::now()).unwrap();
        if matches!(self, Self::Back | Self::CopiedBack) {
            file.set_modified(before).unwrap();
        }
    }
}

pub struct World {
    pub commands: Arc<Commands>,
    /// What was published and not applied to the page yet.
    heard: Arc<Mutex<Vec<Arc<Published>>>>,
    /// The budget of a client that started once and applied every patch since.
    page: RefCell<Budget>,
    /// The changes that were applied, undone or redone, in order.
    told: RefCell<Vec<Arc<Published>>>,
    /// The changes that were last undone by a balancing change.
    balanced: RefCell<BTreeSet<Id>>,
    folder: tempfile::TempDir,
}

impl Seen for World {
    fn budget(&self) -> Arc<Budget> {
        self.commands.budget()
    }

    fn numbers(&self, table: &str) -> Vec<Id> {
        let store = self.commands.store();
        let sql = format!("SELECT id FROM {table} ORDER BY id DESC");
        let mut ids = store.connection().prepare(&sql).unwrap();
        let ids = ids.query_map([], |row| row.get(0)).unwrap();
        ids.collect::<Result<_, _>>().unwrap()
    }

    fn today(&self) -> Date {
        self.today()
    }
}

/// Which one of a list, however long it turns out to be: as proptest's own `Index`, but one that can be
/// written in a test as it is printed.
#[derive(Clone, Copy, Debug)]
pub struct At(pub u64);

impl At {
    pub fn of(self, length: usize) -> usize {
        let at = (length as u128 * u128::from(self.0)) >> u64::BITS;
        usize::try_from(at).unwrap()
    }
}

pub fn at() -> impl Strategy<Value = At> {
    any::<u64>().prop_map(At)
}

/// The random numbers of one input.
pub fn rolls() -> impl Strategy<Value = Rolls> {
    prop::collection::vec(any::<u8>(), 16)
}

impl World {
    /// Nothing yet, on 5 January 2027.
    pub fn empty() -> Self {
        let first = "2027-01-05".parse().unwrap();
        Self::in_folder(tempfile::tempdir().unwrap(), first)
    }

    /// A copy of the budget of another one, which follows that one.
    pub fn copy_of(main: &Self) -> Self {
        let folder = tempfile::tempdir().unwrap();
        kanz_store::copy_file(main.commands.path(), &folder.path().join("kanz.db")).unwrap();
        let copy = Self::in_folder(folder, main.today());
        let follows = Follows {
            main: MainServer {
                address: "http://100.64.0.10:4765".to_owned(),
                token: "the token of the device".to_owned(),
            },
            last: copy.commands.holds().unwrap().last,
        };
        assert!(copy.commands.follow_main(&follows, 0, "Connected").unwrap());
        copy
    }

    /// A budget that an earlier version of Kanz left, as SQL.
    pub fn of_before(dump: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let file = rusqlite::Connection::open(folder.path().join("kanz.db")).unwrap();
        file.execute_batch(dump).unwrap();
        drop(file);
        let world = Self::in_folder(folder, "2027-01-05".parse().unwrap());
        world.sound();
        world
    }

    fn in_folder(folder: tempfile::TempDir, today: Date) -> Self {
        let clock = Clock::fixed(TimeZone::UTC, 0);
        clock.set(today, 9, 0);
        let path = folder.path().join("kanz.db");
        let commands = Commands::open(&path, clock, Limits::default()).unwrap();
        let hash = token_hash("laptop");
        if commands.device(&hash).is_none() {
            commands.add_device("Laptop", &hash).unwrap();
        }
        Self::with(commands, folder)
    }

    fn with(commands: Commands, folder: tempfile::TempDir) -> Self {
        let mut world = Self {
            commands: Arc::new(commands),
            heard: Arc::default(),
            page: RefCell::default(),
            told: RefCell::default(),
            balanced: RefCell::default(),
            folder,
        };
        world.follows();
        world
    }

    /// A client starts with the budget that is served now, and follows it.
    fn follows(&mut self) {
        let hears = Arc::clone(&self.heard);
        (self.commands).follow(move |one| hears.lock().unwrap().push(one));
        (self.page).replace(Budget::from(self.commands.budget().snapshot()));
        self.commands.new_day().unwrap();
    }

    /// A budget with 10 000.00 in a current account, some in cash, and four categories.
    pub fn started() -> Self {
        let world = Self::empty();
        let make = |name: &str, input: Value| {
            let answer = world.commands.call(name, input, Caller::OWNER);
            answer.unwrap_or_else(|problem| panic!("{name}: {problem}"));
        };
        make(
            "start_budget",
            json!({"currency": "MAD", "account": {"name": "Current", "balance": 10_000}}),
        );
        make(
            "manage_setup",
            json!({"action": "add", "what": "account", "kind": "cash", "name": "Cash", "balance": 500}),
        );
        make(
            "manage_setup",
            json!({"action": "add", "what": "group", "name": "Daily"}),
        );
        for name in ["Food", "Fun", "Camera", "Debt"] {
            make(
                "manage_setup",
                json!({"action": "add", "what": "category", "name": name, "group": "Daily"}),
            );
        }
        world.sound();
        world
    }

    /// The main server is away: what is made from here on is on an `offline.db`.
    pub fn away(&mut self) {
        // What the log brings from now on is not in the budget that is shown.
        self.commands.follow(|_| {});
        self.commands = Arc::new(self.commands.go_offline().unwrap());
        self.follows();
        self.sound();
    }

    /// The main server is back, and nothing waits any more.
    pub fn back(&mut self) {
        let confirmed = self.commands.to_confirmed();
        let offline = std::mem::replace(&mut self.commands, confirmed);
        drop(Arc::into_inner(offline).unwrap().leave_offline());
        self.follows();
        self.sound();
    }

    /// The program ends without a word, and is started again.
    pub fn starts_again(self) -> Self {
        let Self {
            commands,
            told,
            balanced,
            folder,
            ..
        } = self;
        let (today, was_away) = (commands.clock().now().today, commands.is_offline());
        drop(commands);
        let mut again = Self {
            told,
            balanced,
            ..Self::in_folder(folder, today)
        };
        if was_away {
            again.away();
        }
        again
    }

    pub fn today(&self) -> Date {
        self.commands.clock().now().today
    }

    /// Comes back another day. What is due by itself is done.
    pub fn go_to(&self, day: Date) {
        if TELLS.get() {
            eprintln!("on {day}");
        }
        self.commands.clock().set(day, 9, 0);
        self.commands.new_day().unwrap();
        self.sound();
    }

    pub fn wait(&self, days: u8) {
        self.go_to(self.today().plus_days(days.into()).unwrap());
    }

    pub fn call(&self, name: &str, input: Value) -> Result<Value, Problem> {
        self.call_as(Caller::OWNER, name, input)
    }

    pub fn call_as(&self, caller: Caller, name: &str, input: Value) -> Result<Value, Problem> {
        if TELLS.get() {
            eprintln!("{name} {input}");
        }
        let version = self.commands.budget().version;
        let balances = input["choice"] == "balance";
        let answer = self.commands.call(name, input, caller);
        if let ("undo", Ok(answer)) = (name, &answer)
            && let Some(change) = answer["change"].as_i64()
        {
            let mut balanced = self.balanced.borrow_mut();
            if balances {
                balanced.insert(change);
            } else {
                balanced.remove(&change);
            }
        }
        if let Err(problem) = &answer {
            if TELLS.get() {
                eprintln!("  refused: {problem}");
            }
            assert_ne!(problem.code, Code::Internal, "{name}: {problem}");
            assert_eq!(
                self.commands.budget().version,
                version,
                "{name} is refused and writes nothing"
            );
        }
        if self.commands.budget().version != version {
            self.sound();
        }
        answer
    }

    /// Does what cannot be refused.
    pub fn done(&self, name: &str, input: Value) -> Value {
        self.call(name, input)
            .unwrap_or_else(|problem| panic!("{name}: {problem}"))
    }

    pub fn refused(&self, name: &str, input: Value) -> Problem {
        match self.call(name, input) {
            Err(problem) => problem,
            Ok(answer) => panic!("{name} is not refused: {}", answer["did"]),
        }
    }

    /// Writes, takes it back, and puts it back: every figure is as it was before, then as it was
    /// after. Answers with the number of the change.
    pub fn change(&self, name: &str, input: Value) -> Result<Id, Problem> {
        // A balancing change is made anew each time, so only the figures are the same after.
        let balances = input["choice"] == "balance";
        let before = self.figures();
        let answer = self.call(name, input.clone())?;
        let mut after = self.figures();
        let change = answer["change"].as_i64().expect("a change");
        let Some(back) = answer["undo"]["operation"].as_str() else {
            let head = &self.done("get_change", json!({"change": change}))["change"];
            assert_eq!(head["automatic"], true, "a way back from {}", head["did"]);
            return Ok(change);
        };
        let forth = if back == "undo" { "redo" } else { "undo" };
        let was_balanced = name == "redo" && self.balanced.borrow().contains(&change);
        match self.call(back, json!({"change": change})) {
            Ok(_) => {}
            // The balance was lifted, and there is the same choice again.
            Err(problem) if was_balanced => {
                assert_eq!(problem.code, Code::NeedsChoice, "{problem}");
                return Ok(change);
            }
            Err(problem) => panic!("{back} of {name}: {problem}"),
        }
        if was_balanced {
            // Undone for good this time.
            self.done(forth, json!({"change": change}));
            return Ok(change);
        }
        same(&before, &self.figures(), &format!("{back} of {name}"));
        let input = if balances {
            input
        } else {
            json!({"change": change})
        };
        self.done(forth, input);
        let mut again = self.figures();
        if balances {
            forget_transactions(&mut after);
            forget_transactions(&mut again);
        }
        same(&after, &again, &format!("{forth} of {name}"));
        Ok(change)
    }

    /// Everything a person can see but History.
    pub fn figures(&self) -> Value {
        let mut reads = vec![];
        let month = self.today().month();
        for (name, input) in [
            ("get_overview", json!({})),
            ("get_month", json!({"month": month.previous()})),
            ("get_month", json!({"month": month})),
            ("get_month", json!({"month": month.next()})),
            ("list_goals", json!({})),
            ("get_setup", json!({})),
            ("get_settings", json!({})),
            ("find_transactions", json!({"limit": 500})),
            (
                "find_transactions",
                json!({"limit": 500, "show": "deleted"}),
            ),
        ] {
            match self.commands.call(name, input, Caller::OWNER) {
                Ok(answer) => reads.push(answer),
                Err(problem) => assert_eq!(problem.code, Code::NotSetUp, "{name}: {problem}"),
            }
        }
        for loan in self.commands.budget().loans() {
            let input = json!({"loan": loan.account});
            reads.push(
                self.commands
                    .call("get_loan", input, Caller::OWNER)
                    .unwrap(),
            );
        }
        for read in &mut reads {
            // A suggestion, which is kept when what it came from is undone.
            if let Some(titles) = read.get_mut("titles") {
                *titles = Value::Null;
            }
        }
        Value::Array(reads)
    }

    /// Nothing is wrong with the books, and the client that followed holds the same budget.
    pub fn sound(&self) {
        let problems = self.commands.check().unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        let budget = self.commands.budget();
        for account in budget.accounts() {
            let held = budget.balance(account.id);
            assert!(!account.closed || held.is_zero(), "closed with {held:?}");
            if let Some(loan) = budget.loan(account.id) {
                let lent = loan.kind == LoanKind::Lent;
                let owed = if lent { held } else { -held };
                assert!(!owed.is_negative(), "{} is overpaid", account.name);
            }
        }
        self.stands_on_what_is_there();
        let mut page = self.page.borrow_mut();
        for one in self.heard.lock().unwrap().drain(..) {
            assert_eq!(one.version, page.version + 1, "in order, none missing");
            page.apply(&one.patch).unwrap();
            page.version = one.version;
            self.told.borrow_mut().push(one);
        }
        assert_eq!(page.snapshot(), self.commands.budget().snapshot());
    }

    /// No change stands that was made to a record which an undo took away. That undo has to ask first. By the
    /// log alone: an undo did the last that was done to the record, and left nothing of it.
    ///
    /// A balancing transaction is left out, since it also goes with a redo (#351).
    fn stands_on_what_is_there(&self) {
        let store = self.commands.store();
        let sql = "WITH touched AS (
                       SELECT r.entity, r.record_id, r.version, a.change_id, a.kind, r.after
                       FROM application_rows r JOIN applications a ON a.version = r.version
                       WHERE r.entity IN ('transaction', 'account', 'group', 'category')
                   ),
                   gone AS (
                       SELECT last.entity, last.record_id FROM touched last
                       JOIN touched first USING (entity, record_id)
                       WHERE last.kind = 'undo' AND last.after IS NULL AND first.kind <> 'undo'
                           AND last.version = (SELECT max(version) FROM touched
                               WHERE entity = last.entity AND record_id = last.record_id)
                           AND first.version = (SELECT min(version) FROM touched
                               WHERE entity = last.entity AND record_id = last.record_id)
                   )
                   SELECT DISTINCT c.did, gone.entity, gone.record_id FROM gone
                   JOIN touched USING (entity, record_id) JOIN changes c ON c.id = touched.change_id
                   WHERE touched.kind <> 'undo' AND (c.applied
                       -- Undone with a balancing change: that made transactions.
                       OR EXISTS (SELECT 1 FROM touched made
                           WHERE made.entity = 'transaction' AND made.version = c.version
                           AND made.version = (SELECT min(version) FROM touched
                               WHERE entity = 'transaction' AND record_id = made.record_id)))";
        let mut standing = store.connection().prepare(sql).unwrap();
        let standing = standing.query_map([], |row| {
            let (did, entity, id): (String, String, Id) = (row.get(0)?, row.get(1)?, row.get(2)?);
            Ok(format!("{did}: the {entity} {id}"))
        });
        let standing: Vec<_> = standing.unwrap().map(Result::unwrap).collect();
        assert!(
            standing.is_empty(),
            "These stand, and what they changed is gone: {standing:#?}"
        );
    }

    /// Somebody touches `kanz.db`, and then somebody asks, writes or stops Kanz. Nobody is told, and nothing is
    /// taken away.
    ///
    /// Kanz looks for interest that is due once a day, and again when it starts. So a budget that is opened
    /// again is compared before that. Then it may get the interest that is due, as it would without the touch.
    pub fn touched(self, how: Touch, then: u8) -> Self {
        let kept = self.commands.budget().snapshot().facts();
        let folder = self.folder.path();
        if TELLS.get() {
            eprintln!("somebody touches kanz.db: {how:?}, {then}");
        }
        how.does(&folder.join("kanz.db"));
        let backups = folder.join("backups");
        let answer = match then % 4 {
            // Whatever comes next is the first to find out.
            0 => Ok(()),
            1 => self.commands.needs_a_budget(),
            2 => (self.commands)
                .call("get_settings", json!({}), Caller::OWNER)
                .map(drop),
            _ => {
                let assign = json!({"category": "Food", "add": 1, "dry_run": true});
                (self.commands)
                    .call("assign", assign, Caller::OWNER)
                    .map(drop)
            }
        };
        if let Err(why) = answer {
            assert_ne!(why.code, Code::NoBudget, "{why:?}");
        }
        let world = match then {
            ..128 => self,
            128.. => self.opened_again(then < 192, &kept),
        };
        let left = fs::read_dir(backups);
        let left: Vec<_> = (left.into_iter().flatten())
            .map(|one| one.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with("replaced-"))
            .collect();
        assert_eq!(left, Vec::<String>::new(), "nothing is taken away");
        world.sound();
        if then < 128 {
            let budget = world.commands.budget().snapshot().facts();
            assert_eq!(budget, kept, "nothing is lost, and nothing is added");
        } else {
            for one in world.told.borrow().iter() {
                world.is_interest_that_was_due(one);
            }
        }
        world
    }

    /// Holds a change against the rule: the interest of one month on one loan, and nothing else.
    fn is_interest_that_was_due(&self, one: &Published) {
        let [Change::Transaction(added), Change::Loan(loan)] = &one.patch[..] else {
            panic!("only interest is added by itself: {one:?}");
        };
        let (None, Some(added)) = (&added.before, &added.after) else {
            panic!("interest is a new transaction: {added:?}");
        };
        let (Some(before), Some(after)) = (&loan.before, &loan.after) else {
            panic!("the loan was there and stays: {loan:?}");
        };
        let month = added.date.month();
        assert_eq!(added.kind, TransactionKind::Interest);
        assert_eq!(
            (added.account, added.date),
            (before.account, month.first_day())
        );
        assert!(before.interest_through < Some(month) && month <= self.today().month());
        let with_it = Loan {
            interest_through: Some(month),
            ..before.clone()
        };
        assert_eq!(*after, with_it, "nothing else of the loan");
        let owed = -(self.commands.budget()).balance_at(before.account, month.previous());
        assert_eq!(-added.amount, monthly_interest(owed, before.rate));
    }

    /// Kanz stops and starts again. The file has what was `kept`, before anything is asked of it.
    fn opened_again(self, is_closed: bool, kept: &Snapshot) -> Self {
        let Self {
            commands,
            balanced,
            folder,
            ..
        } = self;
        let commands = Arc::into_inner(commands).unwrap();
        let commands = if is_closed {
            commands.close().open().unwrap()
        } else {
            let again = commands.to_open_again();
            drop(commands);
            again.open().unwrap()
        };
        let budget = commands.budget().snapshot().facts();
        assert_eq!(budget, *kept, "nothing is lost");
        Self {
            balanced,
            ..Self::with(commands, folder)
        }
    }

    /// The changes that were applied, undone or redone since this was last asked, in order.
    pub fn told(&self) -> Vec<Arc<Published>> {
        self.told.take()
    }

    /// Opened again, the file holds the budget that was in memory. And another machine that has only
    /// its log builds the same file.
    pub fn opens_the_same(self) {
        let kept = self.commands.budget().snapshot().facts();
        drop(self.commands);
        let clock = Clock::fixed(TimeZone::UTC, 0);
        let path = self.folder.path().join("kanz.db");
        let again = Commands::open(&path, clock, Limits::default()).unwrap();
        assert_eq!(again.budget().snapshot().facts(), kept);
        drop(again);
        is_built_again_from_its_log(&path);
    }

    /// An account of the setup, by its name.
    pub fn account(&self, name: &str) -> Value {
        self.done("get_setup", json!({}))["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|one| one["name"] == name)
            .cloned()
            .unwrap()
    }

    /// A transaction, deleted or not.
    pub fn transaction(&self, id: Id) -> Value {
        ["all", "deleted"]
            .into_iter()
            .flat_map(|show| {
                let found = self.done("find_transactions", json!({"limit": 500, "show": show}));
                found["transactions"].as_array().unwrap().clone()
            })
            .find(|one| one["id"] == id)
            .unwrap_or_else(|| panic!("no transaction {id}"))
    }

    pub fn ready(&self) -> i64 {
        milli(&self.done("get_overview", json!({}))["ready_to_assign"])
    }
}

pub fn milli(amount: &Value) -> i64 {
    amount["milli"].as_i64().unwrap()
}

fn forget_transactions(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                match name.as_str() {
                    "transactions" | "needs_category" => *field = Value::Null,
                    _ => forget_transactions(field),
                }
            }
        }
        Value::Array(values) => values.iter_mut().for_each(forget_transactions),
        _ => {}
    }
}

/// Compares two reads and says where they part, since a whole one fills the screen.
pub fn same(one: &Value, other: &Value, when: &str) {
    fn parts(one: &Value, other: &Value, path: &str) -> Option<String> {
        let within = |keys: Vec<String>, get: &dyn Fn(&Value, &str) -> Value| {
            keys.iter()
                .find_map(|key| parts(&get(one, key), &get(other, key), &format!("{path}/{key}")))
        };
        match (one, other) {
            _ if one == other => None,
            (Value::Object(some), Value::Object(_)) => {
                within(some.keys().cloned().collect(), &|value, key| {
                    value[key].clone()
                })
            }
            (Value::Array(some), Value::Array(others)) if some.len() == others.len() => within(
                (0..some.len()).map(|at| at.to_string()).collect(),
                &|value, key| value[key.parse::<usize>().unwrap()].clone(),
            ),
            _ => Some(format!("{path}: {one} became {other}")),
        }
    }
    if let Some(part) = parts(one, other, "") {
        panic!("{when} is not exact: {part}");
    }
}
