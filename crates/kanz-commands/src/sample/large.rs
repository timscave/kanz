//! A large invented budget, for the time limits: five years, 30 000 transactions, 20 groups of three
//! categories, 15 goals and three loans. The same every time.

use std::path::Path;

use jiff::tz::TimeZone;
use kanz_core::{Date, Month};
use kanz_ops::Problem;
use serde_json::{Value, json};

use super::{fault, new_budget};
use crate::{Caller, Commands};

/// The day it is made up to.
pub const TODAY: &str = "2026-12-15";
const FIRST_YEAR: i32 = 2022;
const TRANSACTIONS: usize = 30_000;
const DAYS: usize = 1810;

const GROUPS: [&str; 20] = [
    "Home",
    "Food",
    "Transport",
    "Health",
    "Children",
    "School",
    "Pets",
    "Garden",
    "Clothes",
    "Sport",
    "Music",
    "Books",
    "Travel",
    "Family",
    "Gifts",
    "Work",
    "Repairs",
    "Savings",
    "Insurance",
    "Fun",
];
const KINDS: [&str; 3] = ["every day", "every month", "now and then"];
const SHOPS: [&str; 12] = [
    "Market", "Bakery", "Garage", "Pharmacy", "Station", "Library", "Workshop", "Café", "Kiosk",
    "Clinic", "Studio", "Depot",
];
const PLACES: [&str; 20] = [
    "North", "South", "East", "West", "Harbour", "Old town", "Hill", "River", "Park", "Bridge",
    "Lake", "Square", "Forest", "Tower", "Mill", "Beach", "Valley", "Castle", "Corner", "Arcade",
];
const LOANS: [(&str, i64, i64); 3] = [
    ("House loan", 640_000, 5200),
    ("Car loan", 140_000, 1900),
    ("Kitchen loan", 72_000, 900),
];

/// Numbers that look random and are the same every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 40).expect("24 bits") % limit
    }
}

struct Maker {
    commands: Commands,
    date: Date,
    minute: u8,
}

impl Maker {
    fn on(&mut self, date: Date) -> Result<(), Problem> {
        self.date = date;
        self.minute = 0;
        self.commands.clock().set(date, 0, 0);
        self.commands.new_day()
    }

    fn does(&mut self, operation: &str, with: Value) -> Result<(), Problem> {
        self.minute += 1;
        self.commands
            .clock()
            .set(self.date, 7 + self.minute / 60, self.minute % 60);
        self.commands
            .call(operation, with, Caller::OWNER)
            .map(drop)
            .map_err(|problem| fault(format!("{} {operation}: {problem}", self.date)))
    }
}

fn category(number: usize) -> String {
    format!("{}, {}", GROUPS[number / 3], KINDS[number % 3])
}

/// Makes the large sample in a file that has none.
pub fn seed_large(path: &Path, zone: TimeZone) -> Result<Commands, Problem> {
    let first = Month::new(FIRST_YEAR, 1).ok_or_else(|| fault("no such month".to_owned()))?;
    let mut maker = Maker {
        commands: new_budget(path, zone)?,
        date: first.first_day(),
        minute: 0,
    };
    maker.on(first.first_day())?;
    set_up(&mut maker)?;
    let mut dice = Dice(7);
    let mut made = 0;
    for day in 0..DAYS {
        let date = first
            .first_day()
            .plus_days(i32::try_from(day).expect("a few thousand"))
            .ok_or_else(|| fault("no such day".to_owned()))?;
        maker.on(date)?;
        if date.day() == 1 {
            new_month(&mut maker)?;
            made += 2 + LOANS.len();
        }
        while made * DAYS < TRANSACTIONS * (day + 1) {
            let number = dice.below(60);
            let place = PLACES[dice.below(PLACES.len())];
            let shop = SHOPS[(number + dice.below(3)) % SHOPS.len()];
            let mut with = json!({
                "amount": 5 + dice.below(90),
                "account": if dice.below(3) == 0 { "Cash" } else { "Current account" },
                "payee": format!("{shop} {place}"),
                "category": category(number),
                "cleared": day + 20 < DAYS,
            });
            if dice.below(4) == 0 {
                with["memo"] = json!(format!("Receipt {}", dice.below(10_000)));
            }
            maker.does("add_transaction", with)?;
            made += 1;
        }
    }
    Ok(maker.commands)
}

fn set_up(maker: &mut Maker) -> Result<(), Problem> {
    maker.does(
        "start_budget",
        json!({"currency": "MAD", "account": {"name": "Current account", "kind": "current", "balance": 90_000}}),
    )?;
    for (name, kind) in [("Cash", "cash"), ("Savings", "savings")] {
        maker.does(
            "manage_setup",
            json!({"action": "add", "what": "account", "name": name, "kind": kind, "balance": 60_000}),
        )?;
    }
    for (group, name) in GROUPS.iter().enumerate() {
        maker.does(
            "manage_setup",
            json!({"action": "add", "what": "group", "name": name}),
        )?;
        for kind in 0..KINDS.len() {
            maker.does(
                "manage_setup",
                json!({"action": "add", "what": "category", "name": category(group * 3 + kind), "group": name}),
            )?;
        }
    }
    for (at, (name, balance, payment)) in LOANS.iter().enumerate() {
        maker.does(
            "manage_setup",
            json!({"action": "add", "what": "account", "name": name, "kind": "loan", "balance": balance,
                "loan": {"kind": "interest", "original": balance, "rate": 4.2, "payment": payment,
                    "payment_day": 5, "category": category(at * 3 + 1)}}),
        )?;
    }
    for goal in 0..15 {
        maker.does(
            "set_goal",
            json!({"category": category(goal * 3 + 2), "amount": 9000 + goal * 1000, "by": "2028-06"}),
        )?;
    }
    for number in (0..60).step_by(3) {
        maker.does(
            "set_goal",
            json!({"category": category(number), "kind": "monthly", "amount": 420}),
        )?;
    }
    Ok(())
}

/// The salary, what each category gets, the three payments, and the account checked.
fn new_month(maker: &mut Maker) -> Result<(), Problem> {
    maker.does(
        "add_transaction",
        json!({"amount": 38_000, "direction": "received", "account": "Current account",
            "payee": "Employer", "category": "Ready to assign", "cleared": true}),
    )?;
    maker.does("fund_targets", json!({}))?;
    for number in
        (0..60).filter(|number| number % 3 != 0 && *number != 1 && *number != 4 && *number != 7)
    {
        maker.does("assign", json!({"category": category(number), "add": 400}))?;
    }
    for (name, ..) in LOANS {
        maker.does(
            "record_loan_payment",
            json!({"loan": name, "account": "Current account"}),
        )?;
    }
    maker.does(
        "transfer",
        json!({"from": "Current account", "to": "Cash", "amount": 7000, "cleared": true}),
    )
}
