//! What a write does to the figures: the budget before it, set against the budget after it.

use kanz_core::{Budget, Id, Money, Month};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Amount;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Figures {
    pub before: Amount,
    pub after: Amount,
}

/// A category's Available or an account's balance that changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Moved {
    pub id: Id,
    pub name: String,
    pub before: Amount,
    pub after: Amount,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Effect {
    /// The month these figures are of.
    pub month: Month,
    pub ready_to_assign: Figures,
    /// The categories whose Available changed.
    pub categories: Vec<Moved>,
    /// The accounts whose balance changed.
    pub accounts: Vec<Moved>,
    /// What to know beside the figures.
    pub notes: Vec<String>,
}

/// How many categories a sentence can name.
const NAMED: usize = 2;

impl Effect {
    /// "Leaves 6 080.00 in Vacation and 0.00 in Eating out." What gives is named before what gets.
    /// The categories are left out when there are more than two.
    pub fn leaves(&self) -> Option<String> {
        let ready = &self.ready_to_assign;
        let mut left = Vec::new();
        if ready.before != ready.after {
            let words = format!("{} ready to assign", ready.after.text);
            left.push((ready.after.milli - ready.before.milli, words));
        }
        if self.categories.len() <= NAMED {
            left.extend(self.categories.iter().map(|one| {
                let words = format!("{} in {}", one.after.text, one.name);
                (one.after.milli - one.before.milli, words)
            }));
        }
        left.sort_by_key(|&(by, _)| by > 0);
        let mut words: Vec<_> = left.into_iter().map(|(_, words)| words).collect();
        let last = words.pop()?;
        Some(if words.is_empty() {
            format!("Leaves {last}.")
        } else {
            format!("Leaves {} and {last}.", words.join(", "))
        })
    }
}

/// Compares two budgets in a month.
pub fn effect(before: &Budget, after: &Budget, month: Month, notes: Vec<String>) -> Effect {
    let format = after.format();
    let amount = |money| Amount::new(money, format);
    let moved = |id: Id, name: &str, was: Money, is: Money| {
        (was != is).then(|| Moved {
            id,
            name: name.to_owned(),
            before: amount(was),
            after: amount(is),
        })
    };
    let available = |budget: &Budget, id| budget.category_month(id, month).available;
    let mut categories: Vec<_> = after
        .categories()
        .into_iter()
        .filter_map(|one| {
            moved(
                one.id,
                &one.name,
                available(before, one.id),
                available(after, one.id),
            )
        })
        .collect();
    let gone = before
        .categories()
        .into_iter()
        .filter(|one| after.category(one.id).is_none());
    categories.extend(
        gone.filter_map(|one| moved(one.id, &one.name, available(before, one.id), Money::ZERO)),
    );
    let balance = |budget: &Budget, id| budget.balance(id).working;
    let mut accounts: Vec<_> = after
        .accounts()
        .into_iter()
        .filter_map(|one| {
            moved(
                one.id,
                &one.name,
                balance(before, one.id),
                balance(after, one.id),
            )
        })
        .collect();
    let gone = before
        .accounts()
        .into_iter()
        .filter(|one| after.account(one.id).is_none());
    accounts.extend(
        gone.filter_map(|one| moved(one.id, &one.name, balance(before, one.id), Money::ZERO)),
    );
    Effect {
        month,
        ready_to_assign: Figures {
            before: amount(before.ready_to_assign(month).amount),
            after: amount(after.ready_to_assign(month).amount),
        },
        categories,
        accounts,
        notes,
    }
}
