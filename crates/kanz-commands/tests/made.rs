//! The day a change was made, for one that another machine of the owner's sends later (R19 and R32
//! in `docs/architecture/sync.md`).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use jiff::tz::{Offset, TimeZone};
use kanz_commands::{ALL, Caller, Clock, Commands, Door, Limits, Who, token_hash};
use kanz_core::Date;
use kanz_ops::{Code, Problem};
use kanz_store::Numbers;
use serde_json::{Value, json};

const DEVICE: Caller = Caller {
    door: Door::App,
    who: Who::Device(1_000_001),
};

struct Main {
    commands: Commands,
    _folder: tempfile::TempDir,
}

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

impl Main {
    /// 4 000.00 in a current account and 500.00 in cash on a day, three categories, and a friend who
    /// owes 800.00.
    fn on(day: &str) -> Self {
        Self::within(TimeZone::UTC, day)
    }

    fn within(zone: TimeZone, day: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let clock = Clock::fixed(zone, 0);
        clock.set(date(day), 9, 0);
        let path = folder.path().join("kanz.db");
        let main = Self {
            commands: Commands::open(&path, clock, Limits::default()).unwrap(),
            _folder: folder,
        };
        let hash = token_hash("laptop");
        main.commands.add_device("Laptop", &hash).unwrap();
        let make = |name: &str, input: Value| {
            let answer = main.commands.call(name, input, Caller::OWNER);
            answer.unwrap_or_else(|problem| panic!("{name}: {problem}"));
        };
        make(
            "start_budget",
            json!({"currency": "MAD", "account": {"name": "Current", "balance": 4000}}),
        );
        for input in [
            json!({"what": "account", "name": "Cash", "kind": "cash", "balance": 500}),
            json!({"what": "group", "name": "Daily"}),
            json!({"what": "category", "name": "Food", "group": "Daily"}),
            json!({"what": "category", "name": "Fun", "group": "Daily"}),
            json!({"what": "category", "name": "Debt", "group": "Daily"}),
            json!({"what": "account", "name": "Lent", "balance": 800, "loan": {"kind": "lent"}}),
        ] {
            let mut input = input;
            input["action"] = json!("add");
            make("manage_setup", input);
        }
        main
    }

    /// A car loan of 1 200.00 with 12 % a year, which is 12.00 for the first month.
    fn with_interest(self) -> Self {
        self.done(
            "manage_setup",
            json!({
                "action": "add", "what": "account", "name": "Car loan", "balance": 1200,
                "loan": {"kind": "interest", "rate": 12, "payment": 200, "category": "Debt"}
            }),
        );
        self
    }

    fn go_to(&self, day: &str) {
        self.commands.clock().set(date(day), 9, 0);
    }

    fn call(&self, caller: Caller, name: &str, input: Value) -> Result<Value, Problem> {
        let before = self.commands.budget().version;
        let answer = self.commands.call(name, input, caller);
        let problems = self.commands.check().unwrap();
        assert!(problems.is_empty(), "after {name}: {problems:?}");
        if answer.is_err() {
            assert_eq!(self.commands.budget().version, before, "{name} is refused");
        }
        answer
    }

    fn done(&self, name: &str, input: Value) -> Value {
        self.call(Caller::OWNER, name, input)
            .unwrap_or_else(|problem| panic!("{name}: {problem}"))
    }

    /// From a device that made it at noon on a day, on Greenwich time.
    fn later(&self, name: &str, mut input: Value, made_on: &str) -> Result<Value, Problem> {
        let noon = i64::from(date(made_on).days_since_epoch()) * 86_400 + 43_200;
        input["made_at"] = json!(noon);
        input["made_on"] = json!(made_on);
        self.call(DEVICE, name, input)
    }

    fn sent(&self, name: &str, input: Value, made_on: &str) -> Value {
        self.later(name, input, made_on)
            .unwrap_or_else(|problem| panic!("{name}: {problem}"))
    }

    /// What is still owed on the car loan, in units.
    fn owed(&self) -> i64 {
        let budget = self.commands.budget();
        let loan = budget.loans().find(|loan| loan.rate > 0).unwrap();
        -budget.balance(loan.account).milli() / 1000
    }

    /// The interest there is, by its day.
    fn interest(&self) -> Vec<String> {
        let found = self.done("find_transactions", json!({"account": "Car loan"}));
        let all = found["transactions"].as_array().unwrap().iter();
        let interest = all.filter(|one| one["kind"] == "interest");
        let mut days: Vec<_> = interest
            .map(|one| one["date"].as_str().unwrap().to_owned())
            .collect();
        days.sort();
        days
    }
}

/// The day of the only transaction an answer has made.
fn day_of(answer: &Value) -> &str {
    let made: Vec<_> = answer["patch"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|one| one["entity"] == "transaction")
        .map(|one| one["after"]["date"].as_str().unwrap())
        .collect();
    assert_eq!(made.len(), 1, "{answer}");
    made[0]
}

type Before = Vec<(&'static str, Value)>;

/// Each write, and what comes before it. `it` is a transaction that was just added.
fn writes(it: i64) -> Vec<(&'static str, Value, Before)> {
    let goal = json!({"category": "Food", "kind": "monthly", "amount": 900});
    let spent = json!({"amount": 30, "account": "Cash", "title": "Bakery", "category": "Fun"});
    let purse = json!({
        "action": "add", "what": "account", "name": "Purse", "kind": "cash", "balance": 40
    });
    vec![
        ("add_transaction", spent, vec![]),
        (
            "edit_transaction",
            json!({"transaction": it, "amount": 40}),
            vec![],
        ),
        ("delete_transaction", json!({"transaction": it}), vec![]),
        (
            "restore_transaction",
            json!({"transaction": it}),
            vec![("delete_transaction", json!({"transaction": it}))],
        ),
        (
            "set_category",
            json!({"transactions": [it], "category": "Food"}),
            vec![],
        ),
        (
            "transfer",
            json!({"from": "Current", "to": "Cash", "amount": 50}),
            vec![],
        ),
        ("assign", json!({"category": "Food", "add": 100}), vec![]),
        (
            "move_money",
            json!({"from": "Food", "to": "Fun", "amount": 20}),
            vec![],
        ),
        ("fund_targets", json!({}), vec![("set_goal", goal)]),
        ("cover_overspending", json!({}), vec![]),
        (
            "set_goal",
            json!({"category": "Food", "amount": 600, "by": "2029-06"}),
            vec![],
        ),
        ("pin_category", json!({"category": "Food"}), vec![]),
        ("set_note", json!({"text": "Ask first"}), vec![]),
        (
            "reconcile",
            json!({"account": "Cash", "balance": 480, "adjust": true}),
            vec![],
        ),
        (
            "record_loan_payment",
            json!({"loan": "Lent", "amount": 100}),
            vec![],
        ),
        (
            "set_loan",
            json!({"loan": "Lent", "who": "Somebody"}),
            vec![],
        ),
        ("manage_setup", purse, vec![]),
        ("update_settings", json!({"currency": "EUR"}), vec![]),
        ("undo", json!({}), vec![]),
        ("redo", json!({}), vec![("undo", json!({}))]),
    ]
}

/// What a write does is the same, whether it is sent on the day it was made or on another one: the
/// last day of a month, of a year and of February in a leap year, before and after it here.
#[test]
fn a_change_does_what_it_did_on_its_own_day() {
    let tried: BTreeSet<_> = writes(0).iter().map(|(name, ..)| *name).collect();
    let all = ALL.iter().filter(|one| one.writes()).map(|one| one.name());
    // Without a budget there is nothing to send to: a copy has one from its first day.
    let all: BTreeSet<_> = all.filter(|name| *name != "start_budget").collect();
    assert_eq!(tried, all, "every write is tried here");
    for (made_on, here) in [
        ("2026-12-31", "2027-01-02"),
        ("2027-01-01", "2026-12-31"),
        ("2027-01-31", "2027-02-20"),
        ("2028-02-29", "2028-03-01"),
        ("2028-03-01", "2028-02-28"),
        ("2027-04-30", "2027-04-30"),
    ] {
        let (own, other) = (Main::on("2026-12-01"), Main::on("2026-12-01"));
        for at in 0..tried.len() {
            let both = |name: &str, input: Value| {
                let answers = [&own, &other].map(|main| {
                    main.go_to(made_on);
                    main.done(name, input.clone())
                });
                assert_eq!(answers[0], answers[1], "{name}");
                answers[0]["record"].as_i64()
            };
            let spent = json!({
                "amount": 30, "account": "Cash", "title": "Bakery", "category": "Fun"
            });
            let it = both("add_transaction", spent).unwrap();
            let (name, mut input, before) = writes(it).swap_remove(at);
            for (name, input) in before {
                both(name, input);
            }
            input["patch"] = json!(true);
            let expected = own.done(name, input.clone());
            other.go_to(here);
            let answer = other.sent(name, input, made_on);
            assert_eq!(
                answer, expected,
                "{name} made on {made_on} and saved on {here}"
            );
        }
    }
}

#[test]
fn a_change_made_on_31_december_and_sent_on_2_january_is_in_december() {
    let main = Main::on("2026-12-31");
    main.go_to("2027-01-02");
    let input = json!({
        "amount": 30, "account": "Cash", "title": "Bakery", "category": "Fun", "patch": true
    });
    assert_eq!(
        day_of(&main.sent("add_transaction", input, "2026-12-31")),
        "2026-12-31"
    );
    main.sent(
        "assign",
        json!({"category": "Food", "add": 70}),
        "2026-12-31",
    );
    let assigned = |month: &str| {
        let month = main.done("get_month", json!({"month": month}));
        month["assigned"]["milli"].as_i64().unwrap()
    };
    assert_eq!((assigned("2026-12"), assigned("2027-01")), (70_000, 0));
}

/// The year begins 26 hours earlier at one end of the world than at the other.
#[test]
fn a_change_from_another_time_zone_keeps_its_day() {
    let (first, last) = (Offset::constant(14), Offset::constant(-12));
    let input = json!({"amount": 5, "account": "Cash", "title": "Bakery", "patch": true});
    let send = |main: &Main, from: &Clock| {
        let now = from.now();
        let mut input = input.clone();
        input["made_at"] = json!(now.at);
        input["made_on"] = json!(now.today);
        // It takes a while to get here.
        let clock = main.commands.clock();
        let there = clock.date(now.at);
        let time = clock.time(now.at);
        let (hour, minute) = time.split_once(':').unwrap();
        clock.set(
            there,
            hour.parse().unwrap(),
            minute.parse::<u8>().unwrap() + 1,
        );
        main.call(DEVICE, "add_transaction", input).unwrap()
    };
    let ahead = Clock::fixed(TimeZone::fixed(first), 0);
    ahead.set(date("2027-01-01"), 1, 0);
    let main = Main::within(TimeZone::fixed(last), "2026-12-30");
    assert_eq!(day_of(&send(&main, &ahead)), "2027-01-01");
    assert_eq!(main.commands.clock().now().today, date("2026-12-30"));

    let behind = Clock::fixed(TimeZone::fixed(last), 0);
    behind.set(date("2026-12-30"), 23, 0);
    let main = Main::within(TimeZone::fixed(first), "2026-12-30");
    assert_eq!(day_of(&send(&main, &behind)), "2026-12-30");
    assert_eq!(main.commands.clock().now().today, date("2027-01-01"));
}

#[test]
fn a_change_of_1_january_is_saved_on_31_december_and_one_of_3_january_is_refused() {
    let main = Main::on("2026-12-31");
    let input = json!({"amount": 5, "account": "Cash", "title": "Bakery", "patch": true});
    for day in ["2027-01-01", "2027-01-02"] {
        assert_eq!(
            day_of(&main.sent("add_transaction", input.clone(), day)),
            day
        );
    }
    for name in ["add_transaction", "undo"] {
        let input = if name == "undo" {
            json!({})
        } else {
            input.clone()
        };
        let refused = main.later(name, input, "2027-01-03").unwrap_err();
        assert_eq!(refused.code, Code::InvalidInput);
        assert_eq!(
            refused.message,
            "This was made on 2027-01-03, and here it is 2026-12-31. The clock of one of the two is \
             wrong."
        );
    }
    let list = main.done("list_changes", json!({"month": "2026-12", "limit": 2}));
    let (later, first) = (&list["changes"][0], &list["changes"][1]);
    assert_eq!(
        (&first["date"], &first["day"]),
        (&json!("2026-12-31"), &json!("Today"))
    );
    assert_eq!(
        first["made"],
        json!({"date": "2027-01-01", "text": "Made Fri 1 Jan 2027"})
    );
    assert_eq!(later["made"]["date"], "2027-01-02");
}

/// History says when it was saved, and when it was made if that was another day.
#[test]
fn history_has_both_days_when_they_differ() {
    let main = Main::on("2026-12-31");
    main.go_to("2027-01-02");
    let input = json!({"amount": 30, "account": "Cash", "title": "Bakery"});
    let looked = |change: &Value| {
        let detail = main.done("get_change", json!({"change": change["change"]}));
        let words = detail["words"].as_str().unwrap().to_owned();
        (detail["change"].clone(), words)
    };
    let (one, words) = looked(&main.sent("add_transaction", input.clone(), "2026-12-31"));
    assert_eq!(
        (&one["date"], &one["day"]),
        (&json!("2027-01-02"), &json!("Today"))
    );
    assert_eq!(
        one["made"],
        json!({"date": "2026-12-31", "text": "Made Thu 31 Dec 2026"})
    );
    assert!(
        words.ends_with(" Today at 09:00. Made Thu 31 Dec 2026."),
        "{words}"
    );
    let (one, words) = looked(&main.sent("add_transaction", input.clone(), "2027-01-01"));
    assert_eq!(one["made"]["text"], "Made yesterday");
    assert!(
        words.ends_with(" Today at 09:00. Made yesterday."),
        "{words}"
    );
    // On the same day, and for whoever is no device, there is nothing to tell.
    for answer in [
        main.sent("add_transaction", input.clone(), "2027-01-02"),
        main.done("add_transaction", input),
    ] {
        let (one, words) = looked(&answer);
        assert!(!one.as_object().unwrap().contains_key("made"), "{one}");
        assert!(words.ends_with(" Today at 09:00."), "{words}");
    }
    // Undone another day, it was still made on its own.
    main.go_to("2027-01-04");
    let first = main.done("list_changes", json!({"limit": 4}))["changes"][3].clone();
    assert_eq!(first["made"]["text"], "Made Thu 31 Dec 2026");
    main.done("undo", json!({"change": first["id"], "choice": null}));
    let (undone, _) = looked(&json!({"change": first["id"]}));
    assert_eq!(
        (&undone["undone"], &undone["made"]),
        (&json!(true), &first["made"])
    );
}

/// R19: what decides is who says the day. It is not how long the change took to get here.
#[test]
fn history_has_the_day_of_a_device_also_in_the_second_it_was_made() {
    let main = Main::on("2026-12-15");
    let clock = main.commands.clock();
    let input = json!({"amount": 5, "account": "Cash", "title": "Bakery"});
    // On the copy, an hour ahead, it is 00:30 on 1 January.
    clock.set(date("2026-12-31"), 23, 30);
    let mut ahead = input.clone();
    ahead["made_at"] = json!(clock.now().at);
    ahead["made_on"] = json!("2027-01-01");
    let at_once = main.call(DEVICE, "add_transaction", ahead.clone()).unwrap();
    clock.set(date("2026-12-31"), 23, 31);
    let later = main.call(DEVICE, "add_transaction", ahead).unwrap();
    for answer in [at_once, later] {
        let detail = main.done("get_change", json!({"change": answer["change"]}));
        assert_eq!(detail["change"]["day"], "Today");
        assert_eq!(
            detail["change"]["made"],
            json!({"date": "2027-01-01", "text": "Made Fri 1 Jan 2027"})
        );
    }
}

/// R19: the same file read where the days are others, as on a copy or after a journey.
#[test]
fn a_change_that_was_saved_as_it_was_made_has_no_other_day_in_another_time_zone() {
    let main = Main::on("2026-12-15");
    main.commands.clock().set(date("2026-12-31"), 23, 30);
    let input = json!({"amount": 5, "account": "Cash", "title": "Bakery"});
    let own = main.done("add_transaction", input.clone())["change"].clone();
    // A device that says nothing of the time is like anybody else.
    let plain = main.call(DEVICE, "add_transaction", input.clone()).unwrap();
    let told = main.sent("add_transaction", input, "2026-12-31")["change"].clone();
    let Main { commands, _folder } = main;
    let at = commands.clock().now().at;
    let path = commands.path().to_owned();
    drop(commands);
    let clock = Clock::fixed(TimeZone::fixed(Offset::constant(9)), at);
    let there = Commands::open(&path, clock, Limits::default()).unwrap();
    let seen = |change: &Value| {
        let input = json!({"change": change});
        there.call("get_change", input, Caller::OWNER).unwrap()["change"].clone()
    };
    for change in [&own, &plain["change"]] {
        let one = seen(change);
        assert_eq!(one["date"], "2027-01-01");
        assert!(!one.as_object().unwrap().contains_key("made"), "{one}");
    }
    assert_eq!(seen(&told)["made"]["date"], "2026-12-31");
}

/// R19: the clock of a laptop that starts in 1970 would give a loan 56 years of interest.
#[test]
fn a_change_from_before_the_budget_is_refused() {
    let main = Main::on("2026-12-15");
    main.go_to("2027-03-10");
    let loan = json!({
        "action": "add", "what": "account", "name": "Car loan", "balance": 1200,
        "loan": {"kind": "interest", "rate": 12, "payment": 200, "category": "Debt"}
    });
    let version = main.commands.budget().version;
    for (day, based_on) in [
        ("1970-01-01", None),
        ("2026-12-12", None),
        ("2026-12-12", Some(version)),
    ] {
        let mut input = loan.clone();
        input["based_on"] = json!(based_on);
        for (name, input) in [("manage_setup", input), ("undo", json!({}))] {
            let refused = main.later(name, input, day).unwrap_err();
            assert_eq!(refused.code, Code::InvalidInput);
            assert_eq!(
                refused.message,
                format!(
                    "This was made on {day}, and the budget began on 2026-12-15. The clock of one \
                     of the two is wrong."
                )
            );
        }
    }
    // Where the budget began it can have been two days earlier.
    main.sent("manage_setup", loan, "2026-12-13");
}

/// R19 and R26: `based_on` is the version it was compared at last. That can be a version of today for
/// a change that waited on a copy for months, and it keeps its day all the same.
#[test]
fn a_change_that_waited_long_keeps_its_day_after_it_was_compared_again() {
    let main = Main::on("2026-12-15");
    main.go_to("2027-03-10");
    main.done("assign", json!({"category": "Fun", "add": 5}));
    let version = main.commands.budget().version;
    let input = json!({
        "amount": 5, "account": "Cash", "title": "Bakery", "patch": true, "based_on": version
    });
    let made = main.sent("add_transaction", input, "2026-12-31");
    assert_eq!(day_of(&made), "2026-12-31");
}

#[test]
fn only_a_device_says_when_a_change_was_made() {
    let main = Main::on("2026-12-15");
    for name in ["one", "two", "three"] {
        main.commands.connect(name, "token").unwrap();
    }
    let who = |door, who| Caller { door, who };
    let input = json!({"amount": 5, "account": "Cash", "title": "Bakery"});
    let with = |fields: Value| {
        let mut input = input.clone();
        input
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        input
    };
    let (at, on) = (
        json!({"made_at": 1_797_325_918}),
        json!({"made_on": "2026-12-15"}),
    );
    let both = json!({"made_at": 1_797_325_918, "made_on": "2026-12-15"});
    let neither = json!({"made_at": null, "made_on": null});
    for caller in [
        Caller::OWNER,
        who(Door::Mcp, Who::Assistant(2)),
        who(Door::Api, Who::Script(3)),
    ] {
        for fields in [&at, &on, &both] {
            for dry_run in [false, true] {
                let mut input = with(fields.clone());
                input["dry_run"] = json!(dry_run);
                let refused = main.call(caller, "add_transaction", input).unwrap_err();
                assert_eq!(refused.code, Code::InvalidInput);
                assert!(
                    refused.message.starts_with("Only another device"),
                    "{refused}"
                );
            }
            for name in ["undo", "redo"] {
                let refused = main.call(caller, name, fields.clone()).unwrap_err();
                assert!(
                    refused.message.starts_with("Only another device"),
                    "{refused}"
                );
            }
        }
        main.call(caller, "add_transaction", with(neither.clone()))
            .unwrap();
        main.call(caller, "add_transaction", input.clone()).unwrap();
    }
    // A device gives both or neither.
    for fields in [at, on] {
        let refused = main
            .call(DEVICE, "add_transaction", with(fields))
            .unwrap_err();
        assert_eq!(refused.message, "made_at and made_on come together.");
    }
    main.call(DEVICE, "add_transaction", input.clone()).unwrap();
    // Nobody is told of the two.
    for one in ALL.iter() {
        let fields = one.input_schema()["properties"].to_string();
        assert!(!fields.contains("made_"), "{}", one.name());
    }
}

/// R32: the interest up to the month comes first, once, and only with the change.
#[test]
fn the_interest_of_a_month_that_has_not_begun_here_comes_first() {
    let main = Main::on("2026-12-01").with_interest();
    main.go_to("2026-12-31");
    main.done("get_overview", json!({}));
    let told = Arc::new(Mutex::new(Vec::new()));
    let tells = Arc::clone(&told);
    let tell = move |one: Arc<kanz_commands::Published>| {
        tells.lock().unwrap().push((one.version, one.did.clone()));
    };
    main.commands.follow(tell);
    let version = main.commands.budget().version;
    let pay = json!({"loan": "Car loan", "amount": 200, "patch": true});

    // Neither a dry run nor a refusal leaves any.
    let mut dry = pay.clone();
    dry["dry_run"] = json!(true);
    let dry = main.sent("record_loan_payment", dry, "2027-01-01");
    let refused = main.later(
        "assign",
        json!({"category": "Nowhere", "add": 5}),
        "2027-01-01",
    );
    assert_eq!(refused.unwrap_err().code, Code::NotFound);
    assert_eq!(
        (main.commands.budget().version, &dry["version"]),
        (version, &json!(version))
    );
    assert_eq!(main.interest(), [""; 0]);
    assert!(told.lock().unwrap().is_empty());

    // It is no change of anybody else, though it touched the same loan.
    let mut based = pay.clone();
    based["based_on"] = json!(version);
    let paid = main.sent("record_loan_payment", based, "2027-01-01");
    assert_eq!(
        (&paid["did"], &paid["effect"]),
        (&dry["did"], &dry["effect"])
    );
    assert_eq!(paid["version"], version + 2);
    assert_eq!(main.interest(), ["2027-01-01"]);
    let said: Vec<_> = told.lock().unwrap().drain(..).collect();
    assert_eq!(
        said.iter().map(|one| one.0).collect::<Vec<_>>(),
        [version + 1, version + 2]
    );
    assert!(said[0].1.starts_with("Interest of 12.00"), "{said:?}");

    // There is none again: not with the next change, not when its terms change on a day before, and
    // not when the month begins here.
    main.sent("record_loan_payment", pay, "2027-01-02");
    main.done("set_loan", json!({"loan": "Car loan", "kind": "flexible"}));
    main.done(
        "set_loan",
        json!({"loan": "Car loan", "kind": "interest", "rate": 12}),
    );
    main.go_to("2027-01-01");
    assert_eq!(main.interest(), ["2027-01-01"]);
    main.go_to("2027-02-01");
    assert_eq!(main.interest(), ["2027-01-01", "2027-02-01"]);
}

/// What was changed since is still in the way. The copy finds out what that was (R26).
#[test]
fn a_change_of_the_next_month_is_compared_before_its_interest() {
    let main = Main::on("2026-12-01").with_interest();
    main.go_to("2026-12-31");
    let version = main.commands.budget().version;
    main.done("set_loan", json!({"loan": "Car loan", "payment": 300}));
    let mine = json!({"loan": "Car loan", "payment": 250, "based_on": version});
    let refused = main.later("set_loan", mine, "2027-01-01").unwrap_err();
    assert_eq!(refused.code, Code::Stale);
    assert_eq!(main.interest(), [""; 0]);
}

/// The same for an undo: the interest that comes first is nothing its maker had to see.
#[test]
fn an_undo_of_the_next_month_is_compared_before_its_interest() {
    let main = Main::on("2026-12-01").with_interest();
    main.go_to("2026-12-31");
    main.done("set_loan", json!({"loan": "Car loan", "payment": 300}));
    let version = main.commands.budget().version;
    let undo = json!({"based_on": version});
    let undone = main.sent("undo", undo.clone(), "2027-01-01");
    assert_eq!(undone["version"], version + 2);
    assert_eq!(main.interest(), ["2027-01-01"]);

    // What somebody else did is in the way, and then there is no interest either.
    let main = Main::on("2026-12-01").with_interest();
    main.go_to("2026-12-31");
    main.done("set_loan", json!({"loan": "Car loan", "payment": 300}));
    main.done("set_loan", json!({"loan": "Car loan", "payment": 350}));
    let refused = main.later("undo", undo, "2027-01-01").unwrap_err();
    assert_eq!(refused.code, Code::Stale);
    assert_eq!(main.interest(), [""; 0]);
}

/// A loan that began in December has interest in January, also when it is told of in January.
#[test]
fn a_change_of_a_month_that_is_over_brings_the_interest_since() {
    let main = Main::on("2026-12-31");
    main.go_to("2027-02-02");
    main.done("get_overview", json!({}));
    let loan = json!({
        "action": "add", "what": "account", "name": "Car loan", "balance": 1200,
        "loan": {"kind": "interest", "rate": 12, "payment": 200, "category": "Debt"}
    });
    main.sent("manage_setup", loan, "2026-12-31");
    let version = main.commands.budget().version;
    assert_eq!(main.interest(), ["2027-01-01", "2027-02-01"]);
    assert_eq!(
        main.commands.budget().version,
        version,
        "it did not wait for the next request"
    );
}

/// R32: whoever looked at a loan on 31 January did not see the interest of February.
#[test]
fn a_loan_reconciled_on_31_january_keeps_its_interest_of_february() {
    // The balance on the day, whether it is adjusted, and what is owed in the end.
    for (balance, adjust, owed) in [
        (-1200, true, 1212),
        (-1200, false, 1212),
        (-1190, true, 1202),
        (-1190, false, 1212),
    ] {
        let input = json!({
            "account": "Car loan", "balance": balance, "adjust": adjust, "patch": true
        });
        let [own, main] = [(); 2].map(|()| Main::on("2027-01-05").with_interest());
        own.go_to("2027-01-31");
        main.go_to("2027-02-02");
        assert_eq!(main.interest(), ["2027-02-01"]);
        let on_the_day = own.call(Caller::OWNER, "reconcile", input.clone());
        match (on_the_day, main.later("reconcile", input, "2027-01-31")) {
            (Ok(mut on_the_day), Ok(later)) => {
                assert_eq!(later["did"], on_the_day["did"]);
                if balance == -1190 {
                    // The interest took a number before it.
                    on_the_day["patch"][0]["after"]["id"] =
                        later["patch"][0]["after"]["id"].clone();
                }
                assert_eq!(later["patch"], on_the_day["patch"]);
            }
            (Err(on_the_day), Err(later)) => {
                assert_eq!((balance, adjust), (-1190, false));
                assert_eq!(
                    (on_the_day.code, later.code),
                    (Code::Differs, Code::Differs)
                );
                let said = on_the_day.message.trim_end_matches('.');
                let since = format!("{said} without the interest added since.");
                assert_eq!(later.message, since);
            }
            (on_the_day, later) => panic!("{on_the_day:?} and {later:?}"),
        }
        assert_eq!(main.interest(), ["2027-02-01"]);
        assert_eq!(main.owed(), owed);
    }
}

/// The interest of the month itself counts, also when a payment that came late left it as it was.
#[test]
fn a_loan_reconciled_after_a_late_payment_ends_at_its_real_balance() {
    let main = Main::on("2027-01-05").with_interest();
    main.go_to("2027-02-02");
    let pay = json!({"loan": "Car loan", "amount": 200});
    main.sent("record_loan_payment", pay, "2027-01-31");
    assert_eq!(main.owed(), 1012);
    // On the copy the interest came after the payment, so it was 10.00.
    let input = json!({"account": "Car loan", "balance": -1010, "adjust": true});
    main.sent("reconcile", input, "2027-02-01");
    assert_eq!((main.owed(), main.interest().len()), (1010, 1));
}

/// Only what the budget added by itself is left out, and only for the months after.
#[test]
fn what_a_person_did_counts_when_a_loan_is_reconciled_later() {
    let differs = |main: &Main, balance: i64, made_on: Option<&str>| {
        let input = json!({"account": "Car loan", "balance": balance, "dry_run": true});
        let answer = match made_on {
            Some(day) => main.later("reconcile", input, day),
            None => main.call(DEVICE, "reconcile", input),
        };
        answer.is_err_and(|problem| {
            assert_eq!(problem.code, Code::Differs);
            true
        })
    };
    let main = Main::on("2027-01-05").with_interest();
    main.go_to("2027-02-02");
    // On the day of the interest itself, and for whoever says no day.
    assert!(!differs(&main, -1200, Some("2027-01-31")));
    assert!(!differs(&main, -1212, Some("2027-02-01")));
    assert!(!differs(&main, -1212, None));
    assert!(differs(&main, -1200, None));

    let found = main.done("find_transactions", json!({"account": "Car loan"}));
    let all = found["transactions"].as_array().unwrap();
    let added = all.iter().find(|one| one["kind"] == "interest").unwrap();
    let change = json!({"transaction": added["id"], "amount": 15});
    let changed = main.done("edit_transaction", change);
    assert_eq!(main.owed(), 1215);
    assert!(!differs(&main, -1215, Some("2027-01-31")));
    main.done("undo", json!({"change": changed["change"]}));
    assert!(!differs(&main, -1200, Some("2027-01-31")));

    main.done(
        "record_loan_payment",
        json!({"loan": "Car loan", "amount": 200}),
    );
    assert!(!differs(&main, -1000, Some("2027-01-31")));
}

/// The interest of a month can be there before the month is. Without a day it counts, as ever.
#[test]
fn a_reconcile_without_a_day_counts_all_there_is() {
    let main = Main::on("2027-01-05").with_interest();
    main.go_to("2027-01-31");
    main.sent(
        "assign",
        json!({"category": "Food", "add": 5}),
        "2027-02-01",
    );
    assert_eq!(main.interest(), ["2027-02-01"]);
    let input = json!({"account": "Car loan", "balance": -1200});
    let refused = main
        .call(Caller::OWNER, "reconcile", input.clone())
        .unwrap_err();
    assert_eq!(refused.code, Code::Differs);
    assert!(!refused.message.contains("interest"), "{refused}");
    main.sent("reconcile", input, "2027-01-31");
}

#[test]
fn an_undo_that_is_sent_later_is_of_its_own_day_too() {
    let main = Main::on("2026-12-30");
    let spent = main.done(
        "add_transaction",
        json!({"amount": 30, "account": "Cash", "title": "Bakery", "category": "Fun"}),
    );
    // Reconciled, it can only be taken back with a balancing change.
    main.done("reconcile", json!({"account": "Cash", "balance": 470}));
    main.go_to("2027-01-02");
    let undo = json!({"change": spent["change"], "choice": "balance", "patch": true});
    let undone = main.sent("undo", undo, "2026-12-31");
    let days: Vec<_> = undone["patch"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|one| one["entity"] == "transaction" && one["before"].is_null())
        .map(|one| one["after"]["date"].as_str().unwrap())
        .collect();
    assert_eq!(days, ["2026-12-31"], "{undone}");
}

/// Sent again on a later day, it answers with what it did the first time.
#[test]
fn a_change_that_is_sent_twice_is_done_once() {
    let main = Main::on("2026-12-31");
    let input =
        json!({"amount": 5, "account": "Cash", "title": "Bakery", "idempotency_key": "a/1"});
    let first = main.sent("add_transaction", input.clone(), "2027-01-01");
    main.go_to("2027-01-05");
    assert_eq!(main.sent("add_transaction", input, "2027-01-01"), first);
}

/// What is last done with a change says whether the main server has it, also for one that it had before.
#[test]
fn history_says_which_changes_are_queued() {
    let main = Main::on("2026-12-31");
    let input = json!({"amount": 30, "account": "Cash", "title": "Bakery"});
    let old = main.done("add_transaction", input.clone());
    let queued = || {
        let list = main.done("list_changes", json!({}));
        let all = list["changes"].as_array().unwrap().clone();
        all.into_iter()
            .filter(|one| one["queued"] == true)
            .map(|one| one["id"].clone())
            .collect::<Vec<_>>()
    };
    assert!(queued().is_empty());
    main.commands.number_from(Numbers::TEMPORARY);
    assert!(queued().is_empty());
    let new = main.done("add_transaction", input);
    assert_eq!(queued(), [new["change"].clone()]);
    main.done("undo", json!({"change": old["change"]}));
    assert_eq!(queued(), [new["change"].clone(), old["change"].clone()]);
    let detail = main.done("get_change", json!({"change": old["change"]}));
    assert_eq!(detail["change"]["queued"], true);
}
