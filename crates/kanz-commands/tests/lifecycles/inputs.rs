//! Inputs for every write, made from a few random numbers and the budget as it is: mostly ones that
//! make sense, some that do not.

use std::cell::Cell;

use kanz_core::{Date, Id, Month};
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::world::World;

/// The random numbers one input is made from. When a failing walk is made shorter they go to 0,
/// which is the plainest choice everywhere.
pub type Rolls = Vec<u8>;

pub fn rolls() -> impl Strategy<Value = Rolls> {
    prop::collection::vec(any::<u8>(), 16)
}

pub struct Inputs<'a> {
    world: &'a World,
    rolls: &'a [u8],
    next: Cell<usize>,
}

impl<'a> Inputs<'a> {
    pub fn new(world: &'a World, rolls: &'a [u8]) -> Self {
        Self {
            world,
            rolls,
            next: Cell::new(0),
        }
    }

    fn roll(&self, sides: usize) -> usize {
        let at = self.next.replace(self.next.get() + 1);
        let roll = self.rolls.get(at % self.rolls.len().max(1)).copied();
        usize::from(roll.unwrap_or(0)) % sides
    }

    /// True once in `times`.
    pub fn rarely(&self, times: usize) -> bool {
        self.roll(times) == times - 1
    }

    fn one<T: Clone>(&self, of: &[T]) -> T {
        of[self.roll(of.len())].clone()
    }

    /// One of the records there are, or now and then one that is not there.
    fn existing(&self, ids: &[Id], name: &str) -> Value {
        if ids.is_empty() || self.rarely(20) {
            return self.one(&[json!(999_999), json!("Nowhere"), json!(""), json!(name)]);
        }
        json!(self.one(ids))
    }

    fn account(&self) -> Value {
        let budget = self.world.commands.budget();
        let ids: Vec<_> = budget.accounts().iter().map(|one| one.id).collect();
        self.existing(&ids, "c")
    }

    fn loan(&self) -> Value {
        let budget = self.world.commands.budget();
        let ids: Vec<_> = budget.loans().map(|one| one.account).collect();
        self.existing(&ids, "Current")
    }

    fn group(&self) -> Value {
        let budget = self.world.commands.budget();
        let ids: Vec<_> = budget.groups().iter().map(|one| one.id).collect();
        self.existing(&ids, "d")
    }

    fn category(&self) -> Value {
        let budget = self.world.commands.budget();
        let ids: Vec<_> = budget.categories().iter().map(|one| one.id).collect();
        self.existing(&ids, "f")
    }

    fn place(&self) -> Value {
        if self.rarely(5) {
            json!("Ready to assign")
        } else {
            self.category()
        }
    }

    fn payee(&self) -> Value {
        let budget = self.world.commands.budget();
        let ids: Vec<_> = budget.payees().map(|one| one.id).collect();
        self.existing(&ids, "Shop")
    }

    fn transaction(&self) -> Value {
        let store = self.world.commands.store();
        let mut ids = store
            .connection()
            .prepare("SELECT id FROM transactions ORDER BY id DESC")
            .unwrap();
        let ids: Result<Vec<Id>, _> = ids.query_map([], |row| row.get(0)).unwrap().collect();
        self.existing(&ids.unwrap(), "1")
    }

    fn change(&self) -> Value {
        let store = self.world.commands.store();
        let last: Id = store
            .connection()
            .query_row("SELECT coalesce(max(id), 0) FROM changes", [], |row| {
                row.get(0)
            })
            .unwrap();
        let ids: Vec<_> = (1..=last).rev().collect();
        self.existing(&ids, "1")
    }

    /// Few names, so that some are taken.
    fn name(&self) -> Value {
        if self.rarely(20) {
            return self.one(&[json!(" "), json!("Ready to assign")]);
        }
        json!(self.one(&["Shop", "Bakery", "Garden", "Books", "Food", "Trip"]))
    }

    fn amount(&self) -> Value {
        if self.rarely(12) {
            return self.one(&[
                json!(0),
                json!(-20),
                json!("a lot"),
                json!("900000000000"),
                json!(0.001),
            ]);
        }
        self.one(&[
            json!(10),
            json!(25.5),
            json!("120+35.50"),
            json!(500),
            json!(1000),
            json!(3000),
        ])
    }

    fn date(&self) -> Date {
        let days = self.one(&[0, -1, -20, -40, 5, 40]);
        self.world.today().plus_days(days).unwrap()
    }

    fn month(&self) -> Month {
        self.world.today().month().plus(self.one(&[0, -1, 1, 3]))
    }

    fn splits(&self) -> Value {
        json!([
            {"category": self.place(), "amount": 6},
            {"category": self.one(&[Value::Null, self.category()]), "amount": self.one(&[4, 4, 4, 5])}
        ])
    }

    fn terms(&self) -> Value {
        let mut terms = json!({});
        self.some(&mut terms, 2, "kind", |s| {
            json!(s.one(&["interest", "flexible", "lent"]))
        });
        self.some(&mut terms, 2, "rate", |s| {
            s.one(&[json!(6.5), json!(12), json!(0), json!(200)])
        });
        self.some(&mut terms, 2, "payment", |s| {
            s.one(&[json!(200), json!(1), json!(0), json!(5000)])
        });
        self.some(&mut terms, 3, "payment_day", |s| json!(s.one(&[5, 31, 40])));
        self.some(&mut terms, 2, "category", Self::category);
        self.some(&mut terms, 4, "original", Self::amount);
        self.some(&mut terms, 4, "who", |_| json!("A friend"));
        terms
    }

    /// Gives a field once in `times`.
    fn some(&self, input: &mut Value, times: usize, field: &str, value: impl Fn(&Self) -> Value) {
        if self.rarely(times) {
            input[field] = value(self);
        }
    }

    /// An input for a write. An operation that is new to the registry has to be added here.
    pub fn of(&self, name: &str) -> Value {
        let mut input = json!({});
        match name {
            "add_transaction" => {
                input = json!({"amount": self.amount(), "account": self.account()});
                self.some(&mut input, 4, "direction", |_| json!("received"));
                self.some(&mut input, 2, "payee", |s| match s.roll(3) {
                    0 => s.payee(),
                    _ => s.name(),
                });
                self.some(&mut input, 2, "category", |s| match s.roll(4) {
                    0 => Value::Null,
                    _ => s.place(),
                });
                if self.rarely(5) {
                    input["amount"] = json!(10);
                    input["splits"] = self.splits();
                }
                self.some(&mut input, 3, "date", |s| json!(s.date()));
                self.some(&mut input, 3, "cleared", |_| json!(true));
            }
            "edit_transaction" => {
                input = json!({"transaction": self.transaction()});
                self.some(&mut input, 2, "amount", Self::amount);
                self.some(&mut input, 5, "direction", |s| {
                    json!(s.one(&["spent", "received"]))
                });
                self.some(&mut input, 5, "account", Self::account);
                self.some(&mut input, 5, "payee", |s| {
                    s.one(&[Value::Null, s.name(), s.payee()])
                });
                self.some(&mut input, 4, "category", |s| {
                    s.one(&[Value::Null, s.place(), s.place()])
                });
                self.some(&mut input, 4, "date", |s| json!(s.date()));
                self.some(&mut input, 4, "memo", Self::name);
                self.some(&mut input, 4, "cleared", |s| json!(s.one(&[true, false])));
                self.some(&mut input, 3, "unlock", |_| json!(true));
                if self.rarely(8) {
                    input["amount"] = json!(10);
                    input["splits"] = self.splits();
                }
            }
            "delete_transaction" => {
                input = json!({"transaction": self.transaction()});
                self.some(&mut input, 3, "unlock", |_| json!(true));
            }
            "restore_transaction" => input = json!({"transaction": self.transaction()}),
            "mark_cleared" => {
                input = json!({"transactions": [self.transaction(), self.transaction()]});
                self.some(&mut input, 4, "cleared", |_| json!(false));
            }
            "set_category" => {
                input = json!({
                    "transactions": [self.transaction(), self.transaction()],
                    "category": self.place()
                });
            }
            "transfer" => {
                input = json!({
                    "from": self.account(), "to": self.account(), "amount": self.amount()
                });
                self.some(&mut input, 3, "date", |s| json!(s.date()));
                self.some(&mut input, 5, "category", Self::place);
                self.some(&mut input, 3, "cleared", |_| json!(true));
            }
            "assign" => {
                match self.roll(6) {
                    0..=2 => input["add"] = self.amount(),
                    3 | 4 => input["amount"] = self.amount(),
                    _ => input["like"] = json!(self.one(&["last_month", "nothing"])),
                }
                if input["like"].is_null() || self.rarely(2) {
                    input["category"] = self.category();
                }
                self.some(&mut input, 3, "month", |s| json!(s.month()));
            }
            "move_money" => {
                input = json!({
                    "from": self.place(), "to": self.place(), "amount": self.amount()
                });
                self.some(&mut input, 3, "month", |s| json!(s.month()));
            }
            "fund_targets" => {
                self.some(&mut input, 3, "month", |s| json!(s.month()));
                self.some(&mut input, 3, "categories", |s| json!([s.category()]));
            }
            "cover_overspending" => {
                self.some(&mut input, 2, "category", Self::category);
                self.some(&mut input, 2, "from", Self::place);
                self.some(&mut input, 4, "month", |s| json!(s.month()));
            }
            "set_goal" => {
                input["category"] = self.category();
                if self.rarely(5) {
                    input["category"] = self.name();
                    input["group"] = self.group();
                }
                self.some(&mut input, 2, "amount", Self::amount);
                self.some(&mut input, 2, "by", |s| {
                    json!(s.world.today().month().plus(s.one(&[6, 0, 1, -1])))
                });
                self.some(&mut input, 3, "kind", |s| {
                    json!(s.one(&["monthly", "refill", "by_date", "pay_off", "payment"]))
                });
                self.some(&mut input, 5, "yearly", |_| json!(true));
                self.some(&mut input, 5, "loan", Self::loan);
                self.some(&mut input, 4, "paused", |s| json!(s.one(&[true, false])));
                self.some(&mut input, 6, "remove", |_| json!(true));
            }
            "pin_category" => {
                input["category"] = self.category();
                self.some(&mut input, 3, "pinned", |_| json!(false));
            }
            "set_note" => {
                input["text"] = json!(self.one(&["Ask first", "", "Every week"]));
                if self.rarely(2) {
                    input["category"] = self.category();
                } else {
                    self.some(&mut input, 2, "month", |s| json!(s.month()));
                }
            }
            "reconcile" => {
                let account = self.account();
                let budget = self.world.commands.budget();
                let has = account
                    .as_i64()
                    .map_or(0, |id| budget.balance(id).cleared.milli());
                // What the budget has, or something else.
                let real = has + self.one(&[0, 0, 12_500, -3_000]);
                let sign = if real < 0 { "-" } else { "" };
                let real = real.abs();
                input = json!({
                    "account": account,
                    "balance": format!("{sign}{}.{:03}", real / 1000, real % 1000),
                });
                self.some(&mut input, 2, "adjust", |_| json!(true));
            }
            "record_loan_payment" => {
                input["loan"] = self.loan();
                self.some(&mut input, 2, "amount", Self::amount);
                self.some(&mut input, 4, "account", Self::account);
                self.some(&mut input, 4, "date", |s| json!(s.date()));
            }
            "set_loan" => {
                input = self.terms();
                input["loan"] = self.loan();
            }
            "manage_setup" => input = self.setup(),
            "update_settings" => {
                self.some(&mut input, 3, "currency", |s| {
                    json!(s.one(&["EUR", "MAD", "money"]))
                });
                self.some(&mut input, 2, "numbers", |s| {
                    json!(s.one(&["1 234.56", "1.234,56", "1,234.56"]))
                });
                self.some(&mut input, 2, "week_starts", |s| {
                    json!(s.one(&["sunday", "monday"]))
                });
            }
            "start_budget" => {
                input["currency"] = json!(self.one(&["MAD", "EUR", "M"]));
                if !self.rarely(3) {
                    input["account"] = json!({"name": "Current", "balance": self.amount()});
                }
            }
            "undo" => {
                if !self.rarely(3) {
                    input["change"] = self.change();
                }
                self.some(&mut input, 4, "choice", |s| {
                    json!(s.one(&["undo_later", "balance"]))
                });
            }
            "redo" => {
                if self.rarely(3) {
                    input["change"] = self.change();
                }
            }
            other => panic!("Make inputs for {other} here."),
        }
        input
    }

    fn setup(&self) -> Value {
        let what = self.one(&["category", "payee", "account", "group"]);
        let target = match what {
            "category" => self.category(),
            "payee" => self.payee(),
            "account" => self.account(),
            _ => self.group(),
        };
        let action = match what {
            "category" => self.one(&[
                "add", "delete", "merge", "hide", "show", "move", "rename", "recolour",
            ]),
            "payee" => self.one(&["add", "merge", "delete", "rename", "hide", "show", "move"]),
            "account" => self.one(&[
                "add", "close", "reopen", "delete", "rename", "move", "close", "hide",
            ]),
            _ => self.one(&[
                "add", "delete", "hide", "show", "move", "rename", "recolour",
            ]),
        };
        let mut input = json!({"action": action, "what": what});
        if action != "add" {
            input["target"] = target;
        }
        if matches!(action, "add" | "rename") {
            input["name"] = self.name();
        }
        match (action, what) {
            ("add", "category") => input["group"] = self.group(),
            ("add", "account") => {
                self.some(&mut input, 2, "balance", Self::amount);
                if self.rarely(2) {
                    input["loan"] = self.terms();
                } else {
                    input["kind"] = json!(self.one(&["current", "cash", "savings", "loan"]));
                    self.some(&mut input, 3, "on_budget", |_| json!(false));
                }
            }
            ("move", _) => {
                self.some(&mut input, 2, "position", |s| json!(s.roll(4)));
                self.some(&mut input, 2, "group", Self::group);
            }
            ("recolour", _) => input["colour"] = json!(self.one(&["#0C787C", "blue"])),
            ("delete" | "merge", "category") => self.some(&mut input, 2, "into", Self::category),
            ("delete" | "merge", "payee") => self.some(&mut input, 2, "into", Self::payee),
            ("delete", "group") => self.some(&mut input, 2, "into", Self::group),
            _ => {}
        }
        input
    }
}
