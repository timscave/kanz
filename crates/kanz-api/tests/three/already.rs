//! R27: a change that had nothing left to do left the budget as it would have. What the budget has is
//! read from the file here, and not worked out by an operation again.

use std::collections::BTreeMap;

use kanz_core::{Counts, Id, Transaction};
use kanz_store::{log, transaction};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

use crate::ledger::Asked;
use kanz_store::Logged;

/// What the budget has in the place of what was asked for, or nothing when it has that. No answer at all when
/// the operation is none of those that are looked at, or names what cannot be looked up here. `numbers` has
/// those of this budget for temporary ones, and `log` is its history.
pub fn instead(
    asked: &Asked,
    numbers: &BTreeMap<Id, Id>,
    log: &[Logged],
    sql: &Connection,
    this_month: &str,
) -> Option<Option<String>> {
    let body = &asked.body;
    let number = |place: &str| {
        let number = asked.number_now(place, log)?;
        Some(numbers.get(&number).copied().unwrap_or(number))
    };
    let one = |place: &str| -> Option<Transaction> { transaction(sql, number(place)?).unwrap() };
    let is_it = |category: &Counts<Id>, asked: Id| match *category {
        Counts::ReadyToAssign => asked == 0,
        Counts::Category(category) => category == asked,
        Counts::Uncategorised => false,
    };
    let has = match asked.name {
        // These add something each time.
        "add_transaction" | "transfer" | "record_loan_payment" => Some("nothing new".to_owned()),
        "assign" if !body["add"].is_null() => {
            // Whatever is no number here is worked out to one, and never to nothing.
            let is_nothing = body["add"].as_f64().is_some_and(|add| milli(add) == 0);
            (!is_nothing).then(|| "nothing more".to_owned())
        }
        "assign" => {
            let (category, amount) = (number("/category")?, body["amount"].as_f64()?);
            let month = body["month"].as_str().unwrap_or(this_month);
            let says = "SELECT assigned FROM category_months WHERE category_id = ?1 AND month = ?2";
            let assigned = sql.query_row(says, (category, month), |row| row.get(0));
            let assigned: i64 = assigned.optional().unwrap().unwrap_or(0);
            let is_so = assigned == milli(amount);
            (!is_so).then(|| format!("{assigned} is assigned"))
        }
        "edit_transaction" => {
            let one = one("/transaction")?;
            let title = body["title"].as_str().map(str::trim);
            let is_so = title.is_none_or(|title| title == one.title)
                && body["amount"]
                    .as_f64()
                    .is_none_or(|amount| milli(amount) == one.amount.milli().abs())
                && number("/account").is_none_or(|account| account == one.account)
                && (body["date"].as_str()).is_none_or(|date| date == one.date.to_string());
            (!is_so).then(|| format!("{one:?}"))
        }
        "delete_transaction" | "restore_transaction" => {
            let one = one("/transaction")?;
            let is_so = one.deleted.is_some() == (asked.name == "delete_transaction");
            (!is_so).then(|| format!("{one:?}"))
        }
        "set_category" => {
            let category = number("/category")?;
            let all = (0..2).filter_map(|at| one(&format!("/transactions/{at}")));
            let is_so =
                |one: &Transaction| one.lines.iter().all(|line| is_it(&line.category, category));
            all.into_iter()
                .find(|one| !is_so(one))
                .map(|one| format!("{one:?}"))
        }
        "undo" | "redo" => {
            let head = log::head(sql, number("/change")?).ok()?;
            let is_so = head.applied == (asked.name == "redo");
            (!is_so).then(|| format!("{head:?}"))
        }
        "pin_category" => {
            let says = "SELECT pinned IS NOT NULL FROM categories WHERE id = ?1";
            let pinned = sql.query_row(says, [number("/category")?], |row| row.get(0));
            let is_so = pinned == Ok(body["pinned"] != Value::Bool(false));
            (!is_so).then(|| "it is not so".to_owned())
        }
        _ => return None,
    };
    Some(has)
}

/// An amount as the file has it. What a person types is rounded to a hundredth.
fn milli(amount: f64) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    let hundredths = (amount * 100.0).round() as i64;
    hundredths * 10
}
