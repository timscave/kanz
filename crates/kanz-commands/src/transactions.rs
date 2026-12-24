//! Finding transactions: in the register, then the ones to show from the file.

use kanz_core::{Cleared, Date, Id, Money, Month, NumberFormat, fold, month_and_year, read_amount};
use kanz_ops::views::TransactionView;
use kanz_ops::{Amount, Named, Problem, account, category, group, payee};
use kanz_store::{TRANSACTION, read_transactions};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::problem;
use crate::register::Row;
use crate::registry::Reading;

/// Which transactions a list keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    #[default]
    All,
    NeedsCategory,
    NotCleared,
    /// The ones deleted, which can be restored for 30 days.
    Deleted,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindTransactionsInput {
    /// A part of a payee, a category, an account or a memo, or an amount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Every account of the budget when left out. A loan has to be named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Named>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Named>,
    /// Any category of this group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Named>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payee: Option<Named>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
    /// From this day on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Date>,
    /// Up to and with this day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Date>,
    #[serde(default)]
    pub show: Show,
    /// How many to answer with, 50 when left out and 500 at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// How many to skip, for the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
}

/// How many of the transactions found are in a month.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonthCount {
    pub month: Month,
    /// "December 2026".
    pub title: String,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Found {
    /// How many there are in all.
    pub count: u32,
    /// What they add up to.
    pub total: Amount,
    /// How many of them each filter would leave, whatever `show` is.
    pub all: u32,
    pub needs_category: u32,
    pub not_cleared: u32,
    /// Newest first.
    pub months: Vec<MonthCount>,
    /// Newest first.
    pub transactions: Vec<TransactionView>,
    /// The offset of the next page. Nothing on the last one.
    pub next: Option<u32>,
}

/// A text looked for: the records whose names have it, and what it is itself.
struct Text {
    folded: String,
    payees: Vec<Id>,
    accounts: Vec<Id>,
    categories: Vec<Id>,
    amount: Option<Money>,
}

impl Text {
    fn new(typed: Option<&str>, reading: &Reading<'_>) -> Option<Self> {
        let folded = fold(typed.unwrap_or_default());
        if folded.is_empty() {
            return None;
        }
        let budget = reading.context.budget;
        let has = |name: &str| fold(name).contains(&folded);
        let mut payees: Vec<_> = budget
            .payees()
            .filter(|one| has(&one.name))
            .map(|one| one.id)
            .collect();
        payees.sort_unstable();
        let named = budget.accounts().into_iter().filter(|one| has(&one.name));
        let accounts = named.map(|one| one.id).collect();
        let named = budget.categories().into_iter();
        let named = named.filter(|one| has(&one.name));
        let income = has("Ready to assign").then_some(kanz_core::READY_TO_ASSIGN);
        let categories = named.map(|one| one.id).chain(income).collect();
        let numbers = reading.context.format().numbers;
        let amount = read_amount(&folded, numbers)
            .or_else(|_| read_amount(&folded, NumberFormat::SpaceDot))
            .ok()
            .map(Money::abs);
        Some(Self {
            folded,
            payees,
            accounts,
            categories,
            amount,
        })
    }

    fn is_in(&self, row: &Row) -> bool {
        row.payee
            .is_some_and(|payee| self.payees.binary_search(&payee).is_ok())
            || row
                .transfer
                .is_some_and(|account| self.accounts.contains(&account))
            || row
                .categories
                .iter()
                .any(|one| self.categories.contains(one))
            || self.amount == Some(row.amount.abs())
            || row.memo.contains(&self.folded)
    }
}

pub fn find_transactions(
    input: FindTransactionsInput,
    reading: &Reading<'_>,
) -> Result<Found, Problem> {
    let context = &reading.context;
    let budget = context.budget;
    let of_account = input
        .account
        .as_ref()
        .map(|named| account(budget, named))
        .transpose()?;
    let accounts: Vec<Id> = match of_account {
        Some(account) => vec![account.id],
        None => {
            let of_budget = budget.accounts().into_iter().filter(|one| one.on_budget);
            of_budget.map(|one| one.id).collect()
        }
    };
    let of_category = match &input.category {
        Some(Named::Id(kanz_core::READY_TO_ASSIGN)) => Some(kanz_core::READY_TO_ASSIGN),
        Some(named) => Some(category(budget, named)?.id),
        None => None,
    };
    let of_group: Option<Vec<Id>> = match &input.group {
        Some(named) => {
            let group = group(budget, named)?.id;
            let categories = budget.categories().into_iter();
            let of_group = categories.filter(|one| one.group == group);
            Some(of_group.map(|one| one.id).collect())
        }
        None => None,
    };
    let of_payee = match &input.payee {
        Some(named) => Some(payee(budget, named)?.id),
        None => None,
    };
    let from = input.from.max(input.month.map(Month::first_day));
    let to = match (input.to, input.month.map(Month::last_day)) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let text = Text::new(input.text.as_deref(), reading);
    let wanted = |row: &Row| {
        row.deleted == (input.show == Show::Deleted)
            && from.is_none_or(|from| row.date >= from)
            && to.is_none_or(|to| row.date <= to)
            && accounts.contains(&row.account)
            && of_payee.is_none_or(|payee| row.payee == Some(payee))
            && of_category.is_none_or(|category| row.categories.contains(&category))
            && of_group
                .as_ref()
                .is_none_or(|group| row.categories.iter().any(|one| group.contains(one)))
            && text.as_ref().is_none_or(|text| text.is_in(row))
    };

    let mut needing: Vec<_> = budget.needs_category().map(|one| one.id).collect();
    needing.sort_unstable();
    let limit = input.limit.unwrap_or(50).min(500);
    let offset = input.offset.unwrap_or(0);
    let mut months: Vec<(Month, u32)> = Vec::new();
    let (mut count, mut all, mut needs_category, mut not_cleared) = (0, 0, 0, 0);
    let (mut total, mut newer) = (Money::ZERO, Money::ZERO);
    let mut shown = Vec::new();
    for row in reading.register.newest_first().filter(|row| wanted(row)) {
        let needs = needing.binary_search(&row.id).is_ok();
        let uncleared = row.cleared == Cleared::Uncleared;
        all += 1;
        needs_category += u32::from(needs);
        not_cleared += u32::from(uncleared);
        let kept = match input.show {
            Show::All | Show::Deleted => true,
            Show::NeedsCategory => needs,
            Show::NotCleared => uncleared,
        };
        if !kept {
            continue;
        }
        if count < offset {
            newer += row.amount;
        } else if count - offset < limit {
            shown.push(row.id);
        }
        count += 1;
        total += row.amount;
        let month = row.date.month();
        match months.last_mut() {
            Some((last, count)) if *last == month => *count += 1,
            _ => months.push((month, 1)),
        }
    }

    let numbers = serde_json::to_string(&shown).unwrap_or_default();
    let transactions = read_transactions(
        reading.sql,
        &format!(
            "SELECT {TRANSACTION} FROM transactions t WHERE t.id IN (SELECT value FROM json_each(?1))
             ORDER BY t.date DESC, t.id DESC"
        ),
        [numbers],
    )
    .map_err(problem)?;
    let mut views: Vec<_> = transactions
        .iter()
        .map(|one| context.transaction_view(one))
        .collect();
    // What the account held after each, when nothing is left out of the list before them.
    let alone = input.show == Show::All
        && of_category.is_none()
        && of_group.is_none()
        && of_payee.is_none()
        && to.is_none()
        && text.is_none();
    if let (Some(account), true) = (of_account, alone) {
        let mut balance = budget.balance(account.id).working - newer;
        for (view, transaction) in views.iter_mut().zip(&transactions) {
            view.balance = Some(context.amount(balance));
            balance -= transaction.amount;
        }
    }
    let next = offset.saturating_add(u32::try_from(views.len()).unwrap_or(u32::MAX));
    Ok(Found {
        count,
        total: context.amount(total),
        all,
        needs_category,
        not_cleared,
        months: months
            .into_iter()
            .map(|(month, count)| MonthCount {
                month,
                title: month_and_year(month),
                count,
            })
            .collect(),
        next: (!views.is_empty() && next < count).then_some(next),
        transactions: views,
    })
}
