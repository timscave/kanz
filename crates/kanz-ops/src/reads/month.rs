//! The month: every category, what is left to do, and one category up close.

use kanz_core::{Category, Id, Money, Month, parts, short_month};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::define_read;
use crate::views::{AccountView, CategoryView, Reference, TransactionView, day_title, month_title};
use crate::{Amount, Context, Named, Nothing, Problem, Which, category};

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetMonthInput {
    /// This month when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
}

/// Ready to assign and the parts it is made of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReadyView {
    pub amount: Amount,
    /// Left from the months before.
    pub from_before: Amount,
    /// What came in this month.
    pub income: Amount,
    /// What is assigned this month.
    pub assigned: Amount,
    /// Overspent the month before.
    pub overspent_before: Amount,
    /// Assigned in later months, beyond their own income.
    pub held_for_later: Amount,
}

/// A group in a month, with its categories.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupView {
    pub id: Id,
    pub name: String,
    pub colour: String,
    pub hidden: bool,
    pub assigned: Amount,
    pub activity: Amount,
    pub available: Amount,
    pub categories: Vec<CategoryView>,
}

/// One part of the month's strip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StripPart {
    /// Nothing for the part the smaller groups share.
    pub group: Option<Reference>,
    pub colour: Option<String>,
    /// How many groups it stands for.
    pub groups: u32,
    pub assigned: Amount,
    pub spent: Amount,
}

/// How many categories each filter of Budget shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Counts {
    pub overspent: u32,
    pub underfunded: u32,
    pub with_money: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonthView {
    pub month: Month,
    /// "December 2026".
    pub title: String,
    pub ready_to_assign: ReadyView,
    pub assigned: Amount,
    /// What was spent, above zero.
    pub spent: Amount,
    /// What overspent categories are below zero by, together.
    pub overspent: Amount,
    /// What Fund targets would give, if Ready to assign has it.
    pub to_fund: Amount,
    pub counts: Counts,
    pub strip: Vec<StripPart>,
    pub groups: Vec<GroupView>,
    pub note: String,
}

define_read!(
    GET_MONTH = get_month(GetMonthInput) -> MonthView,
    "/months/{month}",
    "A month of the budget",
    "Every category of a month: what it carried in, Assigned, Activity, Available and what its \
     target asks for. With Ready to assign and the parts it is made of."
);

fn get_month(input: GetMonthInput, context: &Context<'_>) -> Result<MonthView, Problem> {
    Ok(month_view(
        input.month.unwrap_or_else(|| context.this_month()),
        context,
    ))
}

/// Whether a category is on the page of a month: a hidden one is only when it still holds
/// something.
fn shows(view: &CategoryView) -> bool {
    !view.hidden
        || [&view.assigned, &view.activity, &view.available]
            .iter()
            .any(|one| one.milli != 0)
}

pub(super) fn month_view(month: Month, context: &Context<'_>) -> MonthView {
    let budget = context.budget;
    let ready = budget.ready_to_assign(month);
    let flow = budget.flow(month);
    let categories = budget.categories();
    let mut counts = Counts::default();
    let mut to_fund = Money::ZERO;
    let mut groups = Vec::new();
    for group in budget.groups() {
        let views: Vec<_> = categories
            .iter()
            .filter(|category| category.group == group.id)
            .map(|category| context.category_view(category, month))
            .filter(shows)
            .collect();
        if group.hidden && views.is_empty() {
            continue;
        }
        let total = |pick: fn(&CategoryView) -> &Amount| {
            context.amount(views.iter().map(|view| pick(view).money()).sum())
        };
        for view in &views {
            let available = view.available.money();
            counts.overspent += u32::from(available.is_negative());
            counts.with_money += u32::from(available.is_positive());
            counts.underfunded += u32::from(view.to_fund.money().is_positive());
            to_fund += view.to_fund.money();
        }
        groups.push(GroupView {
            id: group.id,
            name: group.name.clone(),
            colour: group.colour.clone(),
            hidden: group.hidden,
            assigned: total(|view| &view.assigned),
            activity: total(|view| &view.activity),
            available: total(|view| &view.available),
            categories: views,
        });
    }
    MonthView {
        month,
        title: month_title(month),
        ready_to_assign: ReadyView {
            amount: context.amount(ready.amount),
            from_before: context.amount(ready.from_before),
            income: context.amount(ready.income),
            assigned: context.amount(ready.assigned),
            overspent_before: context.amount(ready.overspent_before),
            held_for_later: context.amount(ready.held_for_later),
        },
        assigned: context.amount(flow.assigned),
        spent: context.amount(-flow.activity),
        overspent: context.amount(flow.overspent),
        to_fund: context.amount(to_fund),
        counts,
        strip: strip(&groups, context),
        groups,
        note: budget
            .note(month)
            .map(|note| note.text.clone())
            .unwrap_or_default(),
    }
}

/// The month as one bar: what each group was assigned, and how much of that is spent.
fn strip(groups: &[GroupView], context: &Context<'_>) -> Vec<StripPart> {
    let assigned: Vec<_> = groups
        .iter()
        .enumerate()
        .map(|(at, group)| (at, group.assigned.money()))
        .collect();
    let cut = parts(&assigned);
    let spent = |at: usize| -groups[at].activity.money();
    let mut strip: Vec<_> = cut
        .named
        .iter()
        .map(|&(at, amount)| StripPart {
            group: Some(Reference::new(groups[at].id, &groups[at].name)),
            colour: Some(groups[at].colour.clone()),
            groups: 1,
            assigned: context.amount(amount),
            spent: context.amount(spent(at)),
        })
        .collect();
    if let Some((count, amount)) = cut.rest {
        let named = |at: &usize| cut.named.iter().any(|(one, _)| one == at);
        let rest = (0..groups.len()).filter(|at| !named(at)).map(spent).sum();
        strip.push(StripPart {
            group: None,
            colour: None,
            groups: u32::try_from(count).unwrap_or(u32::MAX),
            assigned: context.amount(amount),
            spent: context.amount(rest),
        });
    }
    strip
}

/// What waits for a person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ToDo {
    pub count: u32,
    /// Newest first.
    pub needs_category: Vec<TransactionView>,
    pub overspent: Vec<CategoryView>,
    /// What needs most first.
    pub underfunded: Vec<CategoryView>,
    pub reconcile: Vec<AccountView>,
    /// How many changes of this computer are in no budget and wait for a choice. `list_conflicts` has
    /// them.
    // The budget in memory does not know of them. `kanz-commands` fills it in, and adds it to `count`.
    pub conflicts: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Overview {
    /// "Tuesday 15 December".
    pub title: String,
    pub month: Month,
    pub ready_to_assign: Amount,
    pub assigned: Amount,
    pub spent: Amount,
    pub to_do: ToDo,
    /// The categories pinned to Home.
    pub pinned: Vec<CategoryView>,
    pub accounts: Vec<AccountView>,
    /// What the accounts of the budget hold together.
    pub in_accounts: Amount,
}

define_read!(
    GET_OVERVIEW = get_overview(Nothing) -> Overview,
    "/overview",
    "Overview",
    "Today at a glance: Ready to assign, what waits to be done (transactions that need a category, \
     overspent categories, targets to fund, accounts to reconcile, conflicts to settle), pinned \
     categories and account balances. Start here."
);

fn get_overview(_: Nothing, context: &Context<'_>) -> Result<Overview, Problem> {
    context.settings()?;
    let budget = context.budget;
    let month = context.this_month();
    let view = month_view(month, context);
    let all: Vec<_> = view
        .groups
        .into_iter()
        .flat_map(|group| group.categories)
        .collect();
    let some = |keep: fn(&CategoryView) -> bool| -> Vec<_> {
        all.iter().filter(|view| keep(view)).cloned().collect()
    };
    let mut overspent = some(|view| view.available.milli < 0);
    overspent.sort_by_key(|view| view.available.milli);
    let mut underfunded = some(|view| view.to_fund.milli > 0);
    underfunded.sort_by_key(|view| std::cmp::Reverse(view.to_fund.milli));
    let mut waiting: Vec<_> = budget.needs_category().collect();
    waiting.sort_by_key(|one| std::cmp::Reverse((one.date, one.id)));
    let accounts: Vec<_> = budget
        .accounts()
        .into_iter()
        .map(|account| context.account_view(account))
        .collect();
    let to_do = ToDo {
        count: 0,
        needs_category: waiting
            .into_iter()
            .map(|one| context.transaction_view(one))
            .collect(),
        overspent,
        underfunded,
        reconcile: accounts
            .iter()
            .filter(|account| account.to_reconcile)
            .cloned()
            .collect(),
        conflicts: 0,
    };
    let count = to_do.needs_category.len()
        + to_do.overspent.len()
        + to_do.underfunded.len()
        + to_do.reconcile.len();
    let mut pinned: Vec<&Category> = budget
        .categories()
        .into_iter()
        .filter(|one| one.pinned.is_some())
        .collect();
    pinned.sort_by_key(|one| one.pinned);
    let of_budget = accounts.iter().filter(|one| one.on_budget);
    let held = of_budget.map(|one| one.balance.money()).sum();
    Ok(Overview {
        title: day_title(context.today),
        month,
        ready_to_assign: view.ready_to_assign.amount,
        assigned: view.assigned,
        spent: view.spent,
        to_do: ToDo {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            ..to_do
        },
        pinned: pinned
            .into_iter()
            .map(|one| context.category_view(one, month))
            .collect(),
        in_accounts: context.amount(held),
        accounts,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetCategoryInput {
    pub category: Named,
    /// This month when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
}

/// What happened to a category in a month.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PastMonth {
    pub month: Month,
    /// "December".
    pub name: String,
    pub assigned: Amount,
    pub activity: Amount,
    pub available: Amount,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CategoryDetail {
    pub category: CategoryView,
    pub month: Month,
    pub note: String,
    /// The months in which something was assigned or happened, newest first, a year at most.
    pub history: Vec<PastMonth>,
    /// "420.00 spent of 300.00": of what was left from the month before and what was assigned.
    pub spent_text: String,
    /// What it takes to cover it, above zero. Zero when it is not overspent.
    pub overspent: Amount,
    /// For an overspent category, where the money comes from when nobody covers it.
    pub if_left: Option<String>,
    /// For an overspent category, the ones with most money available, to cover it from.
    pub cover_from: Vec<CategoryView>,
    /// Its transactions of the month, newest first. Left out where they are not at hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transactions: Option<Vec<TransactionView>>,
}

define_read!(
    GET_CATEGORY = get_category(GetCategoryInput) -> CategoryDetail,
    "/categories/{category}",
    "One category",
    "A category in a month: what it has available, what its target asks for, its transactions, the \
     months before, and where money could come from when it is overspent."
);

/// How many categories are offered to cover an overspent one.
const OFFERS: usize = 3;

fn get_category(input: GetCategoryInput, context: &Context<'_>) -> Result<CategoryDetail, Problem> {
    let budget = context.budget;
    let month = input.month.unwrap_or_else(|| context.this_month());
    let category = category(budget, &input.category)?;
    let view = context.category_view(category, month);
    let overspent = budget.category_month(category.id, month).overspent();
    let had = view.carried.money() + view.assigned.money();
    let spent_text = format!(
        "{} spent of {}",
        context
            .amount((-view.activity.money()).max(Money::ZERO))
            .text,
        context.amount(had).text
    );
    let if_left = overspent.is_positive().then(|| {
        let next = kanz_core::month_name(month.next());
        format!("Left as it is, it comes out of {next}’s Ready to assign.")
    });
    let mut cover_from = Vec::new();
    if overspent.is_positive() {
        cover_from = budget
            .categories()
            .into_iter()
            .map(|one| context.category_view(one, month))
            .filter(|one| !one.hidden && one.available.money() >= overspent)
            .collect();
        cover_from.sort_by_key(|one| std::cmp::Reverse(one.available.milli));
        cover_from.truncate(OFFERS);
    }
    let history = budget
        .category_months(category.id)
        .rev()
        .filter(|&(at, _)| at <= month)
        .take(12)
        .map(|(at, cell)| PastMonth {
            month: at,
            name: if at.year() == month.year() {
                kanz_core::month_name(at).to_owned()
            } else {
                format!("{} {}", short_month(at), at.year())
            },
            assigned: context.amount(cell.assigned),
            activity: context.amount(cell.activity),
            available: context.amount(cell.available),
        })
        .collect();
    let transactions = context
        .ledger
        .select(Which::InCategory(category.id, month))?
        .map(|some| {
            some.iter()
                .map(|one| context.transaction_view(one))
                .collect()
        });
    Ok(CategoryDetail {
        category: view,
        month,
        note: category.note.clone(),
        history,
        spent_text,
        overspent: context.amount(overspent),
        if_left,
        cover_from,
        transactions,
    })
}
