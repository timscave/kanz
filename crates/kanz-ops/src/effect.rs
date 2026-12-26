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

/// A figure in the words of a sentence.
struct Said {
    gets: bool,
    before: String,
    after: String,
}

impl Said {
    fn of(before: &Amount, after: &Amount, what: &str) -> Self {
        Self {
            gets: after.milli > before.milli,
            before: format!("{} {what}", before.text),
            after: format!("{} {what}", after.text),
        }
    }
}

/// What moved, when that is little enough to be named.
fn named(moved: &[Moved]) -> Vec<Said> {
    let said = |one: &Moved| Said::of(&one.before, &one.after, &format!("in {}", one.name));
    match moved.len() {
        ..=NAMED => moved.iter().map(said).collect(),
        _ => Vec::new(),
    }
}

/// "Leaves 6 080.00 in Vacation and 0.00 in Eating out."
fn leaves<'a>(figures: impl IntoIterator<Item = &'a String>) -> Option<String> {
    let mut words: Vec<_> = figures.into_iter().map(String::as_str).collect();
    let last = words.pop()?;
    Some(if words.is_empty() {
        format!("Leaves {last}.")
    } else {
        format!("Leaves {} and {last}.", words.join(", "))
    })
}

impl Effect {
    /// Ready to assign and the categories. What gives comes before what gets.
    fn said(&self) -> Vec<Said> {
        let ready = &self.ready_to_assign;
        let mut said = Vec::new();
        if ready.before != ready.after {
            said.push(Said::of(&ready.before, &ready.after, "ready to assign"));
        }
        said.extend(named(&self.categories));
        said.sort_by_key(|one| one.gets);
        said
    }

    /// "Leaves 6 080.00 in Vacation and 0.00 in Eating out." What gives is named before what gets.
    /// The categories are left out when there are more than two.
    pub fn leaves(&self) -> Option<String> {
        leaves(self.said().iter().map(|one| &one.after))
    }

    /// What there is after it, and what there is without it: the two sides of a choice. Both have the same
    /// figures in the same order. Where neither a category nor Ready to assign changes, they are those of
    /// the accounts. The first side counts what is too much to name.
    pub fn sides(&self) -> [Option<String>; 2] {
        let mut said = self.said();
        let (mut moved, mut kind) = (&self.categories, "categories");
        if said.is_empty() && moved.is_empty() {
            (moved, kind) = (&self.accounts, "accounts");
            said = named(moved);
            said.sort_by_key(|one| one.gets);
        }
        let counted = (moved.len() > NAMED).then(|| format!("Changes {} {kind}.", moved.len()));
        let after = leaves(said.iter().map(|one| &one.after));
        let mine: Vec<_> = after.into_iter().chain(counted).collect();
        let before = leaves(said.iter().map(|one| &one.before));
        [(!mine.is_empty()).then(|| mine.join(" ")), before]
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
    let balance = |budget: &Budget, id| budget.balance(id);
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

#[cfg(test)]
mod tests {
    use kanz_core::Format;

    use super::*;

    fn amount(units: i64) -> Amount {
        Amount::new(Money::units(units), Format::default())
    }

    fn moved(name: &str, before: i64, after: i64) -> Moved {
        Moved {
            id: 1,
            name: name.to_owned(),
            before: amount(before),
            after: amount(after),
        }
    }

    fn effect(ready: (i64, i64), categories: Vec<Moved>, accounts: Vec<Moved>) -> Effect {
        Effect {
            month: "2026-12".parse().unwrap(),
            ready_to_assign: Figures {
                before: amount(ready.0),
                after: amount(ready.1),
            },
            categories,
            accounts,
            notes: Vec::new(),
        }
    }

    fn sides(effect: &Effect) -> (String, String) {
        let [mine, theirs] = effect.sides();
        (mine.unwrap_or_default(), theirs.unwrap_or_default())
    }

    fn are(mine: &str, theirs: &str) -> (String, String) {
        (mine.to_owned(), theirs.to_owned())
    }

    #[test]
    fn both_sides_of_a_choice_have_the_same_figures_in_the_same_order() {
        let cash = || vec![moved("Cash", 100, 60)];
        let two = effect((125, 145), vec![moved("Groceries", 340, 140)], cash());
        assert_eq!(
            sides(&two),
            are(
                "Leaves 140.00 in Groceries and 145.00 ready to assign.",
                "Leaves 340.00 in Groceries and 125.00 ready to assign."
            )
        );
        assert_eq!(two.leaves(), two.sides()[0]);
    }

    #[test]
    fn a_choice_without_a_category_names_the_accounts() {
        let no_category = effect((5, 5), Vec::new(), vec![moved("Cash", 100, 60)]);
        assert_eq!(
            sides(&no_category),
            are("Leaves 60.00 in Cash.", "Leaves 100.00 in Cash.")
        );
        // A write says nothing then, and its accounts are beside it.
        assert_eq!(no_category.leaves(), None);
        assert_eq!(sides(&effect((5, 5), Vec::new(), Vec::new())), are("", ""));
    }

    #[test]
    fn a_choice_counts_what_is_too_much_to_name() {
        let several = |many: i64| (0..many).map(|at| moved("One", at, at + 1)).collect();
        assert_eq!(
            sides(&effect((10, 7), several(4), several(1))),
            are(
                "Leaves 7.00 ready to assign. Changes 4 categories.",
                "Leaves 10.00 ready to assign."
            )
        );
        assert_eq!(
            sides(&effect((7, 7), several(3), several(1))),
            are("Changes 3 categories.", "")
        );
        assert_eq!(
            sides(&effect((7, 7), Vec::new(), several(3))),
            are("Changes 3 accounts.", "")
        );
    }
}
