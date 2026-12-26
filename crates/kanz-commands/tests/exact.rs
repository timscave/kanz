//! What a write meant when it was asked for, whatever the budget is called by the time it is made
//! (R18 and R27 in `docs/architecture/sync.md`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use jiff::tz::TimeZone;
use kanz_commands::{ALL, Caller, Clock, Commands, DATA_FORMAT, Door, Limits, Who, sample};
use kanz_core::Id;
use kanz_ops::{Code, Problem};
use kanz_store::{Logged, open_reader, whole_after};
use serde_json::{Value, json};
use tempfile::TempDir;

/// 15 December 2026, at 09:12.
const NOW: i64 = 1_797_325_920;

const DEVICE: Caller = Caller {
    door: Door::App,
    who: Who::Device(1_000_001),
};

struct Machine {
    commands: Commands,
    path: PathBuf,
}

impl Machine {
    /// The budget of a file.
    fn with(file: &Path, folder: &TempDir, name: &str) -> Self {
        let path = folder.path().join(name).join("kanz.db");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        kanz_store::copy_file(file, &path).unwrap();
        let clock = Clock::fixed(TimeZone::UTC, NOW);
        let commands = Commands::open(&path, clock, Limits::default()).unwrap();
        commands.add_device("Laptop", &"0".repeat(64)).unwrap();
        Self { commands, path }
    }

    fn call(&self, name: &str, input: &Value) -> Result<Value, Problem> {
        self.commands.call(name, input.clone(), Caller::OWNER)
    }

    fn done(&self, name: &str, input: &Value) -> Value {
        self.call(name, input)
            .unwrap_or_else(|problem| panic!("{name} {input}: {problem}"))
    }

    /// What the log has of the last write.
    fn last(&self) -> Logged {
        let after = self.commands.budget().version - 1;
        let file = open_reader(&self.path).unwrap();
        whole_after(&file, after).unwrap().pop().unwrap()
    }

    fn transaction(&self, title: &str) -> Id {
        let found = self.done("find_transactions", &json!({"text": title, "limit": 1}));
        found["transactions"][0]["id"].as_i64().unwrap()
    }

    /// The names of the accounts, groups and categories.
    fn names(&self) -> BTreeMap<(&'static str, Id), String> {
        let budget = self.commands.budget();
        let accounts = budget.accounts().into_iter();
        let groups = budget.groups().into_iter();
        let categories = budget.categories().into_iter();
        let accounts = accounts.map(|one| (("account", one.id), one.name.clone()));
        let groups = groups.map(|one| (("group", one.id), one.name.clone()));
        let categories = categories.map(|one| (("category", one.id), one.name.clone()));
        accounts.chain(groups).chain(categories).collect()
    }
}

fn input_of(logged: &Logged) -> Value {
    serde_json::from_str(logged.input.as_ref().unwrap().get()).unwrap()
}

/// The records a write changed, before and after, with the names they had in another budget.
fn changed(logged: &Logged, names: Option<(&Names, &Names)>) -> Vec<Value> {
    let rows = logged.rows.iter();
    let rows = rows.map(|row| serde_json::to_value(row).unwrap());
    rows.map(|mut row| {
        let entity = row["entity"].as_str().unwrap().to_owned();
        for side in ["before", "after"] {
            let Some((here, there)) = names else { break };
            let record = &mut row[side];
            let is_named = |(what, id): &(&str, Id)| *what == entity && record["id"] == *id;
            let Some(key) = here.keys().find(|key| is_named(key)) else {
                continue;
            };
            if record["name"] == here[key] {
                record["name"] = json!(there[key]);
            }
        }
        row
    })
    .collect()
}

type Names = BTreeMap<(&'static str, Id), String>;

/// The budget before the writes, and the same one after every name went to another record and
/// numbers are written in another way.
struct Two {
    before: PathBuf,
    renamed: PathBuf,
    folder: TempDir,
}

impl Two {
    /// It takes a while to make, so the tests that run at the same time share one.
    fn get() -> Arc<Self> {
        static MADE: Mutex<Weak<Two>> = Mutex::new(Weak::new());
        let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
        made.upgrade().unwrap_or_else(|| {
            let two = Arc::new(make_two());
            *made = Arc::downgrade(&two);
            two
        })
    }

    /// Another machine with the budget before the writes.
    fn machine(&self, name: &str) -> Machine {
        Machine::with(&self.before, &self.folder, name)
    }
}

fn make_two() -> Two {
    let folder = tempfile::tempdir().unwrap();
    let seed = folder.path().join("seed.db");
    drop(sample::seed(&seed, TimeZone::UTC).unwrap());
    let before = Machine::with(&seed, &folder, "before");
    before.done("update_settings", &json!({"numbers": "1,234.56"}));
    // For what brings something back.
    let parking = before.transaction("Parking");
    before.done("delete_transaction", &json!({ "transaction": parking }));
    before.done("assign", &json!({"category": "Fuel", "add": 5}));
    before.done("undo", &json!({}));
    before.done("assign", &json!({"category": "Fuel", "add": 7}));

    let after = Machine::with(&before.path, &folder, "after");
    let names = after.names();
    let rename = |(what, id): &(&str, Id), name: &str| {
        let input = json!({"action": "rename", "what": what, "target": id, "name": name});
        after.done("manage_setup", &input);
    };
    for (at, key) in names.keys().enumerate() {
        rename(key, &format!("Away {at}"));
    }
    for what in ["account", "group", "category"] {
        let all: Vec<_> = names
            .iter()
            .filter(|((kind, _), _)| *kind == what)
            .collect();
        for (at, (key, _)) in all.iter().enumerate() {
            // Two categories may have one name, in two groups. So may these.
            let name = all[(at + 1) % all.len()].1;
            rename(key, name);
        }
    }
    after.done("update_settings", &json!({"numbers": "1.234,56"}));
    Two {
        before: before.path,
        renamed: after.path,
        folder,
    }
}

/// Inputs as a person or an assistant writes them: names, texts, and with as much left out as may be.
fn inputs(on: &Machine) -> Vec<(&'static str, Value)> {
    let market = on.transaction("Marché central");
    let pharmacy = on.transaction("Pharmacie Atlas");
    let coffee = on.transaction("Café du coin");
    let deleted = on.done("find_transactions", &json!({"show": "deleted"}));
    let deleted = &deleted["transactions"][0]["id"];
    let add = |input: Value| ("add_transaction", input);
    let edit = |input: Value| ("edit_transaction", input);
    let setup = |input: Value| ("manage_setup", input);
    let goal = |input: Value| ("set_goal", input);
    vec![
        add(json!({"amount": "1,200", "title": " Marché  central", "account": "Cash"})),
        add(json!({"amount": "1,200+35.50", "direction": "received", "account": "current"})),
        add(json!({"amount": 12.5, "title": "Never before", "account": "cash"})),
        add(json!({"amount": 12, "title": "Marché central", "account": "cash", "category": null})),
        add(json!({"amount": 12, "account": "cash", "category": "Ready to assign"})),
        add(
            json!({"amount": 12, "account": "cash", "category": "Everyday: fuel",
                   "date": "2026-11-30"}),
        ),
        add(
            json!({"amount": "1,300", "account": "Cash", "title": "Marché central", "splits": [
                {"category": "Groceries", "amount": "1,000.25"},
                {"amount": "499.75", "memo": "What was it?"},
                {"category": "fuel", "amount": "-200"},
            ]}),
        ),
        add(json!({"amount": "1,300", "account": "Family loan", "direction": "received"})),
        edit(
            json!({"transaction": market, "amount": "1,250", "category": "Household",
                    "account": "Current account"}),
        ),
        edit(json!({"transaction": pharmacy, "category": "pharmacy"})),
        edit(json!({"transaction": coffee, "title": "", "category": null})),
        edit(json!({"transaction": coffee, "splits": [
            {"category": "Eating out", "amount": 60}, {"category": "Household", "amount": "4.0"}
        ]})),
        ("delete_transaction", json!({ "transaction": market })),
        ("restore_transaction", json!({ "transaction": deleted })),
        (
            "set_category",
            json!({"transactions": [market, pharmacy], "category": "household"}),
        ),
        (
            "transfer",
            json!({"from": "current", "to": "Cash", "amount": "1,000"}),
        ),
        // Out of the category of the loan.
        (
            "transfer",
            json!({"from": "current", "to": "Family loan", "amount": "1,000"}),
        ),
        (
            "transfer",
            json!({"from": "Lent to a friend", "to": "Cash", "amount": "1,000"}),
        ),
        (
            "transfer",
            json!({"from": "Cash", "to": "Lent to a friend", "amount": 10,
                            "category": "Charity"}),
        ),
        (
            "assign",
            json!({"category": "groceries", "amount": "1,200"}),
        ),
        (
            "assign",
            json!({"category": "Groceries", "add": "-1,200/2", "month": "2027-01"}),
        ),
        ("assign", json!({"category": "Fuel", "like": "last_month"})),
        ("assign", json!({"like": "nothing"})),
        (
            "move_money",
            json!({"from": "Ready to assign", "to": "groceries", "amount": "1,100"}),
        ),
        (
            "move_money",
            json!({"from": "Vacation", "to": "ready to assign", "amount": 1.5}),
        ),
        ("fund_targets", json!({})),
        (
            "fund_targets",
            json!({"categories": ["Car insurance", "Domains"]}),
        ),
        ("cover_overspending", json!({})),
        ("cover_overspending", json!({"from": "Vacation"})),
        goal(json!({"category": "Groceries", "amount": "3,500"})),
        goal(json!({"category": "Skiing", "group": "Kids", "amount": "1,500", "by": "2027-05"})),
        goal(json!({"category": "Vacation", "by": "2027-10"})),
        goal(json!({"category": "Vacation", "paused": true})),
        goal(json!({"category": "Vacation", "remove": true})),
        goal(json!({"category": "Fuel", "kind": "payment", "loan": "Car loan"})),
        ("pin_category", json!({"category": "Doctor"})),
        (
            "set_note",
            json!({"category": "Doctor", "text": "1,200 a year"}),
        ),
        ("set_note", json!({"text": "A dear month"})),
        (
            "reconcile",
            json!({"account": "cash", "balance": "1,850.5", "adjust": true}),
        ),
        ("record_loan_payment", json!({"loan": "Car loan"})),
        (
            "record_loan_payment",
            json!({"loan": "lent", "amount": "1,000", "account": "Cash"}),
        ),
        (
            "set_loan",
            json!({"loan": "Car loan", "payment": "1,500", "rate": "7.25",
                            "original": "80,000", "category": "Fuel"}),
        ),
        setup(
            json!({"action": "add", "what": "account", "name": "Travel card", "kind": "current",
                     "balance": "1,200"}),
        ),
        setup(
            json!({"action": "add", "what": "account", "name": "Kitchen", "balance": "12,000",
                     "loan": {"kind": "interest", "rate": "6.5", "payment": "1,100",
                              "category": "Furniture"}}),
        ),
        setup(json!({"action": "add", "what": "group", "name": "Sports"})),
        setup(json!({"action": "add", "what": "category", "name": "Sports", "group": "Kids"})),
        setup(json!({"action": "rename", "what": "category", "target": "Fuel", "name": "Petrol"})),
        setup(
            json!({"action": "move", "what": "category", "target": "Fuel", "group": "Car",
                     "position": 0}),
        ),
        setup(json!({"action": "move", "what": "account", "target": "Savings", "position": 0})),
        setup(json!({"action": "hide", "what": "group", "target": "Kids"})),
        setup(json!({"action": "delete", "what": "group", "target": "Kids", "into": "Home"})),
        setup(
            json!({"action": "delete", "what": "category", "target": "Fuel",
                     "into": "Maintenance"}),
        ),
        setup(
            json!({"action": "merge", "what": "category", "target": "Family loan",
                     "into": "Charity"}),
        ),
        (
            "update_settings",
            json!({"week_starts": "sunday", "currency": "eur"}),
        ),
        ("undo", json!({})),
        ("redo", json!({})),
    ]
}

/// The exact input, as another machine of the owner's sends it.
fn sent(input: &Value) -> Value {
    let mut sent = input.clone();
    sent["made_at"] = json!(NOW - 60);
    sent["made_on"] = json!("2026-12-15");
    sent
}

/// Runs a part of the work on each of a few threads.
fn beside<T: Sync>(all: &[T], run: impl Fn(&T) + Sync) {
    let next = Mutex::new(all.iter());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(one) = { next.lock().unwrap().next() } {
                    run(one);
                }
            });
        }
    });
}

/// R18: the exact input plans the same change as what the caller sent, also after each name stands
/// for another record and `1,200` is another amount. It is the one that the log has.
#[test]
fn an_exact_input_means_the_same_on_another_budget() {
    let two = Two::get();
    let all = inputs(&two.machine("to look"));
    let told: Vec<&str> = all.iter().map(|(name, _)| *name).collect();
    for operation in ALL.iter().filter(|one| one.writes()) {
        let name = operation.name();
        // It is before every name there could be.
        assert!(told.contains(&name) || name == "start_budget", "{name}");
    }
    let all: Vec<_> = all.into_iter().enumerate().collect();
    beside(&all, |(at, (name, input))| {
        let here = two.machine(&format!("here {at}"));
        let there = Machine::with(&two.renamed, &two.folder, &format!("there {at}"));
        let names = (&there.names(), &here.names());
        assert_ne!(names.0, names.1);
        here.done(name, input);
        let mine = here.last();
        assert_eq!(mine.format, Some(DATA_FORMAT), "{name} {input}");
        let exact = input_of(&mine);
        there
            .commands
            .call(name, sent(&exact), DEVICE)
            .unwrap_or_else(|problem| panic!("{name} {input}, exact {exact}: {problem}"));
        let theirs = there.last();
        let about = format!("{name} {input}, exact {exact}");
        assert_eq!(input_of(&theirs), exact, "{about}: it is exact already");
        let (mut mine, mut theirs) = (changed(&mine, None), changed(&theirs, Some(names)));
        if *name == "update_settings" {
            for row in mine.iter_mut().chain(&mut theirs) {
                row["before"]["numbers"].take();
                row["after"]["numbers"].take();
            }
        }
        assert_eq!(mine, theirs, "{about}");
        assert!(there.commands.check().unwrap().is_empty(), "{about}");
    });
}

/// The balance of the first account is read in the format that is chosen with it.
#[test]
fn a_budget_starts_from_an_exact_input() {
    let folder = tempfile::tempdir().unwrap();
    let start = |name: &str, input: Value| {
        let path = folder.path().join(name).join("kanz.db");
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        let clock = Clock::fixed(TimeZone::UTC, NOW);
        let commands = Commands::open(&path, clock, Limits::default()).unwrap();
        let machine = Machine { commands, path };
        machine.done("start_budget", &input);
        machine.last()
    };
    let asked = json!({
        "currency": "mad", "numbers": "1.234,56", "account": {"name": "Cash", "balance": "1.200,5"},
    });
    let first = start("first", asked);
    let exact = input_of(&first);
    assert_eq!(exact["account"]["balance"], 1200.5);
    assert_eq!(changed(&start("again", exact), None), changed(&first, None));
}

/// What was looked up is told to whoever asked, and what is exact looks nothing up.
#[test]
fn an_exact_input_has_what_was_looked_up() {
    let two = Two::get();
    let on = two.machine("looked up");
    let id = |what: &str, name: &str| {
        let names = on.names();
        let found = names
            .iter()
            .find(|(key, one)| key.0 == what && *one == name);
        found.unwrap().0.1
    };
    let exact = |name: &str, input: Value| {
        let answer = on.done(name, &input);
        (answer["effect"]["notes"].clone(), input_of(&on.last()))
    };
    let cash = id("account", "Cash");
    let shopping = json!({"amount": "1,200", "title": "Marché central", "account": "cash"});
    let (notes, input) = exact("add_transaction", shopping);
    assert_eq!(notes, json!(["Groceries is where the last one went."]));
    let groceries = id("category", "Groceries");
    assert_eq!(
        input,
        json!({
            "amount": 1200, "direction": "spent", "account": cash, "title": "Marché central",
            "category": groceries,
        })
    );
    let (notes, _) = exact("add_transaction", input);
    assert_eq!(notes, json!([]));
    // Nothing is known of it, and Ready to assign is no category.
    let new = json!({"amount": 5, "title": "Never before", "account": cash});
    assert_eq!(exact("add_transaction", new).1["category"], Value::Null);
    let income = json!({"amount": 5, "direction": "received", "account": cash});
    assert_eq!(exact("add_transaction", income).1["category"], 0);

    let (_, input) = exact("record_loan_payment", json!({"loan": "Car loan"}));
    let current = id("account", "Current account");
    let loan = id("account", "Car loan");
    assert_eq!(
        input,
        json!({"loan": loan, "amount": 1450, "account": current})
    );
    // Undo is about what was the latest here, whatever comes later.
    let payment = on.last().change.id;
    let undo = exact("undo", json!({})).1;
    assert_eq!(undo, json!({ "change": payment }));
    let redo = exact("redo", json!({})).1;
    assert_eq!(redo, json!({ "change": payment }));
    // A day and a month that were left out stay out.
    let (_, input) = exact("assign", json!({"category": "Groceries", "add": "1.50"}));
    assert_eq!(input, json!({"category": groceries, "add": 1.5}));
    // What the operation does not look at is not looked up.
    let add = json!({"action": "add", "what": "group", "name": "Sports", "group": "Nowhere",
                     "into": "Nowhere", "target": "Nowhere", "balance": "none"});
    let (_, input) = exact("manage_setup", add);
    assert_eq!(
        input,
        json!({"action": "add", "what": "group", "name": "Sports"})
    );
}

/// R27: the code says that the budget is as the change would leave it. Whatever is asked a second
/// time finds it so.
#[test]
fn nothing_is_left_to_do_when_it_is_done() {
    let two = Two::get();
    let on = two.machine("done");
    let nothing_left = |name: &str, input: Value| {
        let before = on.commands.budget();
        let problem = on.call(name, &input).unwrap_err();
        assert_eq!(problem.code, Code::NothingToDo, "{name} {input}: {problem}");
        assert_eq!(on.commands.budget().version, before.version);
        let mut dry = input.clone();
        dry["dry_run"] = json!(true);
        assert_eq!(on.call(name, &dry).unwrap_err(), problem, "{name} {input}");
    };
    let twice = |name: &str, input: Value| {
        on.done(name, &input);
        nothing_left(name, input);
    };
    let market = on.transaction("Marché central");
    let coffee = on.transaction("Café du coin");
    let setup = |input: Value| twice("manage_setup", input);
    twice(
        "edit_transaction",
        json!({"transaction": market, "amount": "1,250"}),
    );
    twice("delete_transaction", json!({ "transaction": market }));
    let change = on.last().change.id;
    twice("restore_transaction", json!({ "transaction": market }));
    nothing_left("edit_transaction", json!({ "transaction": market }));
    twice(
        "set_category",
        json!({"transactions": [market, coffee], "category": "Fuel"}),
    );
    twice("assign", json!({"category": "Fuel", "amount": 100}));
    twice("assign", json!({"category": "Fuel", "like": "last_month"}));
    twice(
        "cover_overspending",
        json!({"category": "Eating out", "from": "Vacation"}),
    );
    twice("cover_overspending", json!({}));
    twice("assign", json!({"like": "last_month"}));
    twice("fund_targets", json!({"categories": ["Domains"]}));
    twice("assign", json!({"like": "nothing"}));
    twice("set_goal", json!({"category": "Doctor", "amount": 100}));
    twice("set_goal", json!({"category": "Doctor", "remove": true}));
    twice("pin_category", json!({"category": "Doctor"}));
    twice(
        "pin_category",
        json!({"category": "Doctor", "pinned": false}),
    );
    twice(
        "set_note",
        json!({"category": "Doctor", "text": "Once a year"}),
    );
    twice("set_note", json!({"text": "A dear month"}));
    twice(
        "reconcile",
        json!({"account": "Savings", "balance": 9, "adjust": true}),
    );
    twice("set_loan", json!({"loan": "Car loan", "payment": "1,500"}));
    twice("update_settings", json!({"currency": "EUR"}));
    let category = |action: &str| json!({"action": action, "what": "category", "target": "Doctor"});
    setup(category("hide"));
    setup(category("show"));
    setup(category("move"));
    let group = |action: &str| json!({"action": action, "what": "group", "target": "Kids"});
    setup(group("hide"));
    setup(group("show"));
    setup(json!({"action": "rename", "what": "account", "target": 1, "name": "Purse"}));
    twice("undo", json!({ "change": change + 1 }));
    twice("redo", json!({ "change": change + 1 }));
}

/// R27: a change that cannot do what it was made for is a plain refusal.
#[test]
fn what_cannot_be_done_is_not_done_already() {
    let two = Two::get();
    let on = two.machine("cannot");
    let refused = |name: &str, input: Value| {
        let problem = on.call(name, &input).unwrap_err();
        assert_ne!(problem.code, Code::NothingToDo, "{name} {input}: {problem}");
        problem.message
    };
    on.done(
        "record_loan_payment",
        &json!({"loan": "Lent", "amount": "3,000"}),
    );
    let again = refused(
        "record_loan_payment",
        json!({"loan": "Lent", "amount": "3,000"}),
    );
    assert_eq!(again, "Lent to a friend is paid off.");
    // Split over Groceries and Household, and beside one that is there already.
    let split = on.transaction("Supermarché");
    let market = on.transaction("Marché central");
    let transfer = on.done(
        "transfer",
        &json!({"from": "Current", "to": "Cash", "amount": 5}),
    );
    for all in [
        json!([split]),
        json!([split, market]),
        json!([transfer["record"], market]),
    ] {
        let input = json!({"transactions": all, "category": "Groceries"});
        let said = refused("set_category", input);
        assert_eq!(said, "None of them can be put in Groceries.");
    }
    on.done("assign", &json!({"category": "Vacation", "add": "90,000"}));
    let nothing = refused("fund_targets", json!({}));
    assert_eq!(nothing, "There is nothing ready to assign.");
    // The category would not be there.
    let new = json!({"category": "Skiing", "group": "Kids", "remove": true});
    refused("set_goal", new);
    refused("start_budget", json!({"currency": "MAD"}));
}
