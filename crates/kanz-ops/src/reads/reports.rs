//! Where the money went, and income against spending.

use kanz_core::{
    Id, IncomeAndSpending, Money, Month, Spent, Window, month_name, parts, short_month,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::define_read;
use crate::views::Reference;
use crate::{Amount, Context, Named, Problem, category, group};

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpendingReportInput {
    /// The categories of this group. Every group when this and `category` are left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Named>,
    /// This category alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Named>,
    /// The last month of the report. This month when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Month>,
    /// How many months, 6 when left out and 24 at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub months: Option<u8>,
}

/// A month on the axis of a report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonthName {
    pub month: Month,
    /// "Dec".
    pub short: String,
    /// "December".
    pub name: String,
    /// It is not over yet.
    pub running: bool,
}

/// A part of a month's column.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ColumnPart {
    /// Nothing for the part the smaller ones share.
    pub of: Option<Reference>,
    pub colour: Option<String>,
    /// How many it stands for.
    pub count: u32,
    pub spent: Amount,
}

/// A group or a category over the months of a report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpendingRow {
    pub id: Id,
    pub name: String,
    pub colour: String,
    /// What was spent in each month. Below zero when more came back.
    pub months: Vec<Amount>,
    /// The average of the full months.
    pub average: Option<Amount>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpendingReport {
    /// "Jul to Dec 2026".
    pub title: String,
    pub months: Vec<MonthName>,
    /// Nothing for all spending.
    pub group: Option<Reference>,
    pub category: Option<Reference>,
    /// Everything in the report, month by month.
    pub total: SpendingRow,
    /// Its groups or its categories. The most spent in the last month first.
    pub rows: Vec<SpendingRow>,
    /// Each month cut in parts by the last one: the same groups in every column.
    pub columns: Vec<Vec<ColumnPart>>,
}

define_read!(
    SPENDING_REPORT = spending_report(SpendingReportInput) -> SpendingReport,
    "/reports/spending",
    "Spending over months",
    "What was spent month by month, with averages over the full months: by group, by the categories \
     of a group, or for one category."
);

fn window(last: Option<Month>, months: Option<u8>, context: &Context<'_>) -> Window {
    let began = context.budget.months().next().map(|(month, _)| month);
    Window::new(
        last.unwrap_or_else(|| context.this_month()),
        months.unwrap_or(6).clamp(1, 24),
        context.this_month(),
        began.unwrap_or_else(|| context.this_month()),
    )
}

fn names(window: &Window, context: &Context<'_>) -> Vec<MonthName> {
    window
        .months
        .iter()
        .map(|&month| MonthName {
            month,
            short: short_month(month).to_owned(),
            name: month_name(month).to_owned(),
            running: month >= context.this_month(),
        })
        .collect()
}

/// "Jul to Dec 2026", "Nov 2026 to Apr 2027".
fn title(window: &Window) -> String {
    let (Some(&first), Some(&last)) = (window.months.first(), window.months.last()) else {
        return String::new();
    };
    let last_text = kanz_core::short_month_and_year(last);
    if first == last {
        last_text
    } else if first.year() == last.year() {
        format!("{} to {last_text}", short_month(first))
    } else {
        format!("{} to {last_text}", kanz_core::short_month_and_year(first))
    }
}

fn spending_report(
    input: SpendingReportInput,
    context: &Context<'_>,
) -> Result<SpendingReport, Problem> {
    let budget = context.budget;
    let window = window(input.last, input.months, context);
    let one = input
        .category
        .as_ref()
        .map(|named| category(budget, named))
        .transpose()?;
    let within = match (&input.group, one) {
        (_, Some(one)) => budget.group(one.group),
        (Some(named), None) => Some(group(budget, named)?),
        (None, None) => None,
    };
    let categories: Vec<_> = budget
        .categories()
        .into_iter()
        .filter(|category| match (one, within) {
            (Some(one), _) => category.id == one.id,
            (None, Some(group)) => category.group == group.id,
            (None, None) => true,
        })
        .collect();
    // By group at the top, by category below it.
    let key = |category: &kanz_core::Category| {
        if within.is_none() {
            category.group
        } else {
            category.id
        }
    };
    let activity = || {
        categories.iter().flat_map(|category| {
            let key = key(category);
            budget
                .category_months(category.id)
                .map(move |(month, cell)| (key, month, cell.activity))
        })
    };
    let nothing = || {
        let months = vec![Money::ZERO; window.months.len()];
        Spent {
            average: window.average(&months),
            months,
        }
    };
    let row = |id: Id, name: &str, colour: &str, spent: &Spent| SpendingRow {
        id,
        name: name.to_owned(),
        colour: colour.to_owned(),
        months: spent
            .months
            .iter()
            .map(|&month| context.amount(month))
            .collect(),
        average: spent.average.map(|average| context.amount(average)),
    };
    let by_key = window.spending(activity());
    let mut rows = Vec::new();
    if one.is_none() {
        let mut add = |id: Id, name: &str, colour: &str, hidden: bool| {
            let spent = by_key.get(&id).cloned().unwrap_or_else(nothing);
            if !hidden || spent.months.iter().any(|month| !month.is_zero()) {
                rows.push(row(id, name, colour, &spent));
            }
        };
        match within {
            None => {
                for group in budget.groups() {
                    add(group.id, &group.name, &group.colour, group.hidden);
                }
            }
            Some(group) => {
                for category in &categories {
                    add(category.id, &category.name, &group.colour, category.hidden);
                }
            }
        }
    }
    let latest = |row: &SpendingRow| row.months.last().map_or(0, |month| month.milli);
    rows.sort_by_key(|row| {
        std::cmp::Reverse((latest(row), row.average.as_ref().map_or(0, |a| a.milli)))
    });
    let all = window.spending(activity().map(|(_, month, amount)| ((), month, amount)));
    let all = all.get(&()).cloned().unwrap_or_else(nothing);
    let (id, name, colour) = match (one, within) {
        (Some(one), Some(group)) => (one.id, one.name.as_str(), group.colour.as_str()),
        (None, Some(group)) => (group.id, group.name.as_str(), group.colour.as_str()),
        _ => (0, "All spending", ""),
    };
    Ok(SpendingReport {
        title: title(&window),
        months: names(&window, context),
        group: within.map(|group| Reference::new(group.id, &group.name)),
        category: one.map(|one| Reference::new(one.id, &one.name)),
        total: row(id, name, colour, &all),
        columns: columns(&rows, window.months.len(), context),
        rows,
    })
}

/// Cuts every month in the same parts: those the last month has by the rule of the strip.
fn columns(rows: &[SpendingRow], months: usize, context: &Context<'_>) -> Vec<Vec<ColumnPart>> {
    let spent = |row: &SpendingRow, month: usize| row.months[month].money();
    let last: Vec<_> = match months.checked_sub(1) {
        Some(last) => rows
            .iter()
            .enumerate()
            .map(|(at, row)| (at, spent(row, last)))
            .collect(),
        None => return Vec::new(),
    };
    let cut = parts(&last);
    let named: Vec<usize> = cut.named.iter().map(|&(at, _)| at).collect();
    (0..months)
        .map(|month| {
            let mut column: Vec<_> = named
                .iter()
                .map(|&at| ColumnPart {
                    of: Some(Reference::new(rows[at].id, &rows[at].name)),
                    colour: Some(rows[at].colour.clone()),
                    count: 1,
                    spent: context.amount(spent(&rows[at], month)),
                })
                .collect();
            let rest: Vec<_> = (0..rows.len()).filter(|at| !named.contains(at)).collect();
            if !rest.is_empty() {
                column.push(ColumnPart {
                    of: None,
                    colour: None,
                    count: u32::try_from(rest.len()).unwrap_or(u32::MAX),
                    spent: context.amount(rest.iter().map(|&at| spent(&rows[at], month)).sum()),
                });
            }
            column
        })
        .collect()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IncomeReportInput {
    /// The last month of the report. This month when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Month>,
    /// How many months, 6 when left out and 24 at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub months: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IncomeRow {
    pub month: MonthName,
    pub income: Amount,
    pub spent: Amount,
    /// Income less what was spent. Below zero when more was spent.
    pub left: Amount,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IncomeReport {
    /// "Jul to Dec 2026".
    pub title: String,
    /// Oldest first.
    pub months: Vec<IncomeRow>,
    /// What an average full month left.
    pub average_left: Option<Amount>,
}

define_read!(
    INCOME_REPORT = income_report(IncomeReportInput) -> IncomeReport,
    "/reports/income",
    "Income and spending",
    "Income against spending, month by month, with what an average full month left over."
);

fn income_report(input: IncomeReportInput, context: &Context<'_>) -> Result<IncomeReport, Problem> {
    let window = window(input.last, input.months, context);
    let figures: Vec<_> = window
        .months
        .iter()
        .map(|&month| {
            let flow = context.budget.flow(month);
            IncomeAndSpending::new(flow.income, flow.activity)
        })
        .collect();
    let left: Vec<_> = figures.iter().map(|month| month.left).collect();
    Ok(IncomeReport {
        title: title(&window),
        average_left: window.average(&left).map(|left| context.amount(left)),
        months: names(&window, context)
            .into_iter()
            .zip(figures)
            .map(|(month, figures)| IncomeRow {
                month,
                income: context.amount(figures.income),
                spent: context.amount(figures.spent),
                left: context.amount(figures.left),
            })
            .collect(),
    })
}
