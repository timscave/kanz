//! What a change set on each record, field by field, in words.

use kanz_core::{
    Account, AccountKind, Assignment, Category, CategoryTarget, Change, Cleared, Counts, Delta,
    Group, Id, Loan, Money, Note, Payee, READY_TO_ASSIGN, Settings, TargetKind, Transaction,
    TransactionKind, day_and_month, month_and_year, percent, short_month_and_year,
};
use kanz_ops::Context;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One field of one record that a change set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Detail {
    /// The record: "Groceries", "Marché central, 15 Dec".
    pub what: String,
    /// The field: "Amount", "Name".
    pub field: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

const MOST: usize = 50;

/// The fields of a record, each as text. An empty text is no value.
type Fields = Vec<(&'static str, String)>;

pub fn details(changes: &[Change], context: &Context<'_>) -> Vec<Detail> {
    let mut details = Vec::new();
    for change in changes {
        if details.len() >= MOST {
            break;
        }
        match change {
            Change::Settings(delta) => {
                add(
                    &mut details,
                    delta,
                    |_| "Settings".to_owned(),
                    |one| settings(one, context),
                );
            }
            Change::Account(delta) => add(&mut details, delta, |one| one.name.clone(), account),
            Change::Group(delta) => add(&mut details, delta, |one| one.name.clone(), group),
            Change::Category(delta) => {
                add(
                    &mut details,
                    delta,
                    |one| one.name.clone(),
                    |one| category(one, context),
                );
            }
            Change::Payee(delta) => add(&mut details, delta, |one| one.name.clone(), payee),
            Change::Loan(delta) => {
                add(
                    &mut details,
                    delta,
                    |one| name(one.account, context),
                    |one| loan(one, context),
                );
            }
            Change::Target(delta) => {
                add(
                    &mut details,
                    delta,
                    |one| name(one.category, context),
                    |one| vec![("Target", target(one, context))],
                );
            }
            Change::Note(delta) => {
                add(
                    &mut details,
                    delta,
                    |one: &Note| month_and_year(one.month),
                    |one| vec![("Note", one.text.clone())],
                );
            }
            Change::Assignment(delta) => {
                let what = |one: &Assignment| {
                    let category = name(one.category, context);
                    if one.month == context.this_month() {
                        category
                    } else {
                        format!("{category}, {}", short_month_and_year(one.month))
                    }
                };
                add(&mut details, delta, what, |one| {
                    vec![("Assigned", context.text(one.amount))]
                });
            }
            Change::Transaction(delta) => {
                add(
                    &mut details,
                    delta,
                    |one| title(one, context),
                    |one| transaction(one, context),
                );
            }
        }
    }
    details.truncate(MOST);
    details
}

fn add<T>(
    details: &mut Vec<Detail>,
    delta: &Delta<T>,
    what: impl Fn(&T) -> String,
    fields: impl Fn(&T) -> Fields,
) {
    let Some(shown) = delta.after.as_ref().or(delta.before.as_ref()) else {
        return;
    };
    let before = delta.before.as_ref().map(&fields).unwrap_or_default();
    let after = delta.after.as_ref().map(&fields).unwrap_or_default();
    let value = |fields: &Fields, field: &str| {
        fields
            .iter()
            .find(|(name, _)| *name == field)
            .map(|(_, value)| value.clone())
            .filter(|value| !value.is_empty())
    };
    let names = if after.is_empty() { &before } else { &after };
    for (field, _) in names {
        let (before, after) = (value(&before, field), value(&after, field));
        if before != after {
            details.push(Detail {
                what: what(shown),
                field: (*field).to_owned(),
                before,
                after,
            });
        }
    }
}

/// The name of an account or a category.
fn name(id: Id, context: &Context<'_>) -> String {
    let budget = context.budget;
    if id == READY_TO_ASSIGN {
        return "Ready to assign".to_owned();
    }
    let account = budget.account(id).map(|one| &one.name);
    let category = budget.category(id).map(|one| &one.name);
    account
        .or(category)
        .cloned()
        .unwrap_or_else(|| "One that was deleted".to_owned())
}

fn yes(yes: bool) -> String {
    if yes { "Yes" } else { "No" }.to_owned()
}

fn settings(one: &Settings, context: &Context<'_>) -> Fields {
    let format = one.format();
    vec![
        ("Currency", one.currency.clone()),
        ("Numbers", format.money(Money::from_milli(1_234_560))),
        ("Dates", format.date(context.today)),
        ("First day of the week", format!("{:?}", one.week_starts)),
    ]
}

fn account(one: &Account) -> Fields {
    vec![
        ("Name", one.name.clone()),
        (
            "Kind",
            match one.kind {
                AccountKind::Cash => "Cash",
                AccountKind::Current => "Current account",
                AccountKind::Savings => "Savings",
                AccountKind::Loan => "Loan",
            }
            .to_owned(),
        ),
        ("Closed", yes(one.closed)),
        (
            "Last reconciled",
            one.reconciled.map(day_and_month).unwrap_or_default(),
        ),
    ]
}

fn group(one: &Group) -> Fields {
    vec![
        ("Name", one.name.clone()),
        ("Colour", one.colour.clone()),
        ("Hidden", yes(one.hidden)),
    ]
}

fn category(one: &Category, context: &Context<'_>) -> Fields {
    let group = context
        .budget
        .group(one.group)
        .map(|group| group.name.clone());
    vec![
        ("Name", one.name.clone()),
        ("Group", group.unwrap_or_default()),
        ("Hidden", yes(one.hidden)),
        ("Pinned to Home", yes(one.pinned.is_some())),
        ("Note", one.note.clone()),
    ]
}

fn payee(one: &Payee) -> Fields {
    vec![("Name", one.name.clone()), ("Hidden", yes(one.hidden))]
}

fn loan(one: &Loan, context: &Context<'_>) -> Fields {
    let some = |amount: Money| {
        if amount.is_zero() {
            String::new()
        } else {
            context.text(amount)
        }
    };
    vec![
        ("Borrowed", some(one.original)),
        (
            "Rate",
            if one.rate == 0 {
                String::new()
            } else {
                percent(i64::from(one.rate))
            },
        ),
        ("Payment", some(one.payment)),
        (
            "Payment day",
            one.payment_day
                .map(|day| day.to_string())
                .unwrap_or_default(),
        ),
        (
            "Category",
            one.category.map(|id| name(id, context)).unwrap_or_default(),
        ),
        ("With", one.who.clone()),
    ]
}

fn target(one: &CategoryTarget, context: &Context<'_>) -> String {
    let amount = context.text(one.amount);
    let by = one.by.map(short_month_and_year).unwrap_or_default();
    let text = match one.kind {
        TargetKind::Monthly => format!("{amount} every month"),
        TargetKind::Refill => format!("Refill to {amount} every month"),
        TargetKind::ByDate if one.yearly => format!("{amount} a year, due {by}"),
        TargetKind::ByDate => format!("{amount} by {by}"),
        TargetKind::PayOff => format!("Pay off by {by}"),
        TargetKind::Payment => "The payment of the loan".to_owned(),
    };
    if one.paused {
        format!("{text}, paused")
    } else {
        text
    }
}

fn title(one: &Transaction, context: &Context<'_>) -> String {
    format!(
        "{}, {}",
        context.transaction_view(one).title,
        day_and_month(one.date)
    )
}

fn transaction(one: &Transaction, context: &Context<'_>) -> Fields {
    let categories: Vec<_> = one
        .lines
        .iter()
        .map(|line| match line.category {
            Counts::Category(id) => name(id, context),
            Counts::ReadyToAssign => name(READY_TO_ASSIGN, context),
            Counts::Uncategorised => "Needs a category".to_owned(),
        })
        .collect();
    let payee = one
        .payee
        .and_then(|id| context.budget.payee(id))
        .map(|payee| payee.name.clone());
    vec![
        ("Amount", context.text(one.amount)),
        ("Date", context.format().date(one.date)),
        ("Account", name(one.account, context)),
        ("Payee", payee.unwrap_or_default()),
        ("Category", categories.join(", ")),
        ("Memo", one.memo.clone()),
        (
            "Cleared",
            match (one.cleared, one.kind) {
                (_, TransactionKind::Opening) => "",
                (Cleared::Uncleared, _) => "No",
                (Cleared::Cleared, _) => "Yes",
                (Cleared::Reconciled, _) => "Reconciled",
            }
            .to_owned(),
        ),
        (
            "Deleted",
            one.deleted.map(day_and_month).unwrap_or_default(),
        ),
    ]
}
