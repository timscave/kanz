//! Targets and goals, pinned categories and notes.

use kanz_core::{
    Category, CategoryTarget, Change, Id, LoanKind, Money, Month, Note, Record, TargetKind,
    TargetState, short_month_and_year,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Exact, Ids, define_write, exact_account, exact_amount, exact_category, exact_group, when_given,
};
use crate::{AmountInput, Context, Named, Plan, Problem, account, category, group};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetGoalInput {
    /// The category, by name or number. With `group`, the name of a new one.
    pub category: Named,
    /// Makes the category in this group, with the goal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Named>,
    /// The kind of target. When left out it is kept, or it is `by_date` when `by` is given and
    /// `monthly` when it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<TargetKind>,
    /// The amount to have by the date, or to assign every month. A loan needs none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<AmountInput>,
    /// The month it is due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Month>,
    /// Starts again every year after its month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yearly: Option<bool>,
    /// The loan it pays, for `pay_off` and `payment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loan: Option<Named>,
    /// Pauses it, or resumes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    /// Removes the target. The money stays in the category.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remove: bool,
}

define_write!(
    SET_GOAL = set_goal(SetGoalInput),
    Put "/categories/{category}/goal",
    Write,
    "Set a goal",
    "Adds, changes, pauses, resumes or removes the target of a category. A goal is a target with \
     an amount and a month. What is left out stays as it is. The monthly amount is worked out from \
     what is left and the months to go: do a dry run to see it before saving."
);

impl Exact for SetGoalInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        let group = when_given(self.group.as_ref(), exact_group, context)?;
        let category = match &group {
            // The name of a new one.
            Some(_) => self.category.clone(),
            None => exact_category(&self.category, context)?,
        };
        if self.remove {
            return Ok(Self {
                category,
                group,
                kind: None,
                amount: None,
                by: None,
                yearly: None,
                loan: None,
                paused: None,
                remove: true,
            });
        }
        let id = match category {
            Named::Id(id) => Some(id),
            Named::Name(_) => None,
        };
        let before = id.and_then(|id| context.budget.target(id));
        let kind = kind(&self, before);
        let (amount, loan) = if follows_loan(kind) {
            let loan = when_given(self.loan.as_ref(), exact_account, context)?;
            let kept = before.filter(|one| one.kind == kind && one.loan.is_some());
            let found = id
                .filter(|_| kept.is_none())
                .and_then(|id| paid_from(id, context));
            (None, loan.or(found.map(Named::from)))
        } else {
            let amount = when_given(self.amount.as_ref(), exact_amount, context)?;
            (amount, None)
        };
        Ok(Self {
            category,
            group,
            amount,
            loan,
            ..self
        })
    }
}

/// The loan that takes its payments from a category.
fn paid_from(category: Id, context: &Context<'_>) -> Option<Id> {
    let mut loans = context.budget.loans();
    let loan = loans.find(|loan| loan.category == Some(category));
    loan.map(|loan| loan.account)
}

fn set_goal(input: SetGoalInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let budget = context.budget;
    let month = context.this_month();
    let mut changes = Vec::new();
    let category = match (&input.group, &input.category) {
        (Some(_), Named::Name(name)) if name.trim().is_empty() => {
            return Err(Problem::invalid("Give the goal a name."));
        }
        (Some(within), Named::Name(name)) => {
            let group = group(budget, within)?;
            let new = super::setup::new_category(context, group, name, &mut Ids::new(context))?;
            changes.push(Change::new(new.clone()));
            new
        }
        (Some(_), Named::Id(_)) => {
            return Err(Problem::invalid(
                "Give the new category a name, not a number.",
            ));
        }
        (None, named) => category(budget, named)?.clone(),
    };
    let before = budget.target(category.id).cloned();
    let name = &category.name;

    if input.remove {
        if input.group.is_some() {
            return Err(Problem::invalid("A new category has no target to remove."));
        }
        let Some(before) = before else {
            return Err(Problem::nothing_to_do(format!("{name} has no target.")));
        };
        let what = noun(&before);
        changes.push(Change::remove(before));
        let mut plan = Plan::budget(month, format!("Removed the {name} {what}"), changes);
        plan.record = Some(category.id);
        return Ok(plan);
    }

    let after = target(&input, before.as_ref(), &category, context)?;
    if before.as_ref() == Some(&after) {
        return Err(Problem::nothing_to_do("Nothing changes."));
    }
    let did = sentence(before.as_ref(), &after, name, context);
    let notes = asks(before.as_ref(), &after, context);
    changes.push(match before {
        Some(before) => Change::replace(before, after),
        None => Change::new(after),
    });
    let mut plan = Plan::budget(month, did, changes);
    plan.record = Some(category.id);
    plan.notes.extend(notes);
    Ok(plan)
}

/// What a target with an end will ask for each month, against what it asks for now.
fn asks(
    before: Option<&CategoryTarget>,
    after: &CategoryTarget,
    context: &Context<'_>,
) -> Option<String> {
    let month = context.this_month();
    let status = context.budget.status_of(after, month)?;
    let due = status.due?;
    if status.state == TargetState::Paused {
        return Some("It asks for nothing until you resume it.".to_owned());
    }
    if status.state == TargetState::Reached {
        return Some("All of it is there already.".to_owned());
    }
    let monthly = context.text(status.monthly);
    if due <= month {
        return Some(format!("{monthly} this month."));
    }
    let was = before
        .and_then(|before| context.budget.status_of(before, month))
        .filter(|was| was.due.is_some() && was.state != TargetState::Paused);
    Some(match was {
        Some(was) if was.monthly == status.monthly => format!("{monthly} a month, as now."),
        Some(was) => format!(
            "{monthly} a month instead of {}.",
            context.text(was.monthly)
        ),
        None => format!(
            "{monthly} a month from now to {}.",
            short_month_and_year(due)
        ),
    })
}

/// The kind of target it will be.
fn kind(input: &SetGoalInput, before: Option<&CategoryTarget>) -> TargetKind {
    match (input.kind, before) {
        (Some(kind), _) => kind,
        // A date turns a monthly target into a goal; a loan that is paid off keeps its kind.
        (None, Some(before)) if input.by.is_none() || before.kind == TargetKind::PayOff => {
            before.kind
        }
        (None, _) if input.by.is_some() => TargetKind::ByDate,
        (None, _) => TargetKind::Monthly,
    }
}

/// Whether the loan says how much it asks for.
fn follows_loan(kind: TargetKind) -> bool {
    matches!(kind, TargetKind::PayOff | TargetKind::Payment)
}

/// The target as it will be: what is given, over what there is.
fn target(
    input: &SetGoalInput,
    before: Option<&CategoryTarget>,
    category: &Category,
    context: &Context<'_>,
) -> Result<CategoryTarget, Problem> {
    let kind = kind(input, before);
    let follows_loan = follows_loan(kind);
    let dated = matches!(kind, TargetKind::ByDate | TargetKind::PayOff);
    let kept = before.filter(|before| before.kind == kind);

    let amount = match (&input.amount, kept.or(before).filter(|_| !follows_loan)) {
        _ if follows_loan => Money::ZERO,
        (Some(amount), _) => {
            let amount = amount.read(context.format())?;
            if !amount.is_positive() {
                return Err(Problem::invalid("Enter the amount you want to reach."));
            }
            amount
        }
        (None, Some(before)) if before.amount.is_positive() => before.amount,
        (None, _) => return Err(Problem::invalid("Enter the amount you want to reach.")),
    };
    let by = match (input.by, kept.and_then(|kept| kept.by)) {
        _ if !dated => None,
        (Some(by), _) if by < context.this_month() => {
            return Err(
                Problem::invalid(format!("{} has passed.", short_month_and_year(by)))
                    .next("Choose this month or a later one."),
            );
        }
        (Some(by), _) | (None, Some(by)) => Some(by),
        (None, None) => return Err(Problem::invalid("Choose the month it is due.")),
    };
    let loan = if follows_loan {
        let loan = match (&input.loan, kept.and_then(|kept| kept.loan)) {
            (Some(named), _) => Some(account(context.budget, named)?.id),
            (None, kept) => kept,
        };
        let found = loan.and_then(|loan| context.budget.loan(loan));
        let Some(found) = found.filter(|loan| loan.kind != LoanKind::Lent) else {
            return Err(Problem::invalid("Name the loan it pays."));
        };
        Some(found.account)
    } else {
        None
    };
    Ok(CategoryTarget {
        category: category.id,
        kind,
        amount,
        by,
        yearly: kind == TargetKind::ByDate
            && input
                .yearly
                .or(kept.map(|kept| kept.yearly))
                .unwrap_or(false),
        loan,
        paused: input
            .paused
            .or(before.map(|before| before.paused))
            .unwrap_or(false),
        since: before.map_or(context.this_month(), |before| before.since),
    })
}

fn noun(target: &CategoryTarget) -> &'static str {
    if target.kind == TargetKind::ByDate {
        "goal"
    } else {
        "target"
    }
}

fn sentence(
    before: Option<&CategoryTarget>,
    after: &CategoryTarget,
    name: &str,
    context: &Context<'_>,
) -> String {
    let what = noun(after);
    let amount = context.text(after.amount);
    let by = after.by.map(short_month_and_year).unwrap_or_default();
    let loan = after.loan.and_then(|loan| context.budget.account(loan));
    let loan = loan.map_or("", |account| &account.name);
    let value = match after.kind {
        TargetKind::ByDate if after.yearly => format!("{amount} a year, due {by}"),
        TargetKind::ByDate => format!("{amount} by {by}"),
        TargetKind::Monthly => format!("{amount} every month"),
        TargetKind::Refill => format!("refill to {amount} every month"),
        TargetKind::PayOff => format!("pay off {loan} by {by}"),
        TargetKind::Payment => format!("the payment of {loan}"),
    };
    match before {
        None => format!("Added the {what} {name}: {value}"),
        Some(before) => {
            let only_pause = CategoryTarget {
                paused: after.paused,
                ..before.clone()
            } == *after;
            match (only_pause, after.paused) {
                (true, true) => format!("Paused the {name} {what}"),
                (true, false) => format!("Resumed the {name} {what}"),
                (false, _) => format!("Changed the {name} {what} to {value}"),
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinCategoryInput {
    pub category: Named,
    /// False takes it off Home.
    #[serde(default = "yes")]
    pub pinned: bool,
}

fn yes() -> bool {
    true
}

define_write!(
    PIN_CATEGORY = pin_category(PinCategoryInput),
    Put "/categories/{category}/pin",
    Write,
    "Pin to Home",
    "Shows a category on Home, or takes it off."
);

impl Exact for PinCategoryInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        Ok(Self {
            category: exact_category(&self.category, context)?,
            ..self
        })
    }
}

fn pin_category(input: PinCategoryInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let before = category(context.budget, &input.category)?.clone();
    if before.pinned.is_some() == input.pinned {
        return Err(Problem::nothing_to_do(if input.pinned {
            format!("{} is on Home already.", before.name)
        } else {
            format!("{} is not on Home.", before.name)
        }));
    }
    let last = context
        .budget
        .categories()
        .iter()
        .filter_map(|one| one.pinned)
        .max();
    let after = Category {
        pinned: input.pinned.then(|| last.map_or(0, |last| last + 1)),
        ..before.clone()
    };
    let did = if input.pinned {
        format!("Pinned {} to Home", before.name)
    } else {
        format!("Took {} off Home", before.name)
    };
    let record = Some(before.id());
    let mut plan = Plan::budget(
        context.this_month(),
        did,
        vec![Change::replace(before, after)],
    );
    plan.record = record;
    Ok(plan)
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetNoteInput {
    /// The category the note is about. A month when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Named>,
    /// The month the note is about. This month when both are left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
    /// The whole note. An empty text removes it.
    pub text: String,
}

define_write!(
    SET_NOTE = set_note(SetNoteInput),
    Put "/note",
    Write,
    "Write a note",
    "Writes the note of a category or of a month, in place of the one there is.",
    not at App: "No screen has notes yet."
);

impl Exact for SetNoteInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        Ok(Self {
            category: when_given(self.category.as_ref(), exact_category, context)?,
            ..self
        })
    }
}

fn set_note(input: SetNoteInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let text = input.text.trim().to_owned();
    let this_month = context.this_month();
    let verb = if text.is_empty() { "Removed" } else { "Wrote" };
    let (change, did) = if let Some(named) = &input.category {
        if input.month.is_some() {
            return Err(Problem::invalid(
                "A note is about a category or about a month.",
            ));
        }
        let before = category(context.budget, named)?.clone();
        let did = format!("{verb} the note of {}", before.name);
        (
            Change::replace(
                before.clone(),
                Category {
                    note: text,
                    ..before
                },
            ),
            did,
        )
    } else {
        let month = input.month.unwrap_or(this_month);
        let before = context.budget.note(month).cloned();
        let after = (!text.is_empty()).then_some(Note { month, text });
        let did = format!("{verb} the note of {}", kanz_core::month_and_year(month));
        (Note::change(kanz_core::Delta { before, after }), did)
    };
    if change.changes_nothing() {
        return Err(Problem::nothing_to_do("The note says that already."));
    }
    Ok(Plan::budget(
        input.month.unwrap_or(this_month),
        did,
        vec![change],
    ))
}
