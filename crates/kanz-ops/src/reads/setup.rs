//! What the budget is made of, its settings, and finding things in it.

use kanz_core::{Account, Category, DateFormat, Id, NumberFormat, Payee, Weekday, fold};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::define_read;
use crate::views::{AccountView, Reference};
use crate::{Amount, Context, Nothing, Problem, fit};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsView {
    /// False before the budget was started. The rest is what it would start with.
    pub started: bool,
    /// The three letters of the currency.
    pub currency: String,
    pub numbers: NumberFormat,
    pub dates: DateFormat,
    pub week_starts: Weekday,
    pub today: kanz_core::Date,
}

define_read!(
    GET_SETTINGS = get_settings(Nothing) -> SettingsView,
    "/settings",
    "Settings",
    "The currency, how numbers and dates are written, and the first day of the week."
);

fn get_settings(_: Nothing, context: &Context<'_>) -> Result<SettingsView, Problem> {
    let settings = context.budget.settings();
    let format = context.format();
    Ok(SettingsView {
        started: settings.is_some(),
        currency: settings.map(|one| one.currency.clone()).unwrap_or_default(),
        numbers: format.numbers,
        dates: format.dates,
        week_starts: settings.map_or(Weekday::Monday, |one| one.week_starts),
        today: context.today,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetupCategory {
    pub id: Id,
    pub name: String,
    pub hidden: bool,
    pub pinned: bool,
    pub note: String,
    /// Its target in words. Nothing without one.
    pub target: Option<String>,
    /// How many transactions it has.
    pub uses: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetupGroup {
    pub id: Id,
    pub name: String,
    pub colour: String,
    pub hidden: bool,
    pub categories: Vec<SetupCategory>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetupPayee {
    pub id: Id,
    pub name: String,
    pub hidden: bool,
    /// How many transactions it has.
    pub uses: u32,
    /// The category it was last used with.
    pub usual_category: Option<Reference>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Setup {
    pub accounts: Vec<AccountView>,
    /// Everything in the accounts, less what is owed.
    pub net_worth: Amount,
    pub groups: Vec<SetupGroup>,
    /// By name.
    pub payees: Vec<SetupPayee>,
}

define_read!(
    GET_SETUP = get_setup(Nothing) -> Setup,
    "/setup",
    "Accounts, categories and payees",
    "Every account, group, category and payee with its number, hidden and closed ones included."
);

fn get_setup(_: Nothing, context: &Context<'_>) -> Result<Setup, Problem> {
    let budget = context.budget;
    let month = context.this_month();
    let categories = budget.categories();
    let mut payees: Vec<_> = budget
        .payees()
        .map(|payee| (fold(&payee.name), payee_view(payee, context)))
        .collect();
    payees.sort_by(|(a, _), (b, _)| a.cmp(b));
    let accounts = budget.accounts();
    Ok(Setup {
        net_worth: context.amount(
            accounts
                .iter()
                .map(|one| budget.balance(one.id).working)
                .sum(),
        ),
        accounts: accounts
            .into_iter()
            .map(|one| context.account_view(one))
            .collect(),
        groups: budget
            .groups()
            .into_iter()
            .map(|group| SetupGroup {
                id: group.id,
                name: group.name.clone(),
                colour: group.colour.clone(),
                hidden: group.hidden,
                categories: categories
                    .iter()
                    .filter(|category| category.group == group.id)
                    .map(|category| SetupCategory {
                        id: category.id,
                        name: category.name.clone(),
                        hidden: category.hidden,
                        pinned: category.pinned.is_some(),
                        note: category.note.clone(),
                        target: context
                            .category_view(category, month)
                            .target
                            .map(|one| one.text),
                        uses: budget.uses(category.id),
                    })
                    .collect(),
            })
            .collect(),
        payees: payees.into_iter().map(|(_, payee)| payee).collect(),
    })
}

fn payee_view(payee: &Payee, context: &Context<'_>) -> SetupPayee {
    let budget = context.budget;
    let usual = budget.last_use(payee.id).and_then(|last| {
        if last.category == kanz_core::READY_TO_ASSIGN {
            return Some(Reference::new(last.category, "Ready to assign"));
        }
        budget
            .category(last.category)
            .map(|one| Reference::new(one.id, &one.name))
    });
    SetupPayee {
        id: payee.id,
        name: payee.name.clone(),
        hidden: payee.hidden,
        uses: budget.uses(payee.id),
        usual_category: usual,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchInput {
    /// What to look for: a part of a name.
    pub text: String,
    /// How many of each kind, 8 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FoundCategory {
    pub id: Id,
    pub name: String,
    pub group: String,
    pub colour: String,
    pub available: Amount,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchResults {
    pub categories: Vec<FoundCategory>,
    pub accounts: Vec<AccountView>,
    pub payees: Vec<SetupPayee>,
}

define_read!(
    SEARCH = search(SearchInput) -> SearchResults,
    "/search",
    "Search",
    "Categories, accounts and payees by a part of their name, the best fit first, each with its \
     figure. For transactions use `find_transactions`."
);

/// The best fits first; those that fit alike keep the order they came in.
fn best<'a, T>(
    typed: &str,
    limit: usize,
    all: impl IntoIterator<Item = &'a T>,
    name: impl Fn(&T) -> &str,
) -> Vec<&'a T> {
    let mut found: Vec<_> = all
        .into_iter()
        .filter_map(|one| Some((fit(&fold(name(one)), typed)?, one)))
        .collect();
    found.sort_by_key(|&(fit, _)| fit);
    found.truncate(limit);
    found.into_iter().map(|(_, one)| one).collect()
}

fn search(input: SearchInput, context: &Context<'_>) -> Result<SearchResults, Problem> {
    let budget = context.budget;
    let typed = fold(&input.text);
    let limit = usize::from(input.limit.unwrap_or(8)).min(50);
    if typed.is_empty() {
        return Ok(SearchResults {
            categories: vec![],
            accounts: vec![],
            payees: vec![],
        });
    }
    let month = context.this_month();
    let hidden = |category: &Category| {
        category.hidden
            || budget
                .group(category.group)
                .is_some_and(|group| group.hidden)
    };
    let categories = budget.categories().into_iter().filter(|one| !hidden(one));
    let accounts = budget.accounts().into_iter().filter(|one| !one.closed);
    let payees = budget.payees().filter(|one| !one.hidden);
    let mut payees = best(&typed, usize::MAX, payees, |one: &Payee| &one.name);
    // Among payees that fit alike, the one used most.
    payees.sort_by_key(|one| {
        (
            fit(&fold(&one.name), &typed),
            std::cmp::Reverse(budget.uses(one.id)),
        )
    });
    payees.truncate(limit);
    Ok(SearchResults {
        categories: best(&typed, limit, categories, |one: &Category| &one.name)
            .into_iter()
            .map(|one| FoundCategory {
                id: one.id,
                name: one.name.clone(),
                group: context.group_name(one).to_owned(),
                colour: budget
                    .group(one.group)
                    .map(|g| g.colour.clone())
                    .unwrap_or_default(),
                available: context.amount(budget.category_month(one.id, month).available),
            })
            .collect(),
        accounts: best(&typed, limit, accounts, |one: &Account| &one.name)
            .into_iter()
            .map(|one| context.account_view(one))
            .collect(),
        payees: payees
            .into_iter()
            .map(|one| payee_view(one, context))
            .collect(),
    })
}
