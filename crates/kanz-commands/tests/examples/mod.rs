//! An example of every write but `start_budget`, on the sample budget.

use kanz_commands::{Caller, Commands};
use kanz_core::Id;
use serde_json::{Value, json};

fn done(on: &Commands, name: &str, input: Value) -> Value {
    on.call(name, input, Caller::OWNER)
        .unwrap_or_else(|problem| panic!("{name}: {problem}"))
}

pub fn transaction(on: &Commands, title: &str) -> Id {
    let found = done(on, "find_transactions", json!({"text": title, "limit": 1}));
    found["transactions"][0]["id"].as_i64().unwrap()
}

/// What the examples need on the sample budget: amounts written with a comma, and something to bring
/// back.
pub fn prepare(on: &Commands) {
    done(on, "update_settings", json!({"numbers": "1,234.56"}));
    let parking = transaction(on, "Parking");
    done(on, "delete_transaction", json!({ "transaction": parking }));
    done(on, "assign", json!({"category": "Fuel", "add": 5}));
    done(on, "undo", json!({}));
    done(on, "assign", json!({"category": "Fuel", "add": 7}));
}

/// Inputs as a person or an assistant writes them: names, texts, and with as much left out as may be.
pub fn inputs(on: &Commands) -> Vec<(&'static str, Value)> {
    let market = transaction(on, "Marché central");
    let pharmacy = transaction(on, "Pharmacie Atlas");
    let coffee = transaction(on, "Café du coin");
    let deleted = done(on, "find_transactions", json!({"show": "deleted"}));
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
