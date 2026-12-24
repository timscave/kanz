//! Finding transactions. They stay in the file, so this read is SQL.

use kanz_core::{Date, Id, Money, Month, NumberFormat, fold, month_and_year, read_amount};
use kanz_ops::views::TransactionView;
use kanz_ops::{Amount, Named, Problem, account, category, group, payee};
use kanz_store::{TRANSACTION, log::like, read_transactions};
use rusqlite::types::Value as Sql;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::problem;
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

/// The conditions of a query, and what they are given.
#[derive(Default)]
struct Conditions {
    sql: Vec<String>,
    values: Vec<Sql>,
}

impl Conditions {
    /// The place of a value in the query.
    fn value(&mut self, value: impl Into<Sql>) -> String {
        self.values.push(value.into());
        format!("?{}", self.values.len())
    }

    fn ids(&mut self, ids: impl IntoIterator<Item = Id>) -> String {
        let ids: Vec<_> = ids.into_iter().map(|id| id.to_string()).collect();
        let list = self.value(format!("[{}]", ids.join(",")));
        format!("(SELECT value FROM json_each({list}))")
    }

    fn all(&self) -> String {
        self.sql.join(" AND ")
    }
}

pub fn find_transactions(
    input: FindTransactionsInput,
    reading: &Reading<'_>,
) -> Result<Found, Problem> {
    let context = &reading.context;
    let budget = context.budget;
    let mut wanted = Conditions::default();
    wanted.sql.push(
        if input.show == Show::Deleted {
            "t.deleted IS NOT NULL"
        } else {
            "t.deleted IS NULL"
        }
        .to_owned(),
    );
    let mut alone = input.show == Show::All;
    let of_account = input
        .account
        .as_ref()
        .map(|named| account(budget, named))
        .transpose()?;
    if let Some(account) = of_account {
        let id = wanted.value(account.id);
        wanted.sql.push(format!("t.account_id = {id}"));
    } else {
        let beside = budget.accounts().into_iter().filter(|one| !one.on_budget);
        let ids = wanted.ids(beside.map(|one| one.id));
        wanted.sql.push(format!("t.account_id NOT IN {ids}"));
    }
    let mut categories = Vec::new();
    if let Some(named) = &input.category {
        let id = match named {
            Named::Id(kanz_core::READY_TO_ASSIGN) => kanz_core::READY_TO_ASSIGN,
            named => category(budget, named)?.id,
        };
        categories.push(vec![id]);
    }
    if let Some(named) = &input.group {
        let group = group(budget, named)?.id;
        let of_group = budget
            .categories()
            .into_iter()
            .filter(|one| one.group == group);
        categories.push(of_group.map(|one| one.id).collect());
    }
    for some in categories {
        alone = false;
        let ids = wanted.ids(some);
        wanted.sql.push(format!(
            "t.id IN (SELECT transaction_id FROM transaction_lines WHERE category_id IN {ids})"
        ));
    }
    if let Some(named) = &input.payee {
        alone = false;
        let id = wanted.value(payee(budget, named)?.id);
        wanted.sql.push(format!("t.payee_id = {id}"));
    }
    let month = input.month;
    let from = input.from.max(month.map(Month::first_day));
    let to = match (input.to, month.map(Month::last_day)) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    if let Some(from) = from {
        let from = wanted.value(from.to_string());
        wanted.sql.push(format!("t.date >= {from}"));
    }
    if let Some(to) = to {
        alone = false;
        let to = wanted.value(to.to_string());
        wanted.sql.push(format!("t.date <= {to}"));
    }
    let typed = fold(input.text.as_deref().unwrap_or_default());
    if !typed.is_empty() {
        alone = false;
        matching(&typed, reading, &mut wanted);
    }

    let needing = wanted.ids(budget.needs_category().map(|one| one.id));
    let needs = format!("t.id IN {needing}");
    let kept = match input.show {
        Show::All | Show::Deleted => "TRUE",
        Show::NeedsCategory => &needs,
        Show::NotCleared => "t.cleared = 'uncleared'",
    };
    let mut found = Found {
        count: 0,
        total: context.amount(Money::ZERO),
        all: 0,
        needs_category: 0,
        not_cleared: 0,
        months: Vec::new(),
        transactions: Vec::new(),
        next: None,
    };
    let mut total = Money::ZERO;
    let sql = reading.sql;
    let fault = |error: rusqlite::Error| problem(error.into());
    let mut months = sql
        .prepare_cached(&format!(
            "SELECT substr(t.date, 1, 7) AS month, count(*), total(t.cleared = 'uncleared'),
                 total({needs}), total({kept}), sum(iif({kept}, t.amount, 0))
             FROM transactions t WHERE {} GROUP BY month ORDER BY month DESC",
            wanted.all()
        ))
        .map_err(fault)?;
    let mut rows = months
        .query(rusqlite::params_from_iter(&wanted.values))
        .map_err(fault)?;
    while let Some(row) = rows.next().map_err(fault)? {
        let number = |index: usize| -> Result<u32, Problem> {
            // SQLite's total() is a real number, and these are small.
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Ok(row.get::<_, f64>(index).map_err(fault)? as u32)
        };
        found.all += row.get::<_, u32>(1).map_err(fault)?;
        found.not_cleared += number(2)?;
        found.needs_category += number(3)?;
        let count = number(4)?;
        found.count += count;
        total += Money::from_milli(row.get(5).map_err(fault)?);
        let month: Month = row
            .get::<_, String>(0)
            .map_err(fault)?
            .parse()
            .map_err(|_| Problem::invalid("The file has a month that is none."))?;
        if count > 0 {
            found.months.push(MonthCount {
                month,
                title: month_and_year(month),
                count,
            });
        }
    }
    found.total = context.amount(total);

    let limit = input.limit.unwrap_or(50).min(500);
    let offset = input.offset.unwrap_or(0);
    wanted.sql.push(kept.to_owned());
    let (take, skip) = (wanted.value(limit), wanted.value(offset));
    let transactions = read_transactions(
        sql,
        &format!(
            "SELECT {TRANSACTION} FROM transactions t WHERE {}
             ORDER BY t.date DESC, t.id DESC LIMIT {take} OFFSET {skip}",
            wanted.all()
        ),
        rusqlite::params_from_iter(&wanted.values),
    )
    .map_err(problem)?;
    let shown = u32::try_from(transactions.len()).unwrap_or(u32::MAX);
    let next = offset.saturating_add(shown);
    found.next = (shown > 0 && next < found.count).then_some(next);
    found.transactions = transactions
        .iter()
        .map(|one| context.transaction_view(one))
        .collect();

    // What the account held after each, when nothing is left out of the list before them.
    if let (Some(account), true) = (of_account, alone) {
        let newer: i64 = sql
            .prepare_cached(
                "SELECT coalesce(sum(amount), 0) FROM (SELECT amount FROM transactions
                     WHERE account_id = ?1 AND deleted IS NULL
                     ORDER BY date DESC, id DESC LIMIT ?2)",
            )
            .and_then(|mut newer| {
                newer.query_row(rusqlite::params![account.id, offset], |row| row.get(0))
            })
            .map_err(fault)?;
        let mut balance = budget.balance(account.id).working - Money::from_milli(newer);
        for (view, transaction) in found.transactions.iter_mut().zip(&transactions) {
            view.balance = Some(context.amount(balance));
            balance -= transaction.amount;
        }
    }
    Ok(found)
}

/// Keeps the transactions that have a text in a name or a memo, or its amount.
fn matching(typed: &str, reading: &Reading<'_>, wanted: &mut Conditions) {
    let budget = reading.context.budget;
    let has = |name: &str| fold(name).contains(typed);
    let payees = budget
        .payees()
        .filter(|one| has(&one.name))
        .map(|one| one.id);
    let payees = wanted.ids(payees.collect::<Vec<_>>());
    let named: Vec<_> = budget
        .accounts()
        .into_iter()
        .filter(|one| has(&one.name))
        .map(|one| one.id)
        .collect();
    let accounts = wanted.ids(named);
    let mut named: Vec<_> = budget
        .categories()
        .into_iter()
        .filter(|one| has(&one.name))
        .map(|one| one.id)
        .collect();
    if has("Ready to assign") {
        named.push(kanz_core::READY_TO_ASSIGN);
    }
    let categories = wanted.ids(named);
    let memo = wanted.value(format!("%{}%", like(typed)));
    let mut any = format!(
        "t.payee_id IN {payees} OR t.transfer_account_id IN {accounts}
         OR t.search LIKE {memo} ESCAPE '\\'
         OR t.id IN (SELECT transaction_id FROM transaction_lines WHERE category_id IN {categories})"
    );
    let format = reading.context.format();
    let amount =
        read_amount(typed, format.numbers).or_else(|_| read_amount(typed, NumberFormat::SpaceDot));
    if let Ok(amount) = amount {
        let amount = wanted.value(amount.abs().milli());
        any.push_str(&format!(" OR abs(t.amount) = {amount}"));
    }
    wanted.sql.push(format!("({any})"));
}
