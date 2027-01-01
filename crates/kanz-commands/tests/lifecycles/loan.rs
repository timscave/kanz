//! A loan: paid month by month, with its interest, then closed. Money lent is one the other way
//! round, and a flexible one has no interest.

use kanz_core::{Id, Money, monthly_interest};
use kanz_ops::Code;
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::diagram::{Diagram, OUTSIDE};
use crate::world::{World, milli};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Interest,
    Flexible,
    Lent,
}

#[derive(Clone, Debug)]
enum Step {
    Add,
    PayDay,
    NewMonth,
    /// The payment that is set, or another amount.
    Pay(Option<i64>),
    PayAll,
    TooMuch,
    ChangePayment(i64),
    /// Undoes the last payment.
    Undo,
    /// Deletes the last payment and restores it.
    DeleteAndRestore,
    Close,
    Reopen,
}

fn step() -> impl Strategy<Value = Step> {
    let other = prop::sample::select(vec![50_i64, 250]);
    let payment = prop::sample::select(vec![300_i64, 400, 600]);
    prop_oneof![
        4 => Just(Step::Add),
        4 => Just(Step::PayDay),
        3 => Just(Step::NewMonth),
        3 => prop::option::of(other).prop_map(Step::Pay),
        3 => Just(Step::PayAll),
        1 => Just(Step::TooMuch),
        1 => payment.prop_map(Step::ChangePayment),
        2 => Just(Step::Undo),
        1 => Just(Step::DeleteAndRestore),
        2 => Just(Step::Close),
        2 => Just(Step::Reopen),
    ]
}

/// 6%.
const RATE: u32 = 600;
const PAY_DAY: u8 = 15;

/// An amount as a person types it.
fn units(milli: i64) -> String {
    format!("{}.{:03}", milli / 1000, milli % 1000)
}

/// A payment that stands.
struct Payment {
    change: Id,
    transaction: Id,
    /// The changes made to it since. They cancel each other out, and an undo of the payment asks about them.
    later: Vec<Id>,
}

struct Loan<'a> {
    world: &'a World,
    diagram: &'a Diagram,
    kind: Kind,
    state: &'static str,
}

impl Loan<'_> {
    fn view(&self) -> Value {
        self.world.done("get_loan", json!({"loan": "Car loan"}))
    }

    fn owed(&self) -> i64 {
        milli(&self.view()["loan"]["owed"])
    }

    /// What the budget says of it. That the payment is due is no field of its own: the day has
    /// come and there is no payment this month.
    fn says(&self) -> &'static str {
        let view = self.view();
        if self.world.account("Car loan")["closed"] == true {
            "Closed"
        } else if milli(&view["loan"]["owed"]) == 0 {
            "PaidOff"
        } else if self.world.today().day() >= PAY_DAY && view["paid_this_month"] == false {
            "Due"
        } else {
            "Owing"
        }
    }

    /// A step that leads to a state. From Owing it may go on by itself: everything is paid, or the
    /// payment day was there already.
    fn goes(&mut self, to: &'static str, words: &str) {
        self.diagram.take(self.state, to, words);
        self.state = to;
        let says = self.says();
        if to == "Owing" && says == "PaidOff" {
            self.diagram.take(to, says, "reaches zero");
            self.state = says;
        } else if to == "Owing" && says == "Due" {
            self.diagram.take(to, says, "payment day comes");
            self.state = says;
        }
        assert_eq!(self.says(), self.state, "after {words}");
    }

    /// Records a payment, and looks where the money went. Answers with it.
    fn pay(&mut self, amount: Option<i64>) -> Payment {
        let (world, view) = (self.world, self.view());
        let (owed, ready) = (self.owed(), world.ready());
        let budget = || milli(&world.account("Current")["balance"]);
        let spent = || {
            let view = world.done("get_category", json!({"category": "Debt"}));
            milli(&view["category"]["activity"])
        };
        let (had, activity) = (budget(), spent());
        let mut input = json!({"loan": "Car loan", "account": "Current"});
        if let Some(amount) = amount {
            input["amount"] = json!(units(amount));
        }
        let change = world.change("record_loan_payment", input).unwrap();
        let paid = amount.unwrap_or_else(|| milli(&view["payment"]).min(owed));
        assert_eq!(self.owed(), owed - paid);
        if self.kind == Kind::Lent {
            assert_eq!(budget() - had, paid);
            assert_eq!(world.ready() - ready, paid, "what came back is to assign");
        } else {
            assert_eq!(had - budget(), paid);
            assert_eq!(world.ready(), ready, "it comes out of its category");
            assert_eq!(activity - spent(), paid);
        }
        let words = match (self.state, amount) {
            ("Due", None) => "record the payment",
            ("Due", Some(_)) => "pay a different amount",
            _ => "extra payment",
        };
        self.goes("Owing", words);
        let view = self.view();
        let all = view["transactions"].as_array().unwrap().iter();
        Payment {
            change,
            transaction: all.map(|one| one["id"].as_i64().unwrap()).max().unwrap(),
            later: Vec::new(),
        }
    }

    fn setup(&self, action: &str) -> Value {
        json!({"action": action, "what": "account", "target": "Car loan"})
    }
}

/// An undo of a payment names what was done to it since, newest first.
fn asks_about(world: &World, payment: &Payment) {
    let problem = world.refused("undo", json!({"change": payment.change}));
    assert_eq!(problem.code, Code::NeedsChoice);
    let named = problem.changes.iter().map(|one| one.change);
    assert!(named.eq(payment.later.iter().rev().copied()), "{problem}");
}

fn walk(diagram: &Diagram, kind: Kind, steps: &[Step]) {
    let world = World::started();
    let mut loan = Loan {
        world: &world,
        diagram,
        kind,
        state: OUTSIDE,
    };
    // The payments that stand.
    let mut payments: Vec<Payment> = Vec::new();
    for step in steps {
        let from = loan.state;
        let today = world.today();
        match (step, from) {
            (Step::Add, OUTSIDE) => {
                let mut terms = json!({
                    "payment": 400, "payment_day": PAY_DAY, "category": "Debt",
                    "kind": match kind {
                        Kind::Interest => "interest",
                        Kind::Flexible => "flexible",
                        Kind::Lent => "lent",
                    }
                });
                if kind == Kind::Interest {
                    terms["rate"] = json!(6);
                }
                let input = json!({
                    "action": "add", "what": "account", "name": "Car loan", "balance": 1000,
                    "loan": terms
                });
                world.change("manage_setup", input).unwrap();
                loan.goes("Owing", "add a loan");
            }
            (Step::PayDay, "Owing" | "PaidOff" | "Closed") if today.day() < PAY_DAY => {
                world.go_to(today.month().day(PAY_DAY));
                if from == "Owing" && loan.says() == "Due" {
                    loan.goes("Due", "payment day comes");
                }
            }
            (Step::NewMonth, "Owing" | "Due" | "PaidOff" | "Closed") => {
                let owed = loan.owed();
                world.go_to(today.month().next().day(1));
                if from == "Due" {
                    loan.goes("Owing", "or skip this month");
                }
                let interest = if kind == Kind::Interest {
                    monthly_interest(Money::from_milli(owed), RATE).milli()
                } else {
                    0
                };
                assert_eq!(loan.owed(), owed + interest);
                if interest > 0 {
                    loan.goes("Owing", "interest is added");
                }
            }
            (Step::Pay(amount), "Owing" | "Due") => {
                let amount = amount.map(|amount| (amount * 1000).min(loan.owed()));
                payments.push(loan.pay(amount));
            }
            (Step::PayAll, "Owing" | "Due") => {
                payments.push(loan.pay(Some(loan.owed())));
                assert_eq!(loan.state, "PaidOff");
            }
            (Step::TooMuch, "Owing" | "Due") => {
                let view = loan.view();
                let owed = &view["loan"]["owed"];
                let input = json!({
                    "loan": "Car loan", "amount": units(milli(owed) + 10)
                });
                let problem = world.refused("record_loan_payment", input);
                let exact = format!("Enter {} or less.", owed["text"].as_str().unwrap());
                assert_eq!(problem.next, Some(exact));
            }
            // There is nothing more to pay, and nothing goes in once it is closed.
            (Step::Pay(_) | Step::TooMuch, "PaidOff" | "Closed") => {
                world.refused("record_loan_payment", json!({"loan": "Car loan"}));
                let (from, to) = if kind == Kind::Lent {
                    ("Car loan", "Current")
                } else {
                    ("Current", "Car loan")
                };
                world.refused("transfer", json!({"from": from, "to": to, "amount": 5}));
            }
            (Step::ChangePayment(payment), "Owing") => {
                let ask = json!({"loan": "Car loan", "payment": payment});
                let asked = world.done("get_loan", ask.clone());
                if world.change("set_loan", ask).is_err() {
                    // It is that already.
                    continue;
                }
                // What it said before is what it is now.
                assert_eq!(loan.view()["plan"], asked["what_if"]["plan"]);
                loan.goes("Owing", "change the payment");
            }
            (Step::Undo, "Owing" | "Due" | "PaidOff") => {
                let Some(payment) = payments.pop() else {
                    continue;
                };
                let undo = json!({"change": payment.change});
                if payment.later.is_empty() {
                    let undone = world.change("undo", undo);
                    undone.unwrap_or_else(|problem| panic!("undo: {problem}"));
                } else {
                    asks_about(&world, &payment);
                    let all = json!({"change": payment.change, "choice": "undo_later"});
                    world.done("undo", all);
                }
                if from == "PaidOff" {
                    loan.goes("Owing", "undo the last payment");
                }
                // The interest of the months since comes on the next day, so that a redo before
                // that is exact.
                world.wait(1);
                loan.state = loan.says();
            }
            (Step::DeleteAndRestore, "Owing" | "Due" | "PaidOff" | "Closed") => {
                let view = loan.view();
                let mut all = view["transactions"].as_array().unwrap().iter();
                let Some(payment) = all.find(|one| one["kind"] == "normal") else {
                    continue;
                };
                let id = payment["id"].as_i64().unwrap();
                let one = json!({ "transaction": id });
                if from == "Closed" {
                    let problem = world.refused("delete_transaction", one);
                    assert_eq!(problem.message, "Car loan is closed.");
                    continue;
                }
                let owed = loan.owed();
                let deleted = world.change("delete_transaction", one.clone()).unwrap();
                assert!(loan.owed() > owed);
                let restored = world.change("restore_transaction", one).unwrap();
                assert_eq!(loan.owed(), owed);
                let mut payments = payments.iter_mut();
                let payment = payments.find(|one| one.transaction == id).unwrap();
                payment.later.extend([deleted, restored]);
            }
            // Its payments lean on the closing, and it goes with them. What was done to a payment since is
            // asked about first.
            (Step::Undo, "Closed") => {
                let Some(payment) = payments.last() else {
                    continue;
                };
                if payment.later.is_empty() {
                    let problem = world.refused("undo", json!({"change": payment.change}));
                    assert_eq!(problem.code, Code::NeedsChoice);
                    assert_eq!(problem.changes[0].did, "Closed Car loan");
                } else {
                    asks_about(&world, payment);
                }
                let would = world.done(
                    "undo",
                    json!({"change": payment.change, "choice": "undo_later", "dry_run": true}),
                );
                let notes = would["effect"]["notes"].as_array().unwrap();
                assert!(
                    notes.contains(&json!("Also undone: Closed Car loan.")),
                    "{notes:?}"
                );
            }
            (Step::Close, "Owing" | "Due") => {
                world.refused("manage_setup", loan.setup("close"));
            }
            (Step::Close, "PaidOff") => {
                world.change("manage_setup", loan.setup("close")).unwrap();
                loan.goes("Closed", "close the account");
            }
            (Step::Reopen, "Closed") => {
                world.change("manage_setup", loan.setup("reopen")).unwrap();
                loan.goes("PaidOff", "reopen");
            }
            _ => continue,
        }
        if loan.state != OUTSIDE {
            assert_eq!(loan.says(), loan.state, "after {step:?} from {from}");
        }
    }
}

#[test]
fn a_loan_goes_where_the_reference_says() {
    let diagram = Diagram::read("loan", &[]);
    let kind = prop_oneof![
        3 => Just(Kind::Interest),
        1 => Just(Kind::Flexible),
        1 => Just(Kind::Lent)
    ];
    let steps = (kind, prop::collection::vec(step(), 1..24));
    diagram.walk(200, steps, |(kind, steps)| walk(&diagram, *kind, steps));
}
