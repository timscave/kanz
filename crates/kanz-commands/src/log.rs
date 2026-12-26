//! History: listing changes, looking into one, and what is behind a figure.

use kanz_core::{Date, Entity, Id, Month, history_day, month_and_year, month_name};
use kanz_ops::views::TransactionView;
use kanz_ops::{Amount, Area, Effect, LaterChange, Ledger, Named, Place, Problem, Which, account};
use kanz_store::log::{self, Listing};
use kanz_store::{ChangeHead, Numbers};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::held;
use crate::details::Detail;
use crate::registry::Reading;
use crate::{Clock, SqlLedger, problem};

/// A change as History shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChangeView {
    pub id: Id,
    /// What it did, in a sentence.
    pub did: String,
    pub area: Area,
    pub date: Date,
    /// "Today", "Yesterday" or "Sun 13 Dec".
    pub day: String,
    /// "09:12".
    pub time: String,
    pub undone: bool,
    /// The budget made it itself, such as interest.
    pub automatic: bool,
    /// Why, when a reason was given.
    pub reason: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The day it was made, when it was saved here on another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<MadeOn>,
    /// Whether what was last done with it is not on the main server yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
}

/// When a change was made that came from another device later.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MadeOn {
    pub date: Date,
    /// "Made yesterday" or "Made Thu 31 Dec".
    pub text: String,
}

impl MadeOn {
    fn new(date: Date, today: Date) -> Self {
        let text = match history_day(date, today).as_str() {
            "Today" => "Made today".to_owned(),
            "Yesterday" => "Made yesterday".to_owned(),
            day => format!("Made {day}"),
        };
        Self { date, text }
    }
}

pub fn view(head: ChangeHead, clock: &Clock, today: Date) -> ChangeView {
    let date = clock.date(head.at);
    ChangeView {
        id: head.id,
        did: head.did,
        area: match head.area {
            kanz_store::Area::Transactions => Area::Transactions,
            kanz_store::Area::Budget => Area::Budget,
            kanz_store::Area::Accounts => Area::Accounts,
        },
        date,
        day: history_day(date, today),
        time: clock.time(head.at),
        undone: !head.applied,
        automatic: head.automatic,
        reason: head.reason,
        can_undo: head.applied && !head.automatic,
        can_redo: !head.applied,
        // Only a device says when it was. What was saved as it was made has nothing to tell, also after
        // the zone here changed.
        made: (head.made)
            .filter(|made| made.at.is_some() && made.on != date)
            .map(|made| MadeOn::new(made.on, today)),
        // What the budget adds by itself is never sent. The main server adds its own (R33).
        queued: head.version >= Numbers::TEMPORARY.version && !head.automatic,
    }
}

pub fn store_area(area: Area) -> kanz_store::Area {
    match area {
        Area::Transactions => kanz_store::Area::Transactions,
        Area::Budget => kanz_store::Area::Budget,
        Area::Accounts => kanz_store::Area::Accounts,
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListChangesInput {
    /// Only changes to transactions, to the budget or to accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<Area>,
    /// Words of the sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Only changes made in this month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
    /// How many to answer with, 50 when left out and 500 at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// How many to skip, for the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
}

/// A month that changes can be listed of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChangeMonth {
    pub month: Month,
    /// "December", or "December 2025" of another year.
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChangeList {
    /// How many there are of every area.
    pub all: u32,
    pub transactions: u32,
    pub budget: u32,
    pub accounts: u32,
    /// Every month since the first change, newest first.
    pub months: Vec<ChangeMonth>,
    /// Newest first.
    pub changes: Vec<ChangeView>,
    /// The offset of the next page. Nothing on the last one.
    pub next: Option<u32>,
}

pub fn list_changes(input: ListChangesInput, reading: &Reading<'_>) -> Result<ChangeList, Problem> {
    let offset = input.offset.unwrap_or(0);
    let listing = Listing {
        area: input.area.map(store_area),
        text: input.text.unwrap_or_default(),
        between: input.month.map(|month| {
            let start = |month: Month| reading.clock.moment(month.first_day(), 0, 0);
            (start(month), start(month.next()))
        }),
        limit: input.limit.unwrap_or(50).min(500),
        offset,
    };
    let (heads, counts) =
        log::list(reading.sql, &mut held(reading.words), &listing).map_err(problem)?;
    let all = counts.transactions + counts.budget + counts.accounts;
    let of_area = match input.area {
        None => all,
        Some(Area::Transactions) => counts.transactions,
        Some(Area::Budget) => counts.budget,
        Some(Area::Accounts) => counts.accounts,
    };
    let shown = u32::try_from(heads.len()).unwrap_or(u32::MAX);
    let next = offset.saturating_add(shown);
    Ok(ChangeList {
        all,
        transactions: counts.transactions,
        budget: counts.budget,
        accounts: counts.accounts,
        months: months(reading)?,
        changes: heads
            .into_iter()
            .map(|head| view(head, reading.clock, reading.context.today))
            .collect(),
        next: (shown > 0 && next < of_area).then_some(next),
    })
}

fn months(reading: &Reading<'_>) -> Result<Vec<ChangeMonth>, Problem> {
    let Some(began) = log::began(reading.sql).map_err(problem)? else {
        return Ok(Vec::new());
    };
    let this = reading.context.this_month();
    let all = reading.clock.date(began).month().through(this);
    Ok(all
        .rev()
        .map(|month| ChangeMonth {
            month,
            title: if month.year() == this.year() {
                month_name(month).to_owned()
            } else {
                month_and_year(month)
            },
        })
        .collect())
}

/// A change's sentence in two, for a title and the words under it: "Moved 300.00" and "From Eating
/// out to Groceries." It is cut after its first amount, when something comes after that.
pub fn in_two(did: &str) -> (&str, Option<String>) {
    let is_amount = |word: &str| {
        let digits = word.trim_start_matches('\u{2212}');
        let decimals = digits.char_indices().rev().nth(2);
        digits.starts_with(|first: char| first.is_ascii_digit())
            && digits.ends_with(|last: char| last.is_ascii_digit())
            && decimals.is_some_and(|(_, mark)| mark == '.' || mark == ',')
    };
    let mut end = 0;
    for word in did.split(' ') {
        end += word.len();
        if is_amount(word) {
            break;
        }
        end += 1;
    }
    let Some(rest) = did.get(end..).map(str::trim_start) else {
        return (did, None);
    };
    let mut letters = rest.chars();
    match letters.next() {
        None => (did, None),
        Some(first) => {
            let first = first.to_uppercase();
            (&did[..end], Some(format!("{first}{}.", letters.as_str())))
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetChangeInput {
    /// Its number in History.
    pub change: Id,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChangeDetail {
    pub change: ChangeView,
    /// The start of its sentence: "Moved 300.00".
    pub title: String,
    /// The rest of it, and when: "From Eating out to Groceries. Today at 08:40."
    pub words: String,
    /// What it did to the figures when it was made.
    pub effect: Option<Effect>,
    /// "Ready to assign stayed at 1 250.00." Nothing when it changed.
    pub stayed: Option<String>,
    /// What it set on each record, 50 at most.
    pub details: Vec<Detail>,
    /// What undoing it does, or redoing it when it is undone, in a sentence.
    pub taking_back: String,
    /// The later changes that depend on it, newest first.
    pub depends: Vec<LaterChange>,
    /// What can be done about those.
    pub choices: Vec<ChoiceView>,
}

/// A way to undo a change that later ones depend on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChoiceView {
    pub choice: Choice,
    /// What it would do, in a sentence.
    pub would: String,
}

/// What to do with the later changes that depend on the one to undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// Undo them too.
    UndoLater,
    /// Keep them, and add a change that takes back the money this one moved.
    Balance,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UndoInput {
    /// Its number in History. The latest change when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<Id>,
    /// Only when later changes depend on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<Choice>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RedoInput {
    /// Its number in History. The last one undone when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<Id>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExplainInput {
    /// A category. Ready to assign when this and `account` are left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Named>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Named>,
    /// This month when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
}

/// One part of a figure. The parts add up to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    pub text: String,
    pub amount: Amount,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Explained {
    /// "Available in Groceries, December 2026".
    pub title: String,
    pub amount: Amount,
    pub parts: Vec<Part>,
    /// The transactions behind it in that month, newest first, 200 at most.
    pub transactions: Vec<TransactionView>,
    /// The changes that assigned money, newest first.
    pub changes: Vec<ChangeView>,
}

pub fn explain(input: ExplainInput, reading: &Reading<'_>) -> Result<Explained, Problem> {
    let context = &reading.context;
    let budget = context.budget;
    let month = input.month.unwrap_or_else(|| context.this_month());
    let title = month_and_year(month);
    let part = |text: &str, amount| Part {
        text: text.to_owned(),
        amount: context.amount(amount),
    };
    let ledger = SqlLedger(reading.sql);
    let views = |which| -> Result<Vec<TransactionView>, Problem> {
        let some = ledger.select(which)?.unwrap_or_default();
        Ok(some
            .iter()
            .map(|one| context.transaction_view(one))
            .collect())
    };
    if let Some(named) = &input.account {
        let account = account(budget, named)?;
        let months: Vec<_> = budget.account_months(account.id).collect();
        let before: kanz_core::Money = months
            .iter()
            .filter(|(at, _)| *at < month)
            .map(|(_, one)| one.total())
            .sum();
        let this = budget.account_month(account.id, month);
        let mut transactions = views(Which::InAccount(account.id))?;
        transactions.retain(|one| one.date.month() == month);
        return Ok(Explained {
            title: format!("Balance of {} at the end of {title}", account.name),
            amount: context.amount(before + this.total()),
            parts: vec![
                part("From the months before", before),
                part("Came in", this.money_in),
                part("Went out", this.total() - this.money_in),
            ],
            transactions,
            changes: Vec::new(),
        });
    }
    let place = match &input.category {
        Some(named) => kanz_ops::place(budget, named)?,
        None => Place::ReadyToAssign,
    };
    match place {
        Place::Category(category) => {
            let cell = budget.category_month(category.id, month);
            let assigned = kanz_core::Assignment::id(category.id, month);
            let changes = log::touching(reading.sql, Entity::Assignment, assigned, 0)
                .and_then(|changes| log::newest_first(reading.sql, changes))
                .map_err(problem)?;
            Ok(Explained {
                title: format!("Available in {}, {title}", category.name),
                amount: context.amount(cell.available),
                parts: vec![
                    part("Left from the month before", cell.carried),
                    part("Assigned", cell.assigned),
                    part("Activity", cell.activity),
                ],
                transactions: views(Which::InCategory(category.id, month))?,
                changes: changes
                    .into_iter()
                    .filter(|head| head.applied)
                    .map(|head| view(head, reading.clock, context.today))
                    .collect(),
            })
        }
        Place::ReadyToAssign => {
            let ready = budget.ready_to_assign(month);
            Ok(Explained {
                title: format!("Ready to assign, {title}"),
                amount: context.amount(ready.amount),
                parts: vec![
                    part("Left from the months before", ready.from_before),
                    part("Income", ready.income),
                    part("Assigned", -ready.assigned),
                    part("Overspent the month before", -ready.overspent_before),
                    part("Held for later months", -ready.held_for_later),
                ],
                transactions: views(Which::InCategory(kanz_core::READY_TO_ASSIGN, month))?,
                changes: Vec::new(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::in_two;

    #[test]
    fn a_sentence_is_cut_after_its_first_amount() {
        let cut = |did| {
            let (title, rest) = in_two(did);
            (title.to_owned(), rest.unwrap_or_default())
        };
        let two = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            cut("Moved 300.00 from Eating out to Groceries"),
            two("Moved 300.00", "From Eating out to Groceries.")
        );
        assert_eq!(
            cut("Added \u{2212}1\u{202f}200,50 at École in School"),
            two("Added \u{2212}1\u{202f}200,50", "At École in School.")
        );
        for whole in [
            "Reconciled Current account at 14\u{202f}320.00",
            "Funded 14 targets",
            "Started the budget",
            "",
        ] {
            assert_eq!(cut(whole), two(whole, ""));
        }
    }
}
