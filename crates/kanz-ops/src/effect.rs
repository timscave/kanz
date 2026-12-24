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
