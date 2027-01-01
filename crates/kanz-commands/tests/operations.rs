//! The operations as every door calls them: what they refuse, what they answer, and that nothing
//! they do is a dead end.

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Clock, Commands, Door, Limit, Limits, Who, sample};
use kanz_core::{Date, Money};
use kanz_ops::{Code, Problem};
use serde_json::{Value, json};

struct Budget {
    commands: Commands,
    _folder: tempfile::TempDir,
}

impl Budget {
    fn sample() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
        Self {
            commands,
            _folder: folder,
        }
    }

    fn empty() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let clock = Clock::fixed(TimeZone::UTC, 0);
        clock.set("2026-12-15".parse().unwrap(), 9, 0);
        let commands =
            Commands::open(&folder.path().join("kanz.db"), clock, Limits::default()).unwrap();
        Self {
            commands,
            _folder: folder,
        }
    }

    /// Somebody who is connected.
    fn caller(&self, kind: &str) -> Caller {
        let id = self.commands.connect(kind, kind).unwrap().id;
        let (door, who) = match kind {
            "mcp" => (Door::Mcp, Who::Assistant(id)),
            "device" => (Door::Api, Who::Device(id)),
            _ => (Door::Api, Who::Script(id)),
        };
        Caller { door, who }
    }

    /// 10 000.00 in a current account, and the categories Food, Fun and Debt.
    fn small() -> Self {
        let budget = Self::empty();
        budget.done(
            "start_budget",
            json!({"currency": "MAD", "account": {"name": "Current", "balance": 10_000}}),
        );
        budget.setup(json!({"action": "add", "what": "group", "name": "Daily"}));
        for name in ["Food", "Fun", "Debt"] {
            let category = json!({
                "action": "add", "what": "category", "name": name, "group": "Daily"
            });
            budget.setup(category);
        }
        budget
    }

    /// Kanz stops, and starts again on the same day.
    fn starts_again(self) -> Self {
        let Self { commands, _folder } = self;
        let (path, today) = (commands.path().to_owned(), commands.clock().now().today);
        drop(commands);
        let clock = Clock::fixed(TimeZone::UTC, 0);
        clock.set(today, 9, 0);
        let commands = Commands::open(&path, clock, Limits::default()).unwrap();
        Self { commands, _folder }
    }

    /// Changes the setup, and answers with the number of the change.
    fn setup(&self, input: Value) -> i64 {
        change(&self.done("manage_setup", input))
    }

    fn undo(&self, change: i64) -> Value {
        self.done("undo", json!({ "change": change }))
    }

    /// Goes on to another day, on which something is asked.
    fn go_to(&self, day: &str) {
        self.commands.clock().set(day.parse().unwrap(), 9, 0);
        self.done("get_overview", json!({}));
    }

    fn owed(&self, loan: &str) -> String {
        text(&self.done("get_loan", json!({ "loan": loan }))["loan"]["owed"])
    }

    fn call(&self, name: &str, input: Value) -> Result<Value, Problem> {
        let answer = self.commands.call(name, input, Caller::OWNER);
        let problems = self.commands.check().unwrap();
        assert!(problems.is_empty(), "after {name}: {problems:?}");
        answer
    }

    fn done(&self, name: &str, input: Value) -> Value {
        self.call(name, input)
            .unwrap_or_else(|problem| panic!("{name}: {problem}"))
    }

    fn refused(&self, name: &str, input: Value) -> Problem {
        let before = self.commands.budget().version;
        let problem = self.call(name, input).unwrap_err();
        assert_eq!(
            self.commands.budget().version,
            before,
            "a refusal writes nothing"
        );
        problem
    }

    fn available(&self, category: &str) -> i64 {
        let one = self.done("get_category", json!({ "category": category }));
        one["category"]["available"]["milli"].as_i64().unwrap() / 1000
    }

    fn ready(&self) -> i64 {
        self.done("get_overview", json!({}))["ready_to_assign"]["milli"]
            .as_i64()
            .unwrap()
            / 1000
    }

    fn balance(&self, account: &str) -> String {
        let setup = self.done("get_setup", json!({}));
        let all = setup["accounts"].as_array().unwrap();
        let one = all.iter().find(|one| one["name"] == account).unwrap();
        text(&one["balance"])
    }
}

fn change(result: &Value) -> i64 {
    result["change"].as_i64().unwrap()
}

fn text(value: &Value) -> String {
    value["text"]
        .as_str()
        .unwrap_or_default()
        .replace('\u{202f}', " ")
}

fn did(result: &Value) -> String {
    result["did"].as_str().unwrap().replace('\u{202f}', " ")
}

fn said_left(result: &Value) -> String {
    let leaves = result["leaves"].as_str().unwrap_or_default();
    leaves.replace('\u{202f}', " ")
}

fn said(problem: &Problem) -> String {
    problem.to_string().replace('\u{202f}', " ")
}

#[test]
fn a_write_says_what_it_did_and_how_to_take_it_back() {
    let budget = Budget::sample();
    let result = budget.done(
        "move_money",
        json!({"from": "vacation", "to": "eating out", "amount": 120, "patch": true}),
    );
    assert_eq!(did(&result), "Moved 120.00 from Vacation to Eating out");
    assert_eq!(
        said_left(&result),
        "Leaves 6 080.00 in Vacation and 0.00 in Eating out."
    );
    let effect = &result["effect"];
    assert_eq!(
        effect["ready_to_assign"]["before"],
        effect["ready_to_assign"]["after"]
    );
    let moved: Vec<_> = effect["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| {
            (
                one["name"].as_str().unwrap(),
                text(&one["before"]),
                text(&one["after"]),
            )
        })
        .collect();
    assert_eq!(
        moved,
        [
            ("Eating out", "−120.00".to_owned(), "0.00".to_owned()),
            ("Vacation", "6 200.00".to_owned(), "6 080.00".to_owned()),
        ]
    );
    assert_eq!(effect["accounts"], json!([]));
    assert_eq!(result["patch"].as_array().unwrap().len(), 2);
    assert_eq!(result["undo"]["operation"], "undo");

    let undone = budget.done("undo", json!({"change": result["undo"]["change"]}));
    assert_eq!(
        did(&undone),
        "Undone: Moved 120.00 from Vacation to Eating out"
    );
    assert_eq!(undone["undo"]["operation"], "redo");
    assert_eq!(budget.available("Vacation"), 6200);
    budget.done("redo", json!({}));
    assert_eq!(budget.available("Vacation"), 6080);
}

#[test]
fn a_dry_run_tells_the_effect_and_changes_nothing() {
    let budget = Budget::sample();
    let before = budget.commands.budget();
    let result = budget.done(
        "cover_overspending",
        json!({"category": "Eating out", "dry_run": true}),
    );
    assert_eq!(result["dry_run"], true);
    assert_eq!(result["change"], Value::Null);
    assert_eq!(
        text(&result["effect"]["ready_to_assign"]["after"]),
        "1 130.00"
    );
    assert_eq!(
        said_left(&result),
        "Leaves 1 130.00 ready to assign and 0.00 in Eating out."
    );
    let all = json!({"like": "nothing", "dry_run": true});
    assert_eq!(
        said_left(&budget.done("assign", all)),
        "Leaves 26 539.00 ready to assign."
    );
    let undo = budget.done("undo", json!({"dry_run": true}));
    assert_eq!(text(&undo["effect"]["accounts"][0]["after"]), "1 870.00");
    assert_eq!(budget.commands.budget().version, before.version);
    assert_eq!(budget.commands.budget().snapshot(), before.snapshot());
}

#[test]
fn a_write_sent_twice_with_its_key_happens_once() {
    let budget = Budget::sample();
    let coffee = json!({
        "amount": 25, "title": "Café du coin", "account": "Cash", "idempotency_key": "one"
    });
    let first = budget.done("add_transaction", coffee.clone());
    assert_eq!(first, budget.done("add_transaction", coffee));
    assert_eq!(budget.balance("Cash"), "1 725.00");
    let other = budget.refused(
        "add_transaction",
        json!({"amount": 30, "account": "Cash", "idempotency_key": "one"}),
    );
    assert_eq!(other.code, Code::KeyReused);

    let undo = json!({"change": first["change"], "idempotency_key": "two"});
    let undone = budget.done("undo", undo.clone());
    assert_eq!(undone, budget.done("undo", undo));
    assert_eq!(budget.balance("Cash"), "1 750.00");
}

#[test]
fn a_write_based_on_an_old_version_is_refused_with_what_changed() {
    let budget = Budget::sample();
    let seen = budget.commands.budget().version;
    budget.done("assign", json!({"category": "Fuel", "add": 50}));
    // Another category: nothing in the way.
    budget.done(
        "assign",
        json!({"category": "Books", "add": 5, "based_on": seen}),
    );
    let stale = budget.refused(
        "assign",
        json!({"category": "Fuel", "add": 10, "based_on": seen}),
    );
    assert_eq!(stale.code, Code::Stale);
    assert_eq!(stale.changes[0].did, "Assigned 50.00 to Fuel");
}

/// Compared from there, it would replace what changed since without a word.
#[test]
fn a_write_based_on_a_version_that_is_not_there_yet_is_refused() {
    let budget = Budget::sample();
    let latest = budget.commands.budget().version;
    let input = |based_on: u64| json!({"category": "Fuel", "amount": 10, "based_on": based_on});
    for based_on in [latest + 1, 1 << 63, u64::MAX] {
        for dry_run in [false, true] {
            let mut input = input(based_on);
            input["dry_run"] = json!(dry_run);
            let refused = budget.refused("assign", input);
            assert_eq!(refused.code, Code::InvalidInput);
            assert_eq!(
                refused.message,
                format!("based_on is {based_on}, and the budget is at version {latest}.")
            );
        }
        for name in ["undo", "redo"] {
            let refused = budget.refused(name, json!({"based_on": based_on}));
            assert_eq!(refused.code, Code::InvalidInput, "{name}");
        }
    }
    assert_eq!(budget.commands.budget().version, latest);
    budget.done("assign", input(latest));
}

#[test]
fn names_are_found_or_come_back_with_candidates() {
    let budget = Budget::sample();
    let result = budget.done("assign", json!({"category": "GROCERIES", "add": 1}));
    assert_eq!(did(&result), "Assigned 1.00 to Groceries");
    let several = budget.refused("assign", json!({"category": "insurance", "add": 1}));
    assert_eq!(several.code, Code::Ambiguous);
    let names: Vec<_> = several
        .candidates
        .iter()
        .map(|one| one.name.as_str())
        .collect();
    assert_eq!(names, ["Home insurance", "Car insurance"]);
    let none = budget.refused("assign", json!({"category": "Grocries", "add": 1}));
    assert_eq!(none.code, Code::NotFound);
    assert_eq!(none.candidates[0].name, "Groceries");
    let missing = budget.refused("move_money", json!({"from": "Fuel", "to": "Books"}));
    assert_eq!(missing.message, "\"amount\" is missing.");
    let unknown = budget.refused("assign", json!({"category": "Fuel", "addd": 1}));
    assert_eq!(unknown.code, Code::InvalidInput);
}

#[test]
fn a_title_brings_its_usual_category() {
    let budget = Budget::sample();
    let result = budget.done(
        "add_transaction",
        json!({"amount": "120+35.50", "title": "marche central", "account": "Cash"}),
    );
    assert_eq!(
        did(&result),
        "Added −155.50 for marche central in Groceries"
    );
    let new = budget.done(
        "add_transaction",
        json!({"amount": 18, "title": "Kiosque", "account": "Cash"}),
    );
    assert_eq!(did(&new), "Added −18.00 for Kiosque, with no category yet");
    assert_eq!(budget.done("get_overview", json!({}))["to_do"]["count"], 10);
    // However it is written, and what was typed last is what is offered.
    let known = budget.done("list_titles", json!({"text": "MARCHE", "limit": 1}));
    assert_eq!(known["titles"][0]["title"], "marche central");
    assert_eq!(known["titles"][0]["usual_category"]["name"], "Groceries");
    let kiosk = budget.done("list_titles", json!({"text": "kiosque"}));
    assert_eq!(kiosk["titles"][0]["usual_category"], Value::Null);
}

#[test]
fn a_split_has_to_add_up() {
    let budget = Budget::sample();
    let splits = |second: i64| {
        json!({"amount": 100, "title": "Supermarché", "account": "Cash", "splits": [
            {"category": "Groceries", "amount": 60}, {"category": "Household", "amount": second}
        ]})
    };
    budget.refused("add_transaction", splits(30));
    budget.done("add_transaction", splits(40));
    assert_eq!(budget.available("Household"), 30);
}

#[test]
fn a_transaction_can_change_after_its_account_was_reconciled() {
    let budget = Budget::sample();
    let found = budget.done("find_transactions", json!({"text": "station", "limit": 1}));
    let id = &found["transactions"][0]["id"];
    let edited = change(&budget.done(
        "edit_transaction",
        json!({"transaction": id, "amount": 310}),
    ));
    assert_eq!(budget.balance("Current account"), "14 310.00");
    let deleted = change(&budget.done("delete_transaction", json!({"transaction": id})));
    assert_eq!(budget.balance("Current account"), "14 620.00");
    budget.undo(deleted);
    budget.undo(edited);
    assert_eq!(budget.balance("Current account"), "14 320.00");
}

#[test]
fn several_transactions_get_a_category_in_one_change() {
    let budget = Budget::sample();
    let of = |text: &str| {
        let found = budget.done("find_transactions", json!({"text": text, "limit": 1}));
        found["transactions"][0]["id"].clone()
    };
    let (books, waiting) = (of("librairie"), of("pharmacie atlas"));
    let (split, transfer) = (of("642.50"), of("savings"));
    let result = budget.done(
        "set_category",
        json!({"transactions": [books, waiting, split, transfer], "category": "Groceries"}),
    );
    assert_eq!(did(&result), "Put 2 transactions in Groceries");
    assert_eq!(
        result["effect"]["notes"],
        json!([
            "1 transaction is split and stays as before.",
            "1 transaction takes no category and stays as before."
        ])
    );
    assert_eq!(budget.available("Books"), 80);
    budget.refused(
        "set_category",
        json!({"transactions": [transfer], "category": "Groceries"}),
    );
    budget.done("undo", json!({}));
    assert_eq!(budget.available("Books"), 35);
    let one = budget.done(
        "set_category",
        json!({"transactions": [waiting], "category": "Pharmacy"}),
    );
    assert_eq!(did(&one), "Put −85.00 for Pharmacie Atlas in Pharmacy");
}

#[test]
fn a_transaction_is_found_by_its_number_wherever_it_is() {
    let budget = Budget::sample();
    let of_loan = json!({"account": "Car loan", "limit": 1});
    let payment = budget.done("find_transactions", of_loan)["transactions"][0]["id"].clone();
    let one = budget.done("find_transactions", json!({"transaction": payment}));
    assert_eq!(one["count"], 1);
    assert_eq!(one["transactions"][0]["account"]["name"], "Car loan");
    let gone = budget.refused("find_transactions", json!({"transaction": 999_999}));
    assert_eq!(gone.code, Code::NotFound);
}

#[test]
fn an_account_has_its_running_balance_in_any_month_and_filter() {
    let budget = Budget::sample();
    let all = budget.done(
        "find_transactions",
        json!({"account": "Cash", "limit": 500}),
    );
    let all = all["transactions"].as_array().unwrap();
    for some in [
        json!({"account": "Cash", "month": "2026-11", "limit": 500}),
        json!({"account": "Cash", "text": "caf", "offset": 1}),
    ] {
        let found = budget.done("find_transactions", some);
        let found = found["transactions"].as_array().unwrap();
        assert!(!found.is_empty());
        for one in found {
            let same = all.iter().find(|other| other["id"] == one["id"]).unwrap();
            assert_eq!(one["balance"], same["balance"]);
            assert!(one["balance"].is_object());
        }
    }
}

#[test]
fn a_deleted_transaction_can_be_restored_for_thirty_days() {
    let budget = Budget::sample();
    let found = budget.done(
        "find_transactions",
        json!({"text": "librairie", "limit": 1}),
    );
    let id = found["transactions"][0]["id"].clone();
    budget.done("delete_transaction", json!({"transaction": id}));
    assert_eq!(budget.available("Books"), 80);
    let deleted = budget.done("find_transactions", json!({"show": "deleted"}));
    assert_eq!(deleted["count"], 1);
    let shown = budget.done("find_transactions", json!({"limit": 1}));
    assert_eq!(
        (&shown["deleted"], &shown["all"]),
        (&deleted["count"], &deleted["all"])
    );
    budget.done("restore_transaction", json!({"transaction": id}));
    assert_eq!(budget.available("Books"), 35);

    budget.done("delete_transaction", json!({"transaction": id}));
    budget
        .commands
        .clock()
        .set(Date::new(2027, 1, 20).unwrap(), 9, 0);
    // The new year's interest first.
    budget.done("get_overview", json!({}));
    budget.refused("restore_transaction", json!({"transaction": id}));
}

#[test]
fn fund_targets_never_gives_more_than_there_is() {
    let budget = Budget::sample();
    budget.done("assign", json!({"category": "Vacation", "add": 750}));
    assert_eq!(budget.ready(), 500);
    let result = budget.done("fund_targets", json!({}));
    assert_eq!(text(&result["effect"]["ready_to_assign"]["after"]), "0.00");
    // Overspent categories are covered, not funded.
    assert_eq!(budget.available("Eating out"), -120);
    let nothing = budget.refused("fund_targets", json!({}));
    assert_eq!(nothing.code, Code::Refused);
}

#[test]
fn overspending_is_covered_from_where_it_is_said() {
    let budget = Budget::sample();
    let one = budget.done("get_category", json!({"category": "Eating out"}));
    assert_eq!(text(&one["overspent"]), "120.00");
    assert_eq!(one["spent_text"], "420.00 spent of 300.00");
    assert_eq!(
        one["if_left"],
        "Left as it is, it comes out of January’s Ready to assign."
    );
    budget.done(
        "cover_overspending",
        json!({"category": "Eating out", "from": "Vacation"}),
    );
    assert_eq!(
        (budget.available("Vacation"), budget.available("Eating out")),
        (6080, 0)
    );
    let result = budget.done("cover_overspending", json!({}));
    assert_eq!(
        did(&result),
        "Covered Software subscriptions with 66.00 from Ready to assign"
    );
    assert_eq!(budget.ready(), 1250 - 66);
}

#[test]
fn a_goal_is_set_changed_paused_and_removed() {
    let budget = Budget::sample();
    let target = |budget: &Budget| {
        budget.done("get_category", json!({"category": "New laptop"}))["category"]["target"].clone()
    };
    assert_eq!(text(&target(&budget)["monthly"]), "600.00");
    let result = budget.done(
        "set_goal",
        json!({"category": "New laptop", "amount": 9200, "by": "2028-05"}),
    );
    assert_eq!(
        did(&result),
        "Changed the New laptop goal to 9 200.00 by May 2028"
    );
    assert_eq!(text(&target(&budget)["monthly"]), "400.00");
    budget.done(
        "set_goal",
        json!({"category": "New laptop", "paused": true}),
    );
    assert_eq!(target(&budget)["state"], "paused");
    budget.done(
        "set_goal",
        json!({"category": "New laptop", "paused": false}),
    );
    budget.done(
        "set_goal",
        json!({"category": "New laptop", "remove": true}),
    );
    assert_eq!(target(&budget), Value::Null);
    assert_eq!(budget.available("New laptop"), 2400);
    let new = json!({"category": "Bicycle", "group": "Goals", "amount": 1200, "by": "2027-06"});
    budget.done("set_goal", new);
    assert_eq!(budget.available("Bicycle"), 0);
}

/// What a write says beside its sentence.
fn notes(result: &Value) -> Vec<String> {
    let notes = result["effect"]["notes"].as_array().unwrap();
    notes
        .iter()
        .map(|one| one.as_str().unwrap().replace('\u{202f}', " "))
        .collect()
}

#[test]
fn a_goal_says_what_it_will_ask_for_before_it_is_saved() {
    let budget = Budget::sample();
    let asks = |mut input: Value| {
        input["dry_run"] = json!(true);
        notes(&budget.done("set_goal", input)).join(" ")
    };
    let laptop = |by: &str| asks(json!({"category": "New laptop", "by": by}));
    assert_eq!(laptop("2028-02"), "480.00 a month instead of 600.00.");
    assert_eq!(laptop("2026-12"), "7 200.00 this month.");
    let new = json!({"category": "Summer camp", "group": "Kids", "amount": 3000, "by": "2027-06"});
    assert_eq!(asks(new), "429.00 a month from now to Jun 2027.");
    // Groceries has 340.00, and asked for an amount every month.
    let there = json!({"category": "Groceries", "amount": 300, "by": "2027-06"});
    assert_eq!(asks(there), "All of it is there already.");
    assert_eq!(
        asks(json!({"category": "New laptop", "paused": true})),
        "It asks for nothing until you resume it."
    );
    assert_eq!(
        asks(json!({"category": "New laptop", "yearly": true})),
        "600.00 a month, as now."
    );
    assert_eq!(
        asks(json!({"category": "Groceries", "kind": "monthly", "amount": 3000})),
        ""
    );
}

#[test]
fn a_goal_says_how_it_gets_there() {
    let budget = Budget::sample();
    let outlook = |category: &str| {
        let one = budget.done("get_category", json!({"category": category}));
        let said = one["category"]["target"]["outlook"].as_str();
        said.map(|said| said.replace('\u{202f}', " "))
    };
    assert_eq!(outlook("Groceries"), None);
    assert_eq!(
        outlook("Emergency fund").unwrap(),
        "1 000.00 a month gets you there by Dec 2027."
    );
    assert_eq!(
        outlook("Domains").unwrap(),
        "23.00 a month gets you there by Mar 2027. Nothing is assigned this month. It starts again \
         every year."
    );
    assert_eq!(
        outlook("Family loan").unwrap(),
        "2 143.00 a month pays it off by Jun 2027. At this month’s 1 500.00, it is paid off by Sep \
         2027."
    );
    let laptop = |change: Value| {
        let mut input = json!({"category": "New laptop"});
        input
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        budget.done("set_goal", input);
        outlook("New laptop").unwrap()
    };
    assert_eq!(
        laptop(json!({"paused": true})),
        "It is paused, and asks for nothing until you resume it."
    );
    assert_eq!(
        laptop(json!({"paused": false, "amount": 2400})),
        "All of it is there."
    );
    assert_eq!(
        laptop(json!({"yearly": true})),
        "All of it is there. It starts again after Nov 2027."
    );
    laptop(json!({"yearly": false, "amount": 9200}));
    budget
        .commands
        .clock()
        .set(Date::new(2027, 11, 3).unwrap(), 8, 0);
    assert_eq!(
        outlook("New laptop").unwrap(),
        "6 800.00 this month gets you there. Nothing is assigned this month."
    );
    budget
        .commands
        .clock()
        .set(Date::new(2028, 1, 3).unwrap(), 8, 0);
    assert_eq!(
        outlook("New laptop").unwrap(),
        "It was due Nov 2027. Nothing is assigned this month."
    );
}

#[test]
fn a_loan_says_what_another_payment_changes() {
    let budget = Budget::sample();
    let words = |loan: &str, change: Value| {
        let mut input = change;
        input["loan"] = json!(loan);
        let what_if = budget.done("get_loan", input)["what_if"].clone();
        let of = |field: &str| what_if[field].as_str().unwrap().replace('\u{202f}', " ");
        (of("headline"), of("text"))
    };
    let car = |change| words("Car loan", change);
    let family = |payment| words("Family loan", json!({"payment": payment}));
    assert_eq!(
        car(json!({"payment": 1400})),
        (
            "Paid off Mar 2030, 1 month later".to_owned(),
            "206.95 more interest, at 1 400.00 a month".to_owned()
        )
    );
    assert_eq!(
        car(json!({"payment": 200})),
        (
            "200.00 a month does not cover the interest.".to_owned(),
            String::new()
        )
    );
    assert_eq!(family(15000).1, "1 payment of 15 000.00");
    assert_eq!(family(8000).1, "1 payment of 8 000.00 and one of 7 000.00");
    assert_eq!(
        family(4000).1,
        "3 payments of 4 000.00 and a last one of 3 000.00"
    );

    let saved = budget.done("set_loan", json!({"loan": "Car loan", "payment": 1950}));
    assert_eq!(notes(&saved), ["Paid off Mar 2029, 11 months sooner."]);
    let saved = budget.done("set_loan", json!({"loan": "Family loan", "who": "An aunt"}));
    assert!(notes(&saved).is_empty());
    let paid = budget.done(
        "record_loan_payment",
        json!({"loan": "Car loan", "amount": 500, "dry_run": true}),
    );
    assert_eq!(
        notes(&paid),
        [
            "Car loan payment has 0.00. The payment still goes through, and the category is \
             overspent until you cover it.",
            "48 000.00 is left."
        ]
    );
}

#[test]
fn a_reconcile_that_differs_asks_and_undoes_in_one_step() {
    let budget = Budget::sample();
    let differs = budget.refused("reconcile", json!({"account": "Cash", "balance": 1920}));
    assert_eq!(differs.code, Code::Differs);
    assert!(said(&differs).contains("170.00"), "{differs}");
    let result = budget.done(
        "reconcile",
        json!({"account": "Cash", "balance": 1920, "adjust": true}),
    );
    assert_eq!(did(&result), "Reconciled Cash at 1 920.00");
    assert_eq!(budget.ready(), 1420);
    assert_eq!(budget.balance("Cash"), "1 920.00");
    let count = |budget: &Budget| {
        let of_cash = json!({"account": "Cash", "month": "2026-12"});
        budget.done("find_transactions", of_cash)["count"].clone()
    };
    assert_eq!(count(&budget), 14);
    budget.done("undo", json!({}));
    assert_eq!(count(&budget), 13);
    assert_eq!(
        (budget.ready(), budget.balance("Cash").as_str()),
        (1250, "1 750.00")
    );
}

#[test]
fn a_loan_is_paid_from_its_category_and_never_too_much() {
    let budget = Budget::sample();
    let more = budget.refused(
        "record_loan_payment",
        json!({"loan": "Family loan", "amount": 15001}),
    );
    assert_eq!(
        said(&more),
        "That is more than you owe. Enter 15 000.00 or less."
    );
    let result = budget.done(
        "record_loan_payment",
        json!({"loan": "Family loan", "amount": 1500}),
    );
    assert_eq!(
        did(&result),
        "Recorded a payment of 1 500.00 on Family loan"
    );
    assert_eq!(budget.available("Family loan"), 0);
    assert_eq!(budget.balance("Family loan"), "−13 500.00");
    // What a friend pays back can be given a job.
    budget.done(
        "record_loan_payment",
        json!({"loan": "Lent to a friend", "amount": 1000}),
    );
    assert_eq!(budget.ready(), 2250);
}

#[test]
fn interest_is_added_on_the_first_by_itself() {
    let budget = Budget::sample();
    budget
        .commands
        .clock()
        .set(Date::new(2027, 2, 3).unwrap(), 8, 0);
    let changes = budget.done("list_changes", json!({"text": "interest", "limit": 2}));
    let first = &changes["changes"][0];
    assert_eq!(first["automatic"], true);
    assert_eq!(first["can_undo"], false);
    // January and February, one change each: 48 500.00 at 6.5% a year.
    assert_eq!(
        did(&changes["changes"][1]),
        "Interest of 262.71 added to Car loan"
    );
    budget.refused("undo", json!({"change": first["id"]}));
}

#[test]
fn deleting_a_category_moves_what_it_has() {
    let budget = Budget::sample();
    let delete = json!({"action": "delete", "what": "category", "target": "Fuel"});
    let where_to = budget.refused("manage_setup", delete);
    assert!(where_to.next.is_some());
    budget.done(
        "manage_setup",
        json!({"action": "delete", "what": "category", "target": "Fuel", "into": "Parking and tolls"}),
    );
    assert_eq!(budget.available("Parking and tolls"), 36 + 190);
    budget.done("undo", json!({}));
    assert_eq!(
        (
            budget.available("Parking and tolls"),
            budget.available("Fuel")
        ),
        (36, 190)
    );
}

#[test]
fn a_change_later_ones_depend_on_asks_what_to_do() {
    let budget = Budget::sample();
    let made = budget.done(
        "manage_setup",
        json!({"action": "add", "what": "category", "name": "Bicycle", "group": "Fun"}),
    );
    budget.done("assign", json!({"category": "Bicycle", "add": 100}));
    let one = json!({"change": made["change"]});
    let detail = budget.done("get_change", one.clone());
    assert_eq!(detail["depends"][0]["did"], "Assigned 100.00 to Bicycle");
    assert_eq!(
        detail["choices"],
        json!([{"choice": "undo_later", "would": "One later change goes too. It takes 100.00 out of Bicycle."}])
    );
    let choose = budget.refused("undo", one);
    assert_eq!(choose.code, Code::NeedsChoice);
    let undone = budget.done(
        "undo",
        json!({"change": made["change"], "choice": "undo_later"}),
    );
    assert_eq!(
        undone["effect"]["notes"][0],
        "Also undone: Assigned 100.00 to Bicycle."
    );
    assert_eq!(budget.ready(), 1250);
}

#[test]
fn a_change_that_others_need_can_be_balanced() {
    let budget = Budget::sample();
    let of = |text: &str| {
        let changes = budget.done("list_changes", json!({"text": text, "limit": 1}));
        changes["changes"][0]["id"].clone()
    };
    let fuel = of("300.00 for Station service");
    let found = budget.done("find_transactions", json!({"text": "station", "limit": 1}));
    let id = &found["transactions"][0]["id"];
    let noted = change(&budget.done(
        "edit_transaction",
        json!({"transaction": id, "title": "Half a tank"}),
    ));
    let paid = json!({"transaction": id, "date": "2026-12-11"});
    budget.done("edit_transaction", paid);
    let detail = budget.done("get_change", json!({"change": fuel}));
    let would: Vec<_> = detail["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["would"].as_str().unwrap())
        .collect();
    assert_eq!(
        would,
        [
            "2 later changes go too. It puts 300.00 back in Current account.",
            "The later changes stay. A new entry of today puts 300.00 back in Current account.",
        ]
    );
    for choice in ["undo_later", "balance"] {
        let undone = budget.done("undo", json!({"change": fuel, "choice": choice}));
        assert_eq!(budget.available("Fuel"), 490);
        budget.done("redo", json!({"change": undone["change"]}));
        assert_eq!(budget.available("Fuel"), 190);
    }
    // A note has no money to give back.
    let noted = budget.done("get_change", json!({"change": noted}));
    assert!(
        noted["choices"]
            .as_array()
            .unwrap()
            .iter()
            .all(|one| one["choice"] != "balance")
    );
    // The first account has the whole budget after it, which is not tried out.
    let account = budget.done(
        "get_change",
        json!({"change": of("Added the account Current")}),
    );
    assert_eq!(
        account["choices"],
        json!([{"choice": "undo_later", "would": "Every later change that depends on it goes too."}])
    );
}

#[test]
fn history_can_be_listed_by_month() {
    let budget = Budget::sample();
    let all = budget.done("list_changes", json!({"limit": 1}));
    let months = all["months"].as_array().unwrap();
    assert_eq!(months[0], json!({"month": "2026-12", "title": "December"}));
    assert_eq!(
        months.last().unwrap(),
        &json!({"month": "2024-07", "title": "July 2024"})
    );
    let mut counted = 0;
    for one in months {
        let month = &one["month"];
        let of = budget.done("list_changes", json!({"month": month, "limit": 500}));
        let changes = of["changes"].as_array().unwrap();
        assert_eq!(of["all"], changes.len());
        assert_eq!(of["months"], all["months"]);
        for change in changes {
            let date = change["date"].as_str().unwrap();
            assert!(date.starts_with(month.as_str().unwrap()));
        }
        counted += changes.len();
        // The same with a word, which is looked for in another way.
        let interest = budget.done(
            "list_changes",
            json!({"month": month, "text": "interest of"}),
        );
        let said = |one: &&Value| did(one).starts_with("Interest of");
        assert_eq!(interest["all"], changes.iter().filter(said).count());
    }
    assert_eq!(all["all"], counted);
}

#[test]
fn history_tells_what_a_change_did() {
    let budget = Budget::sample();
    let changes = budget.done("list_changes", json!({"area": "budget", "limit": 1}));
    let detail = budget.done("get_change", json!({"change": changes["changes"][0]["id"]}));
    let moved = &detail["effect"]["categories"][0];
    assert_eq!(moved["name"], "Groceries");
    assert_eq!(
        (text(&moved["before"]), text(&moved["after"])),
        ("160.00".into(), "460.00".into())
    );
    assert_eq!(detail["title"], "Moved 300.00");
    assert_eq!(
        detail["words"],
        "From Eating out to Groceries. Today at 08:40."
    );
    assert_eq!(
        detail["stayed"].as_str().unwrap().replace('\u{202f}', " "),
        "Ready to assign stayed at 1 250.00."
    );
    assert_eq!(detail["choices"], json!([]));
    assert_eq!(
        detail["taking_back"]
            .as_str()
            .unwrap()
            .replace('\u{202f}', " "),
        "Undoing puts 300.00 back in Eating out. Nothing after it depends on it."
    );
    assert_eq!(detail["details"].as_array().unwrap().len(), 2);
}

#[test]
fn a_figure_is_explained_by_parts_that_add_up() {
    let budget = Budget::sample();
    for input in [
        json!({}),
        json!({"category": "Groceries"}),
        json!({"account": "Cash"}),
    ] {
        let explained = budget.done("explain", input);
        let sum: i64 = explained["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|part| part["amount"]["milli"].as_i64().unwrap())
            .sum();
        assert_eq!(
            sum,
            explained["amount"]["milli"].as_i64().unwrap(),
            "{explained}"
        );
    }
}

#[test]
fn a_script_has_limits_and_the_owner_none() {
    let budget = Budget::sample();
    let script = budget.caller("token");
    let big = json!({"amount": 6000, "account": "Current account", "category": "Vacation"});
    let over = budget
        .commands
        .call("add_transaction", big.clone(), script)
        .unwrap_err();
    assert_eq!(over.code, Code::OverLimit);
    assert_eq!(over.next.as_deref(), Some("Make the change in the app."));
    for _ in 0..120 {
        budget
            .commands
            .call("assign", json!({"category": "Fuel", "add": 1}), script)
            .unwrap();
    }
    let one = json!({"category": "Fuel", "add": 1});
    let often = budget
        .commands
        .call("assign", one.clone(), script)
        .unwrap_err();
    assert_eq!(often.code, Code::OverLimit);
    budget.done("assign", one);
    budget.done("add_transaction", big);
    let clock = budget.commands.clock();
    clock.set("2026-12-15".parse().unwrap(), 11, 0);
    budget
        .commands
        .call("assign", json!({"category": "Fuel", "add": 1}), script)
        .unwrap();
}

/// It holds its own assistant and scripts to their limits, and sends what the owner did there too.
#[test]
fn a_device_has_no_limits() {
    let budget = Budget::sample();
    let device = budget.caller("device");
    let call = |name, input| budget.commands.call(name, input, device).unwrap();
    let big = json!({"amount": 600_000, "account": "Current account", "category": "Vacation"});
    call("add_transaction", big);
    for _ in 0..200 {
        call("assign", json!({"category": "Fuel", "add": 1}));
    }
}

#[test]
fn an_assistant_has_the_limits_the_owner_sets_and_no_others() {
    let budget = Budget::sample();
    let assistant = budget.caller("mcp");
    let assign = |commands: &Commands, amount: i64| {
        let input = json!({"category": "Fuel", "add": amount});
        commands.call("assign", input, assistant)
    };
    assign(&budget.commands, 20_000).unwrap();
    for _ in 0..200 {
        assign(&budget.commands, 1).unwrap();
    }

    let path = budget.commands.path().to_owned();
    let open = |assistant| {
        let clock = Clock::fixed(TimeZone::UTC, 0);
        clock.set("2026-12-15".parse().unwrap(), 20, 0);
        let limits = Limits {
            assistant,
            ..Limits::default()
        };
        Commands::open(&path, clock, limits).unwrap()
    };
    let where_to = format!(
        "[assistant] in {}",
        path.with_file_name("kanz.toml").display()
    );
    let refused = |commands: &Commands, amount| {
        let refused = assign(commands, amount).unwrap_err();
        assert_eq!(refused.code, Code::OverLimit);
        let next = refused.next.unwrap();
        assert!(next.contains(&where_to), "{next}");
        refused.message
    };
    let set = open(Limit {
        amount: Some(Money::units(100)),
        ..Limit::default()
    });
    assign(&set, 100).unwrap();
    let said = "The assistant may change 100.00 at once, and this is 101.00.";
    assert_eq!(refused(&set, 101), said);
    let set = open(Limit {
        changes_an_hour: Some(3),
        ..Limit::default()
    });
    // One was made just now, above.
    assign(&set, 20_000).unwrap();
    assign(&set, 1).unwrap();
    assert_eq!(
        refused(&set, 1),
        "The assistant may make 3 changes an hour."
    );
    // To take one back counts too.
    let undo = set.call("undo", json!({}), assistant).unwrap_err();
    assert_eq!(undo.code, Code::OverLimit);
    set.call("undo", json!({}), Caller::OWNER).unwrap();
}

#[test]
fn a_new_budget_starts_with_a_currency_and_an_account() {
    let budget = Budget::empty();
    let settings = budget.done("get_settings", json!({}));
    assert_eq!(settings["started"], false);
    assert_eq!(
        budget.refused("get_overview", json!({})).code,
        Code::NotSetUp
    );
    budget.refused("start_budget", json!({"currency": "dirham"}));
    budget.done(
        "start_budget",
        json!({"currency": "MAD", "account": {"name": "Current account", "balance": 14320}}),
    );
    assert_eq!(budget.ready(), 14320);
    budget.refused("start_budget", json!({"currency": "EUR"}));
}

#[test]
fn a_client_that_lost_its_connection_gets_what_it_missed() {
    let budget = Budget::sample();
    let mut own = kanz_core::Budget::from(budget.commands.start().unwrap().snapshot);
    let seen = budget.commands.budget().version;
    budget.done("assign", json!({"category": "Fuel", "add": 50}));
    budget.done(
        "add_transaction",
        json!({"amount": 12, "account": "Cash", "title": "Parking"}),
    );
    budget.done("undo", json!({}));
    for one in budget.commands.missed(seen).unwrap().unwrap() {
        own.apply(&one.patch).unwrap();
        own.version = one.version;
    }
    assert_eq!(own.snapshot(), budget.commands.budget().snapshot());
    assert!(budget.commands.missed(0).unwrap().is_none(), "too long ago");
}

// What the random walks in `tests/lifecycles` found, in the fewest steps that show it.

fn lunch() -> Value {
    json!({"amount": 80, "account": "Current", "title": "Bakery", "category": "Food"})
}

#[test]
fn a_change_from_before_a_reconcile_can_be_undone() {
    let budget = Budget::small();
    let one = budget.done("add_transaction", lunch())["record"].clone();
    let edit = json!({"transaction": one, "amount": 90});
    let edited = change(&budget.done("edit_transaction", edit));
    budget.done("reconcile", json!({"account": "Current", "balance": 9910}));
    budget.undo(edited);
    assert_eq!(budget.balance("Current"), "9 920.00");
}

#[test]
fn a_balance_for_what_is_gone_is_refused() {
    let budget = Budget::small();
    let added = change(&budget.done("add_transaction", lunch()));
    budget.setup(json!({
        "action": "delete", "what": "category", "target": "Food", "into": "Fun"
    }));
    let balance = |change: i64| json!({"change": change, "choice": "balance"});
    assert_eq!(budget.refused("undo", balance(added)).code, Code::Refused);

    let cash = budget.setup(json!({
        "action": "add", "what": "account", "kind": "cash", "name": "Cash"
    }));
    let coffee = json!({"amount": 10, "account": "Cash"});
    let added = budget.done("add_transaction", coffee);
    let moved = json!({"transaction": added["record"], "account": "Current"});
    budget.done("edit_transaction", moved);
    budget.undo(cash);
    let problem = budget.refused("undo", balance(change(&added)));
    assert_eq!(problem.code, Code::Refused);
}

#[test]
fn a_redo_that_cannot_be_says_what_comes_first() {
    let budget = Budget::small();
    let one = budget.done("add_transaction", lunch())["record"].clone();
    let edit = |amount: i64| {
        let input = json!({"transaction": one, "amount": amount});
        change(&budget.done("edit_transaction", input))
    };
    let (first, second) = (edit(90), edit(100));
    budget.done("undo", json!({"change": first, "choice": "undo_later"}));
    let problem = budget.refused("redo", json!({ "change": second }));
    assert_eq!(problem.code, Code::Refused);
    let next = problem.next.unwrap();
    assert!(next.starts_with("Redo this one first: Changed"), "{next}");
    budget.done("redo", json!({ "change": first }));
    budget.done("redo", json!({ "change": second }));
    assert_eq!(budget.balance("Current"), "9 900.00");
}

#[test]
fn an_undo_that_needs_what_was_undone_says_so() {
    let budget = Budget::small();
    let food = budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let given = change(&budget.done("assign", json!({"category": "Books", "amount": 40})));
    let taken = change(&budget.done("assign", json!({"category": "Books", "amount": 0})));
    budget.undo(food);
    let problem = budget.refused("undo", json!({ "change": taken }));
    let next = problem.next.unwrap();
    assert_eq!(
        next,
        "Redo this one first: Added the category Books in Daily."
    );
    budget.done("redo", json!({ "change": food }));
    budget.undo(taken);
    budget.undo(given);
}

#[test]
fn a_change_undone_by_a_balance_does_not_hold_what_it_used() {
    let budget = Budget::small();
    let books = budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let mut novel = lunch();
    novel["category"] = json!("Books");
    let added = budget.done("add_transaction", novel);
    let one = &added["record"];
    budget.done(
        "edit_transaction",
        json!({"transaction": one, "amount": 90}),
    );
    let balance = json!({"change": change(&added), "choice": "balance"});
    budget.done("undo", balance.clone());

    // Putting it back takes the balance out again, and there is the same choice as before.
    budget.done("redo", json!({"change": change(&added)}));
    let problem = budget.refused("undo", json!({"change": change(&added)}));
    assert_eq!(problem.code, Code::NeedsChoice);

    budget.done("undo", balance);
    budget.done("undo", json!({"change": books, "choice": "undo_later"}));
    budget.refused("get_category", json!({"category": "Books"}));
    assert_eq!(budget.balance("Current"), "10 000.00");
}

#[test]
fn an_undo_of_several_leaves_a_transaction_that_was_balanced_once() {
    let budget = Budget::small();
    let books = budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let made = budget.done("add_transaction", lunch());
    budget.done(
        "edit_transaction",
        json!({"transaction": made["record"], "category": "Books"}),
    );
    let made = change(&made);
    budget.done("undo", json!({"change": made, "choice": "balance"}));
    budget.done("redo", json!({ "change": made }));
    budget.done("undo", json!({"change": books, "choice": "undo_later"}));
    assert_eq!(budget.balance("Current"), "9 920.00");
}

#[test]
fn an_undo_of_several_leaves_a_balancing_change_that_is_not_in_the_way() {
    let budget = Budget::small();
    let books = budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let made = budget.done("add_transaction", lunch());
    budget.done(
        "edit_transaction",
        json!({"transaction": made["record"], "category": "Books"}),
    );
    // The balancing change is in Food, where the lunch was first.
    budget.done(
        "undo",
        json!({"change": change(&made), "choice": "balance"}),
    );
    budget.done("undo", json!({"change": books, "choice": "undo_later"}));
    for title in ["Bakery", "Balancing change"] {
        let found = budget.done("find_transactions", json!({ "text": title }));
        assert_eq!(
            found["transactions"].as_array().unwrap().len(),
            1,
            "{title}"
        );
    }
}

#[test]
fn a_category_that_was_merged_goes_with_what_was_in_it() {
    let budget = Budget::small();
    let books = budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let mut novel = lunch();
    novel["category"] = json!("Books");
    budget.done("add_transaction", novel);
    budget.setup(json!({
        "action": "delete", "what": "category", "target": "Books", "into": "Fun"
    }));
    budget.done("undo", json!({"change": books, "choice": "undo_later"}));
    assert_eq!(budget.balance("Current"), "10 000.00");
}

#[test]
fn a_loan_that_was_paid_from_two_categories_goes_with_both() {
    let budget = Budget::small();
    let account = json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 1000,
        "loan": {"payment": 100, "category": "Food"}
    });
    budget.setup(account);
    for category in ["Fun", "Food"] {
        budget.done("set_loan", json!({"loan": "Bike", "category": category}));
    }
    let all = budget.done("list_changes", json!({"limit": 100}));
    let mut all = all["changes"].as_array().unwrap().iter();
    let daily = all
        .find(|one| one["did"] == "Added the group Daily")
        .unwrap();
    let input = json!({"change": daily["id"], "choice": "undo_later"});
    budget.done("undo", input);
    let setup = budget.done("get_setup", json!({}));
    assert_eq!(setup["accounts"].as_array().unwrap().len(), 1);
}

#[test]
fn a_category_that_was_put_back_goes_with_what_comes_back_to_it() {
    let budget = Budget::small();
    let books = budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let mut novel = lunch();
    novel["category"] = json!("Books");
    let novel = budget.done("add_transaction", novel)["record"].clone();
    budget.done(
        "edit_transaction",
        json!({"transaction": novel, "category": "Food"}),
    );
    // Nothing is in Books any more. Put back, it is newer than the transaction that was in it.
    budget.undo(books);
    budget.done("redo", json!({ "change": books }));

    let all = budget.done("list_changes", json!({"limit": 100}));
    let mut all = all["changes"].as_array().unwrap().iter();
    let daily = all
        .find(|one| one["did"] == "Added the group Daily")
        .unwrap();
    let input = json!({"change": daily["id"], "choice": "undo_later"});
    budget.done("undo", input);
    assert_eq!(budget.balance("Current"), "10 000.00");
    let setup = budget.done("get_setup", json!({}));
    assert!(!setup.to_string().contains("Books"));
}

/// An earlier step of the same undo puts the category back, so what comes back to it is looked for then too.
#[test]
fn an_undo_of_several_takes_what_comes_back_to_a_deleted_category() {
    let budget = Budget::small();
    let books = budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let mut novel = lunch();
    novel["category"] = json!("Books");
    let novel = budget.done("add_transaction", novel)["record"].clone();
    budget.done(
        "edit_transaction",
        json!({"transaction": novel, "category": "Food"}),
    );
    budget.undo(books);
    budget.done("redo", json!({ "change": books }));
    budget.setup(json!({"action": "delete", "what": "category", "target": "Books"}));

    let all = budget.done("list_changes", json!({"limit": 100}));
    let mut all = all["changes"].as_array().unwrap().iter();
    let daily = all
        .find(|one| one["did"] == "Added the group Daily")
        .unwrap();
    budget.done(
        "undo",
        json!({"change": daily["id"], "choice": "undo_later"}),
    );
    assert_eq!(budget.balance("Current"), "10 000.00");
}

/// The category that the transaction goes back to is not there yet when it is its turn, and an earlier step has
/// taken away the one it was in.
#[test]
fn an_undo_of_several_waits_for_a_deleted_category() {
    let budget = Budget::small();
    let group = budget.setup(json!({"action": "add", "what": "group", "name": "Free time"}));
    for name in ["Books", "Films"] {
        budget.setup(json!({
            "action": "add", "what": "category", "name": name, "group": "Free time"
        }));
    }
    let mut novel = lunch();
    novel["category"] = json!("Films");
    let novel = budget.done("add_transaction", novel)["record"].clone();
    budget.done(
        "edit_transaction",
        json!({"transaction": novel, "category": "Books"}),
    );
    budget.done("assign", json!({"category": "Books", "amount": 20}));
    let all = budget.done("find_transactions", json!({}));
    let mut all = all["transactions"].as_array().unwrap().iter();
    let opening = &all.find(|one| one["kind"] == "opening").unwrap()["id"];
    budget.done(
        "edit_transaction",
        json!({"transaction": opening, "category": "Books"}),
    );
    budget.setup(json!({
        "action": "delete", "what": "category", "target": "Books", "into": "Films"
    }));
    budget.done("undo", json!({"change": group, "choice": "undo_later"}));
    assert_eq!(budget.balance("Current"), "10 000.00");
}

/// The loan is paid from a category that the same undo brings back and takes away again.
#[test]
fn an_undo_of_several_finds_a_deleted_category_that_it_took_away_again() {
    let budget = Budget::small();
    let group = budget.setup(json!({"action": "add", "what": "group", "name": "Free time"}));
    let add = |name: &str| {
        budget.setup(json!({
            "action": "add", "what": "category", "name": name, "group": "Free time"
        }))
    };
    add("Books");
    add("Films");
    let trips = add("Trips");
    budget.undo(trips);
    budget.setup(json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 0,
        "loan": {"payment": 100, "category": "Films"}
    }));
    budget.done("set_loan", json!({"loan": "Bike", "category": "Books"}));
    budget.done("redo", json!({ "change": trips }));
    budget.done("set_loan", json!({"loan": "Bike", "category": "Films"}));
    budget.setup(json!({
        "action": "delete", "what": "category", "target": "Films", "into": "Books"
    }));
    budget.done("undo", json!({"change": group, "choice": "undo_later"}));
    let setup = budget.done("get_setup", json!({}));
    assert_eq!(setup["accounts"].as_array().unwrap().len(), 1);
}

#[test]
fn a_deleted_group_goes_with_the_category_that_comes_back_to_it() {
    let budget = Budget::small();
    let free = budget.setup(json!({"action": "add", "what": "group", "name": "Free time"}));
    let to = |group: &str| {
        budget.setup(json!({
            "action": "move", "what": "category", "target": "Fun", "group": group
        }))
    };
    to("Free time");
    let back = to("Daily");
    budget.undo(free);
    budget.done("redo", json!({ "change": free }));
    budget.undo(back);
    budget.setup(json!({
        "action": "delete", "what": "group", "target": "Free time", "into": "Daily"
    }));
    budget.done("undo", json!({"change": free, "choice": "undo_later"}));
    let setup = budget.done("get_setup", json!({}));
    assert!(!setup.to_string().contains("Free time"));
}

#[test]
fn a_deleted_loan_goes_with_the_goal_that_comes_back_to_it() {
    let budget = Budget::small();
    let bike = budget.setup(json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 0,
        "loan": {"payment": 100}
    }));
    budget.done(
        "set_goal",
        json!({"category": "Debt", "kind": "payment", "loan": "Bike"}),
    );
    let other = budget.done(
        "set_goal",
        json!({"category": "Debt", "kind": "monthly", "amount": 50}),
    );
    budget.undo(bike);
    budget.done("redo", json!({ "change": bike }));
    budget.undo(change(&other));
    budget.setup(json!({"action": "delete", "what": "account", "target": "Bike"}));
    budget.done("undo", json!({"change": bike, "choice": "undo_later"}));
    let setup = budget.done("get_setup", json!({}));
    assert!(!setup.to_string().contains("Bike"));
}

#[test]
fn a_deleted_account_goes_with_the_transaction_that_comes_back_to_it() {
    let budget = Budget::small();
    let group = budget.setup(json!({"action": "add", "what": "group", "name": "Free time"}));
    for name in ["Books", "Films"] {
        budget.setup(json!({
            "action": "add", "what": "category", "name": name, "group": "Free time"
        }));
    }
    let bike = budget.setup(json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 0,
        "loan": {"payment": 100, "category": "Books"}
    }));
    let one = budget.done("add_transaction", lunch())["record"].clone();
    budget.done(
        "edit_transaction",
        json!({"transaction": one, "account": "Bike"}),
    );
    budget.done(
        "edit_transaction",
        json!({
            "transaction": one, "account": "Current", "category": "Films"
        }),
    );
    budget.undo(bike);
    budget.done("redo", json!({ "change": bike }));
    budget.setup(json!({"action": "delete", "what": "account", "target": "Bike"}));
    budget.done("undo", json!({"change": group, "choice": "undo_later"}));
    let setup = budget.done("get_setup", json!({}));
    assert!(!setup.to_string().contains("Bike"));
}

#[test]
fn what_was_changed_back_goes_with_the_change_before_it() {
    let budget = Budget::small();
    let made = budget.done("add_transaction", lunch());
    let lunch = made["record"].clone();
    let one = json!({ "transaction": lunch });
    let deleted = budget.done("delete_transaction", one.clone())["change"].clone();
    let restored = budget.done("restore_transaction", one)["change"].clone();
    let with = budget.balance("Current");

    // The restore gave back what the delete replaced, so it is in the way of undoing it alone.
    let problem = budget.refused("undo", json!({ "change": deleted }));
    assert_eq!(problem.code, Code::NeedsChoice);
    let in_the_way: Vec<_> = problem
        .changes
        .iter()
        .map(|one| json!(one.change))
        .collect();
    assert_eq!(in_the_way, std::slice::from_ref(&restored));

    budget.done("undo", json!({"change": deleted, "choice": "undo_later"}));
    assert_eq!(budget.balance("Current"), with);
    budget.done("undo", json!({ "change": made["change"] }));
    assert_eq!(budget.balance("Current"), "10 000.00");
}

#[test]
fn an_undo_leaves_what_changed_since_in_other_fields() {
    let budget = Budget::small();
    let lunch = budget.done("add_transaction", lunch())["record"].clone();
    let edit = |field: &str, value: &str| {
        let mut input = json!({ "transaction": lunch });
        input[field] = json!(value);
        change(&budget.done("edit_transaction", input))
    };
    let amount = edit("amount", "90");
    edit("title", "Lunch with a friend");
    budget.undo(amount);
    assert_eq!(budget.balance("Current"), "9 920.00");
    let found = budget.done("find_transactions", json!({"text": "With a friend"}));
    assert_eq!(found["transactions"].as_array().unwrap().len(), 1);
}

#[test]
fn what_was_done_again_is_in_the_way_of_a_redo() {
    let budget = Budget::small();
    let lunch = budget.done("add_transaction", lunch())["record"].clone();
    let one = json!({ "transaction": lunch });
    let first = change(&budget.done("delete_transaction", one.clone()));
    budget.undo(first);
    let second = change(&budget.done("delete_transaction", one));

    let problem = budget.refused("redo", json!({ "change": first }));
    assert_eq!(problem.code, Code::Refused);
    let in_the_way: Vec<_> = problem.changes.iter().map(|one| one.change).collect();
    assert_eq!(in_the_way, [second]);

    budget.undo(second);
    budget.done("redo", json!({ "change": first }));
    assert_eq!(budget.balance("Current"), "10 000.00");
}

/// The changes that a refusal names.
fn named(problem: &Problem) -> Vec<i64> {
    problem.changes.iter().map(|one| one.change).collect()
}

/// A later change that has to go too can need what was undone since. That comes first, and not the change that
/// made the transaction.
#[test]
fn an_undo_of_several_names_what_one_of_them_needs() {
    let budget = Budget::small();
    let books = budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let made = budget.done("add_transaction", lunch());
    let edit = |field: &str, value: &str| {
        let mut input = json!({ "transaction": made["record"] });
        input[field] = json!(value);
        change(&budget.done("edit_transaction", input))
    };
    let into = edit("category", "Books");
    edit("category", "Fun");
    edit("category", "Food");
    budget.undo(books);

    let all = json!({"change": into, "choice": "undo_later"});
    let problem = budget.refused("undo", all.clone());
    assert_eq!(problem.code, Code::Refused);
    assert_eq!(named(&problem), [books]);
    assert_eq!(
        problem.next.unwrap(),
        "Redo this one first: Added the category Books in Daily."
    );
    budget.done("redo", json!({ "change": books }));
    budget.done("undo", all);
    assert_eq!(budget.balance("Current"), "9 920.00");
}

/// A change that is undone with a balancing change leaves its records. Undone for good it takes them along, and
/// then a redo that needs them says so.
#[test]
fn a_redo_names_what_was_balanced_and_then_undone_for_good() {
    let budget = Budget::small();
    let made = budget.done("add_transaction", lunch());
    let edit = json!({"transaction": made["record"], "amount": 90});
    let edited = change(&budget.done("edit_transaction", edit));
    let made = change(&made);
    budget.done("undo", json!({"change": made, "choice": "balance"}));
    budget.undo(edited);
    budget.done("redo", json!({ "change": made }));
    budget.undo(made);

    let problem = budget.refused("redo", json!({ "change": edited }));
    assert_eq!(problem.code, Code::Refused);
    assert_eq!(named(&problem), [made]);
    assert!(problem.next.unwrap().starts_with("Redo this one first: "));
    budget.done("redo", json!({ "change": made }));
    budget.done("redo", json!({ "change": edited }));
    assert_eq!(budget.balance("Current"), "9 910.00");
}

/// Nothing brings the transactions of a balancing change back: another one has others.
#[test]
fn a_redo_that_needs_a_balancing_transaction_that_is_gone_says_so() {
    let budget = Budget::small();
    let made = budget.done("add_transaction", lunch());
    let edit = |field: &str, value: &str, transaction: &Value| {
        let mut input = json!({ "transaction": transaction });
        input[field] = json!(value);
        change(&budget.done("edit_transaction", input))
    };
    let first = edit("amount", "90", &made["record"]);
    edit("amount", "95", &made["record"]);
    let balance = json!({"change": first, "choice": "balance"});
    budget.done("undo", balance.clone());
    let found = budget.done("find_transactions", json!({"text": "Balancing change"}));
    let edited = edit("title", "Too much", &found["transactions"][0]["id"]);
    // The edit is in the way of taking the balance out.
    let problem = budget.refused("redo", json!({ "change": first }));
    assert_eq!(named(&problem), [edited]);
    budget.undo(edited);

    budget.done("redo", json!({ "change": first }));
    let is_gone = || {
        let problem = budget.refused("redo", json!({ "change": edited }));
        assert_eq!(problem.code, Code::Refused);
        assert_eq!(named(&problem), [first]);
        let did = &problem.changes[0].did;
        assert_eq!(
            said(&problem),
            format!(
                "The balancing transaction that it changed is gone. It was for this change: {did}. Make the \
                 change again if you still need it."
            )
        );
    };
    is_gone();
    budget.done("undo", json!({"change": first, "choice": "undo_later"}));
    is_gone();
    budget.done("redo", json!({ "change": first }));
    budget.done("undo", balance);
    is_gone();
}

/// The balancing transaction of a change that is undone with one.
fn balancing(budget: &Budget, made: i64) -> i64 {
    budget.done("undo", json!({"change": made, "choice": "balance"}));
    let found = budget.done("find_transactions", json!({"text": "Balancing change"}));
    found["transactions"][0]["id"].as_i64().unwrap()
}

/// An undo that needs the balancing transaction of `made`, which is gone: every choice is refused for that, and
/// none is offered.
fn cannot_be_undone(budget: &Budget, change: i64, made: i64) {
    let detail = budget.done("get_change", json!({ "change": change }));
    assert_eq!(detail["choices"], json!([]));
    assert_eq!(detail["depends"], json!([]));
    assert_eq!(detail["taking_back"], "It cannot go back as things are.");
    for choice in [json!(null), json!("undo_later"), json!("balance")] {
        let problem = budget.refused("undo", json!({"change": change, "choice": choice}));
        assert_eq!(problem.code, Code::Refused);
        assert_eq!(named(&problem), [made]);
        let did = &problem.changes[0].did;
        assert_eq!(
            said(&problem),
            format!(
                "The balancing transaction that it changed is gone. It was for this change: {did}. It cannot be \
                 undone any more. Make a new change if something has to be another way."
            )
        );
    }
}

#[test]
fn an_undo_that_needs_a_balancing_transaction_that_is_gone_says_so() {
    let budget = Budget::small();
    let made = change(&budget.done("add_transaction", lunch()));
    let one = json!({ "transaction": balancing(&budget, made) });
    let deleted = change(&budget.done("delete_transaction", one.clone()));
    let restored = change(&budget.done("restore_transaction", one));
    budget.done("redo", json!({ "change": made }));
    cannot_be_undone(&budget, restored, made);
    cannot_be_undone(&budget, deleted, made);
    // No refusal sends to another change: with the lunch undone and put back it is the same.
    for name in ["undo", "redo"] {
        budget.done(name, json!({ "change": made }));
        cannot_be_undone(&budget, restored, made);
    }
    // Another balancing change has another transaction.
    balancing(&budget, made);
    cannot_be_undone(&budget, restored, made);
    budget.done("redo", json!({ "change": made }));
    assert_eq!(budget.balance("Current"), "9 920.00");
}

/// All that an edit can do to a balancing transaction, and what gives the old value back.
#[test]
fn no_edit_of_a_balancing_transaction_that_is_gone_can_be_undone() {
    let transfer = json!({"from": "Current", "to": "Cash", "amount": 80});
    let split = json!([{"category": "Food", "amount": 50}, {"category": "Fun", "amount": 30}]);
    let title = (
        json!({"title": "Too much"}),
        json!({"title": "Balancing change"}),
    );
    let amount = (json!({"amount": 70}), json!({"amount": 80}));
    let date = (json!({"date": "2026-12-10"}), json!({"date": "2026-12-15"}));
    let food = json!({"category": "Food"});
    let edits = [
        ("add_transaction", title.clone()),
        ("add_transaction", amount.clone()),
        ("add_transaction", date.clone()),
        (
            "add_transaction",
            (json!({"category": "Fun"}), food.clone()),
        ),
        (
            "add_transaction",
            (json!({ "splits": split }), food.clone()),
        ),
        (
            "add_transaction",
            (
                json!({"direction": "spent"}),
                json!({"direction": "received"}),
            ),
        ),
        (
            "add_transaction",
            (json!({"account": "Cash"}), json!({"account": "Current"})),
        ),
        ("transfer", title),
        ("transfer", amount),
        ("transfer", date),
    ];
    for (name, (there, back)) in edits {
        // Both edits stand, or the one is undone.
        for both in [true, false] {
            let budget = Budget::small();
            budget.setup(json!({
                "action": "add", "what": "account", "kind": "cash", "name": "Cash"
            }));
            let input = if name == "transfer" {
                transfer.clone()
            } else {
                lunch()
            };
            let made = change(&budget.done(name, input));
            let one = balancing(&budget, made);
            let edit = |fields: &Value| {
                let mut input = fields.clone();
                input["transaction"] = json!(one);
                change(&budget.done("edit_transaction", input))
            };
            let first = edit(&there);
            // It is not as the balancing change left it.
            let problem = budget.refused("redo", json!({ "change": made }));
            assert_eq!(named(&problem), [first], "{there}");
            if both {
                let second = edit(&back);
                budget.done("redo", json!({ "change": made }));
                cannot_be_undone(&budget, first, made);
                cannot_be_undone(&budget, second, made);
            } else {
                budget.undo(first);
                budget.done("redo", json!({ "change": made }));
                let problem = budget.refused("redo", json!({ "change": first }));
                assert_eq!(named(&problem), [made], "{there}");
            }
            assert_eq!(budget.balance("Current"), "9 920.00", "{there}");
        }
    }
}

/// The change to the balancing transaction has one of its own. That one stays: without it nothing could undo
/// the change again.
#[test]
fn a_redo_keeps_a_balance_that_no_undo_could_give_again() {
    let budget = Budget::small();
    let made = change(&budget.done("add_transaction", lunch()));
    let one = json!({ "transaction": balancing(&budget, made) });
    let deleted = change(&budget.done("delete_transaction", one.clone()));
    let own = json!({ "transaction": balancing(&budget, deleted) });
    budget.done("restore_transaction", one);
    budget.done("redo", json!({ "change": made }));

    let problem = budget.refused("redo", json!({ "change": deleted }));
    assert_eq!(named(&problem), [made]);
    assert_eq!(
        problem.next.unwrap(),
        "Its own balancing transaction stays. Delete that one if you do not need it."
    );
    let deleted = change(&budget.done("delete_transaction", own));
    assert_eq!(budget.balance("Current"), "9 920.00");
    budget.undo(deleted);
    assert_eq!(budget.balance("Current"), "10 000.00");
}

/// One change to a balancing transaction that is gone and to another one, which holds a category.
#[test]
fn an_undo_of_several_names_the_one_whose_balancing_transaction_is_gone() {
    let budget = Budget::small();
    let made = change(&budget.done("add_transaction", lunch()));
    let bus = budget.done(
        "add_transaction",
        json!({"amount": 5, "account": "Current"}),
    );
    let one = balancing(&budget, made);
    let books = budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let both = json!({"transactions": [one, bus["record"]], "category": "Books"});
    let moved = change(&budget.done("set_category", both));
    let back = json!({"transaction": one, "category": "Food"});
    budget.done("edit_transaction", back);
    budget.done("redo", json!({ "change": made }));

    cannot_be_undone(&budget, moved, made);
    let all = json!({"change": books, "choice": "undo_later"});
    let problem = budget.refused("undo", all.clone());
    assert_eq!(named(&problem), [moved, made]);
    let [later, of] = [0, 1].map(|at: usize| &problem.changes[at].did);
    assert_eq!(
        said(&problem),
        format!(
            "This later change would have to go too: {later}. The balancing transaction that it changed is \
             gone. It was for this change: {of}. So neither can be undone this way. Make a new change if \
             something has to be another way."
        )
    );
    // What it says helps: nothing is in the category then.
    let out = json!({"transaction": bus["record"], "category": "Fun"});
    budget.done("edit_transaction", out);
    budget.setup(json!({"action": "delete", "what": "category", "target": "Books"}));
}

/// A change to a balancing transaction that is gone holds no money, so it is not in the way of what needs room
/// on a loan.
#[test]
fn what_was_done_to_a_balancing_transaction_that_is_gone_holds_no_money() {
    let budget = Budget::small();
    budget.setup(json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 1000,
        "loan": {"kind": "interest", "rate": 6, "payment": 400, "category": "Debt"}
    }));
    let more = json!({"amount": 200, "account": "Bike"});
    let more = change(&budget.done("add_transaction", more));
    let pay = |amount| {
        let input = json!({"loan": "Bike", "amount": amount});
        change(&budget.done("record_loan_payment", input))
    };
    let first = pay(500);
    let second = pay(600);
    let one = balancing(&budget, second);
    for date in ["2026-12-10", "2026-12-15"] {
        let edit = json!({"transaction": one, "date": date});
        budget.done("edit_transaction", edit);
    }
    budget.done("redo", json!({ "change": second }));
    assert_eq!(budget.owed("Bike"), "100.00");

    let problem = budget.refused("undo", json!({ "change": more }));
    assert_eq!(problem.code, Code::NeedsChoice);
    assert_eq!(named(&problem), [second, first]);
    budget.done("undo", json!({"change": more, "choice": "undo_later"}));
    assert_eq!(budget.owed("Bike"), "500.00");
}

/// The payment may stay when its money is back, so its money is in the way and not the payment.
#[test]
fn a_redo_asks_for_the_balancing_change_that_was_there() {
    let budget = Budget::small();
    budget.setup(json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 1000,
        "loan": {"kind": "interest", "rate": 6, "payment": 400, "category": "Debt"}
    }));
    let pay = |amount| {
        let input = json!({"loan": "Bike", "amount": amount});
        change(&budget.done("record_loan_payment", input))
    };
    let first = pay(600);
    let paid = budget.done("find_transactions", json!({"account": "Bike"}));
    let payment = paid["transactions"][0]["id"].clone();
    let balance = json!({"change": first, "choice": "balance"});
    budget.done("undo", balance.clone());
    pay(300);
    let edit = json!({"transaction": payment, "amount": 1000});
    let edited = change(&budget.done("edit_transaction", edit));
    budget.undo(edited);
    budget.done("redo", json!({ "change": first }));

    let problem = budget.refused("redo", json!({ "change": edited }));
    assert_eq!(named(&problem), [first]);
    let next = problem.next.unwrap();
    let asks = "Undo this one first, with a balancing change: ";
    assert!(next.starts_with(asks), "{next}");
    budget.done("undo", balance);
    budget.done("redo", json!({ "change": edited }));
    assert_eq!(budget.owed("Bike"), "300.00");
}

/// A balancing change leaves the transaction in its category, so the category cannot go yet.
#[test]
fn a_redo_names_what_a_balancing_change_left_there() {
    let budget = Budget::small();
    budget.setup(json!({
        "action": "add", "what": "category", "name": "Books", "group": "Daily"
    }));
    let mut novel = lunch();
    novel["category"] = json!("Books");
    let added = change(&budget.done("add_transaction", novel));
    budget.undo(added);
    let deleted = budget.setup(json!({
        "action": "delete", "what": "category", "target": "Books"
    }));
    budget.undo(deleted);
    budget.done("redo", json!({ "change": added }));
    budget.done("undo", json!({"change": added, "choice": "balance"}));

    for way in ["Redo", "Undo"] {
        let problem = budget.refused("redo", json!({ "change": deleted }));
        assert_eq!(named(&problem), [added]);
        let next = problem.next.unwrap();
        assert!(
            next.starts_with(&format!("{way} this one first: ")),
            "{next}"
        );
        budget.done(&way.to_lowercase(), json!({ "change": added }));
    }
    budget.done("redo", json!({ "change": deleted }));
}

/// How many accounts Home asks to reconcile.
fn asks(budget: &Budget) -> usize {
    let overview = budget.done("get_overview", json!({}));
    overview["to_do"]["reconcile"].as_array().unwrap().len()
}

#[test]
fn a_new_account_waits_a_week_before_it_asks_to_be_reconciled() {
    let budget = Budget::small();
    assert_eq!(asks(&budget), 0, "its balance was typed today");
    budget.go_to("2026-12-21");
    assert_eq!(asks(&budget), 0);
    budget.go_to("2026-12-22");
    assert_eq!(asks(&budget), 1);
}

#[test]
fn an_account_that_did_not_move_does_not_ask_to_be_reconciled() {
    let budget = Budget::small();
    budget.done("reconcile", json!({"account": "Current", "balance": 10000}));
    budget.go_to("2027-01-15");
    assert_eq!(asks(&budget), 0, "it still has what it matched");
    let paid = change(&budget.done("add_transaction", lunch()));
    assert_eq!(asks(&budget), 1);
    budget.undo(paid);
    assert_eq!(asks(&budget), 0);
}

#[test]
fn a_goal_that_is_put_away_gets_nothing() {
    let budget = Budget::small();
    budget.done(
        "set_goal",
        json!({"category": "Fun", "amount": 600, "by": "2027-02"}),
    );
    budget.setup(json!({"action": "hide", "what": "category", "target": "Fun"}));
    budget.refused("fund_targets", json!({}));
    budget.done("fund_targets", json!({"categories": ["Fun"]}));
}

/// A loan of 1 000.00 at 6%, and the changes that paid 400.00 of it and then the rest.
fn paid_loan(budget: &Budget) -> [i64; 2] {
    budget.setup(json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 1000,
        "loan": {"kind": "interest", "rate": 6, "payment": 400, "category": "Debt"}
    }));
    [400, 600].map(|amount| {
        let input = json!({"loan": "Bike", "amount": amount});
        change(&budget.done("record_loan_payment", input))
    })
}

#[test]
fn no_money_moves_in_a_closed_account() {
    let budget = Budget::small();
    let [first, _] = paid_loan(&budget);
    let paid = budget.done("find_transactions", json!({"account": "Bike"}));
    let payment = json!({"transaction": paid["transactions"][0]["id"]});
    budget.setup(json!({"action": "close", "what": "account", "target": "Bike"}));
    let problem = budget.refused("delete_transaction", payment);
    assert_eq!(said(&problem), "Bike is closed. Reopen it first.");
    let problem = budget.refused("undo", json!({ "change": first }));
    assert_eq!(problem.code, Code::NeedsChoice);
    assert_eq!(problem.changes[0].did, "Closed Bike");
}

#[test]
fn a_payment_that_comes_back_is_not_too_much_either() {
    let budget = Budget::small();
    let [first, _] = paid_loan(&budget);
    budget.undo(first);
    let rest = json!({"loan": "Bike", "amount": 400});
    let again = budget.done("record_loan_payment", rest.clone());
    let problem = budget.refused("redo", json!({ "change": first }));
    let next = problem.next.unwrap().replace('\u{202f}', " ");
    assert_eq!(
        next,
        "Undo this one first: Recorded a payment of 400.00 on Bike."
    );

    budget.done(
        "delete_transaction",
        json!({"transaction": again["record"]}),
    );
    budget.done("record_loan_payment", rest);
    let restore = json!({"transaction": again["record"]});
    let problem = budget.refused("restore_transaction", restore);
    assert_eq!(problem.message, "That would be more than you owe on Bike.");
    assert_eq!(budget.owed("Bike"), "0.00");
}

#[test]
fn a_loan_that_lost_a_transaction_since_says_so() {
    let budget = Budget::small();
    budget.setup(json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 1000, "loan": {}
    }));
    let real = json!({"account": "Bike", "balance": "-900", "adjust": true});
    let matched = change(&budget.done("reconcile", real));
    budget.undo(matched);
    let found = budget.done("find_transactions", json!({"account": "Bike"}));
    let borrowed = &found["transactions"][0]["id"];
    let moved = json!({"transaction": borrowed, "account": "Current"});
    budget.done("edit_transaction", moved);
    let problem = budget.refused("redo", json!({ "change": matched }));
    assert!(problem.next.unwrap().starts_with("Undo this one first: "));
}

/// Nobody opened Kanz for two months. The interest is added as it would have been on the first of each.
#[test]
fn interest_of_several_months_is_added_month_by_month() {
    let budget = Budget::small();
    for name in ["Bike", "Car"] {
        budget.setup(json!({
            "action": "add", "what": "account", "name": name, "balance": 1000,
            "loan": {"kind": "interest", "rate": 6}
        }));
    }
    budget.go_to("2027-02-03");
    let changes = budget.done("list_changes", json!({"limit": 4}));
    let said: Vec<_> = (changes["changes"].as_array().unwrap().iter())
        .map(did)
        .collect();
    assert_eq!(
        said,
        [
            "Interest of 5.03 added to Car",
            "Interest of 5.03 added to Bike",
            "Interest of 5.00 added to Car",
            "Interest of 5.00 added to Bike",
        ]
    );
}

#[test]
fn a_loan_has_interest_from_the_month_it_is_given_a_rate() {
    let budget = Budget::small();
    budget.setup(json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 1000, "loan": {}
    }));
    budget.go_to("2027-03-10");
    budget.done(
        "set_loan",
        json!({"loan": "Bike", "kind": "interest", "rate": 6}),
    );
    budget.go_to("2027-03-11");
    assert_eq!(budget.owed("Bike"), "1 000.00");
    budget.go_to("2027-04-01");
    assert_eq!(budget.owed("Bike"), "1 005.00");
    budget.refused("set_loan", json!({"loan": "Bike", "kind": "lent"}));
}

#[test]
fn interest_that_is_put_back_offers_no_undo() {
    let budget = Budget::small();
    let bike = budget.setup(json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 1000,
        "loan": {"kind": "interest", "rate": 6}
    }));
    budget.go_to("2027-01-01");
    let interest = &budget.done("list_changes", json!({}))["changes"][0];
    assert_eq!(interest["automatic"], true);
    budget.done("undo", json!({"change": bike, "choice": "undo_later"}));
    budget.done("redo", json!({ "change": bike }));
    let again = budget.done("redo", json!({"change": interest["id"]}));
    assert_eq!(again["undo"], Value::Null);
}

/// A loan that is put back has not the interest of this month yet, so that an undo after it is exact. It gets that
/// the next time Kanz looks: on the next day, or when it starts again. A file that somebody touched is no
/// reason to look, and changes nothing about what is added.
#[test]
fn a_loan_that_is_put_back_gets_its_interest_once_at_the_next_look() {
    for (starts, is_touched, day) in [
        (false, false, "2027-01-02"),
        (false, true, "2027-01-02"),
        (true, false, "2027-01-01"),
        (true, true, "2027-01-01"),
    ] {
        let mut budget = Budget::small();
        let bike = budget.setup(json!({
            "action": "add", "what": "account", "name": "Bike", "balance": 1000,
            "loan": {"kind": "interest", "rate": 6}
        }));
        budget.go_to("2027-01-01");
        assert_eq!(budget.owed("Bike"), "1 005.00");
        budget.done("undo", json!({"change": bike, "choice": "undo_later"}));
        budget.done("redo", json!({ "change": bike }));
        // Nothing was added since, so this needs no choice.
        budget.undo(bike);
        budget.done("redo", json!({ "change": bike }));

        if is_touched {
            let path = budget.commands.path();
            let file = fs::File::options().write(true).open(path).unwrap();
            file.set_modified(SystemTime::now()).unwrap();
        }
        assert_eq!(budget.owed("Bike"), "1 000.00", "not before the next look");
        let before = budget.commands.budget().version;
        if starts {
            budget = budget.starts_again();
            assert_eq!(
                budget.commands.budget().version,
                before,
                "opening adds none"
            );
        }
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hears = Arc::clone(&heard);
        (budget.commands).follow(move |one| hears.lock().unwrap().push(one.version));
        budget.go_to(day);

        assert_eq!(budget.owed("Bike"), "1 005.00", "{starts}, {is_touched}");
        assert_eq!(budget.commands.budget().version, before + 1);
        assert_eq!(*heard.lock().unwrap(), [before + 1], "the page is told");
        let last = &budget.done("list_changes", json!({}))["changes"][0];
        assert_eq!(did(last), "Interest of 5.00 added to Bike");
        assert_eq!(
            (&last["automatic"], &last["can_undo"]),
            (&json!(true), &json!(false))
        );

        // It is there, so nobody adds it again. It goes with the loan, and nothing else does.
        let budget = budget.starts_again();
        budget.go_to("2027-01-03");
        assert_eq!(budget.commands.budget().version, before + 1, "not twice");
        let problem = budget.refused("undo", json!({ "change": bike }));
        assert_eq!(problem.code, Code::NeedsChoice);
        budget.done("undo", json!({"change": bike, "choice": "undo_later"}));
        assert_eq!(budget.commands.budget().loans().count(), 0);
    }
}

#[test]
fn money_lent_is_paid_when_some_comes_back() {
    let budget = Budget::small();
    budget.setup(json!({
        "action": "add", "what": "account", "name": "Lent to a friend", "balance": 800,
        "loan": {"kind": "lent", "payment": 200}
    }));
    let loan = json!({"loan": "Lent to a friend"});
    let paid = || budget.done("get_loan", loan.clone())["paid_this_month"].clone();
    assert_eq!(paid(), false);
    budget.done("record_loan_payment", loan.clone());
    assert_eq!(paid(), true);
    let problem = budget.refused(
        "transfer",
        json!({"from": "Lent to a friend", "to": "Current", "amount": 700}),
    );
    assert_eq!(
        said(&problem),
        "That is more than you are owed. Enter 600.00 or less."
    );
}

#[test]
fn an_undo_asks_about_a_balance_on_what_it_made() {
    let budget = Budget::small();
    let made = budget.done("add_transaction", lunch());
    let edit = |amount: i64| {
        let edit = json!({"transaction": made["record"], "amount": amount});
        change(&budget.done("edit_transaction", edit))
    };
    let dearer = edit(90);
    budget.done("undo", json!({"change": dearer, "choice": "balance"}));
    edit(80);
    let problem = budget.refused("undo", json!({ "change": change(&made) }));
    assert_eq!(problem.code, Code::NeedsChoice);
}

/// The transactions with a word in their title.
fn found(budget: &Budget, word: &str) -> Vec<Value> {
    let found = budget.done("find_transactions", json!({ "text": word }));
    found["transactions"].as_array().unwrap().clone()
}

/// What can be done then. A balancing change stays as it was made, whatever comes after it, so the account is
/// equal again only when the later changes go too.
#[test]
fn what_an_undo_offers_leaves_no_balance_for_a_transaction_that_is_gone() {
    for (choice, balance, lunches, balances) in [
        ("undo_later", "10 000.00", 0, vec![]),
        ("balance", "10 010.00", 1, vec!["80.00", "10.00"]),
    ] {
        let budget = Budget::small();
        let made = budget.done("add_transaction", lunch());
        let edit = |amount: i64| {
            let edit = json!({"transaction": made["record"], "amount": amount});
            change(&budget.done("edit_transaction", edit))
        };
        let dearer = edit(90);
        budget.done("undo", json!({"change": dearer, "choice": "balance"}));
        let back = edit(80);
        assert_eq!(budget.balance("Current"), "9 930.00");

        let made = change(&made);
        assert_eq!(
            named(&budget.refused("undo", json!({ "change": made }))),
            [back, dearer]
        );
        let choices = budget.done("get_change", json!({ "change": made }))["choices"].clone();
        let choices = choices.as_array().unwrap().iter();
        assert!(choices.clone().any(|one| one["choice"] == choice));
        assert_eq!(choices.count(), 2);

        budget.done("undo", json!({"change": made, "choice": choice}));
        assert_eq!(budget.balance("Current"), balance, "{choice}");
        assert_eq!(found(&budget, "Bakery").len(), lunches, "{choice}");
        let left = found(&budget, "Balancing change");
        let left: Vec<_> = left.iter().map(|one| text(&one["amount"])).collect();
        assert_eq!(left, balances, "{choice}");
    }
}

/// Two later changes that cancel each other out still stand, whatever they changed.
#[test]
fn an_undo_names_later_changes_that_cancel_each_other_out() {
    fn edits(budget: &Budget, made: &Value, two: [Value; 2]) -> [i64; 3] {
        let [there, back] = two.map(|mut edit| {
            edit["transaction"] = made["record"].clone();
            change(&budget.done("edit_transaction", edit))
        });
        [change(made), there, back]
    }
    fn setup(budget: &Budget, what: &str, add: Value) -> [i64; 3] {
        let rename = |from: &str, to: &str| {
            budget.setup(json!({
                "action": "rename", "what": what, "target": from, "name": to
            }))
        };
        let made = budget.setup(add);
        [made, rename("Books", "Films"), rename("Films", "Books")]
    }
    type Make = fn(&Budget) -> [i64; 3];
    let all: [(&str, Make); 10] = [
        ("an amount", |budget| {
            let made = budget.done("add_transaction", lunch());
            edits(
                budget,
                &made,
                [json!({"amount": 90}), json!({"amount": 80})],
            )
        }),
        ("an amount, and both are balanced", |budget| {
            let made = budget.done("add_transaction", lunch());
            let amounts = [json!({"amount": 90}), json!({"amount": 80})];
            let [made, there, back] = edits(budget, &made, amounts);
            for one in [there, back] {
                budget.done("undo", json!({"change": one, "choice": "balance"}));
            }
            [made, there, back]
        }),
        ("an account", |budget| {
            budget.setup(json!({
                "action": "add", "what": "account", "kind": "cash", "name": "Cash"
            }));
            let made = budget.done("add_transaction", lunch());
            let to = |account: &str| json!({ "account": account });
            edits(budget, &made, [to("Cash"), to("Current")])
        }),
        ("a deletion", |budget| {
            let made = budget.done("add_transaction", lunch());
            let one = json!({"transaction": made["record"]});
            let deleted = change(&budget.done("delete_transaction", one.clone()));
            let restored = change(&budget.done("restore_transaction", one));
            [change(&made), deleted, restored]
        }),
        ("a split", |budget| {
            let split = |food: i64, fun: i64| {
                json!({"amount": food + fun, "splits": [
                    {"category": "Food", "amount": food}, {"category": "Fun", "amount": fun}
                ]})
            };
            let mut market = split(50, 30);
            market["account"] = json!("Current");
            let made = budget.done("add_transaction", market);
            edits(budget, &made, [split(50, 40), split(50, 30)])
        }),
        ("a transfer", |budget| {
            budget.setup(json!({
                "action": "add", "what": "account", "kind": "cash", "name": "Cash"
            }));
            let move_it = json!({"from": "Current", "to": "Cash", "amount": 80});
            let made = budget.done("transfer", move_it);
            edits(
                budget,
                &made,
                [json!({"amount": 90}), json!({"amount": 80})],
            )
        }),
        ("a category", |budget| {
            let add = json!({
                "action": "add", "what": "category", "name": "Books", "group": "Daily"
            });
            setup(budget, "category", add)
        }),
        ("an account of its own", |budget| {
            let add = json!({
                "action": "add", "what": "account", "kind": "cash", "name": "Books"
            });
            setup(budget, "account", add)
        }),
        ("a goal", |budget| {
            [100, 200, 100].map(|amount| {
                let goal = json!({"category": "Fun", "kind": "monthly", "amount": amount});
                change(&budget.done("set_goal", goal))
            })
        }),
        ("a goal that was removed", |budget| {
            let goal = json!({"category": "Fun", "kind": "monthly", "amount": 100});
            let remove = json!({"category": "Fun", "remove": true});
            budget.done("set_goal", goal.clone());
            [remove.clone(), goal, remove].map(|one| change(&budget.done("set_goal", one)))
        }),
    ];
    for (what, make) in all {
        let budget = Budget::small();
        let [made, there, back] = make(&budget);
        let problem = budget.refused("undo", json!({ "change": made }));
        assert_eq!(problem.code, Code::NeedsChoice, "{what}");
        assert_eq!(named(&problem), [back, there], "{what}");
        budget.done("undo", json!({"change": made, "choice": "undo_later"}));
        let all = budget.done("list_changes", json!({"limit": 3}));
        let undone = all["changes"].as_array().unwrap().iter();
        assert!(undone.clone().all(|one| one["undone"] == true), "{what}");
        assert_eq!(budget.balance("Current"), "10 000.00", "{what}");
    }
}

/// Undo is per field, so what was done to another field is no reason to ask.
#[test]
fn an_undo_asks_nothing_when_another_field_was_changed_there_and_back() {
    let budget = Budget::small();
    let made = budget.done("add_transaction", lunch());
    let edit = |field: &str, value: Value| {
        let mut input = json!({ "transaction": made["record"] });
        input[field] = value;
        change(&budget.done("edit_transaction", input))
    };
    let named = edit("title", json!("Lunch"));
    edit("amount", json!(90));
    edit("amount", json!(80));
    budget.undo(named);
    assert_eq!(found(&budget, "Bakery").len(), 1);
}

/// The balancing transaction goes with the edit it was for. What was done to it goes too.
#[test]
fn an_undo_of_several_takes_what_was_done_to_a_balancing_transaction() {
    let budget = Budget::small();
    let made = budget.done("add_transaction", lunch());
    let edit = |field: &str, value: Value, transaction: &Value| {
        let mut input = json!({ "transaction": transaction });
        input[field] = value;
        change(&budget.done("edit_transaction", input))
    };
    let dearer = edit("amount", json!(90), &made["record"]);
    budget.done("undo", json!({"change": dearer, "choice": "balance"}));
    let balancing = found(&budget, "Balancing change")[0]["id"].clone();
    let there = edit("title", json!("Too much"), &balancing);
    let back = edit("title", json!("Balancing change"), &balancing);

    let all = json!({"change": change(&made), "choice": "undo_later"});
    budget.done("undo", all);
    assert_eq!(budget.balance("Current"), "10 000.00");
    let all = budget.done("list_changes", json!({"limit": 10}));
    let all = all["changes"].as_array().unwrap();
    for one in [there, back] {
        let one = all.iter().find(|other| other["id"] == one).unwrap();
        assert_eq!(one["undone"], true, "{}", one["did"]);
    }
}
