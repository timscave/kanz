//! Giving money a job, and changing its mind.

use kanz_core::{Id, Money, Month, fund};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Exact, Moves, count, define_write, exact_amount, exact_category, exact_place, in_month,
    when_given,
};
use crate::{AmountInput, Context, Named, Place, Plan, Problem, category, place};

/// Assigning a month in one go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Like {
    /// What was assigned the month before.
    LastMonth,
    /// Nothing: what was assigned goes back to Ready to assign.
    Nothing,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssignInput {
    /// The category, by name or number. Leave it out only with `like`, for the whole month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Named>,
    /// The amount to have assigned in the month, in place of what is assigned now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<AmountInput>,
    /// An amount to add to what is assigned now. Below zero, it takes away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<AmountInput>,
    /// Copies last month's amounts, or clears them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<Like>,
    /// This month when left out. A later month sets money aside ahead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
}

define_write!(
    ASSIGN = assign(AssignInput),
    Post "/assign",
    Write,
    "Assign",
    "Gives money from Ready to assign to a category. `amount` sets what is assigned in the month, \
     `add` adds to it. Give one of them. `like` copies last month's amounts or clears them, for \
     one category or for the whole month."
);

impl Exact for AssignInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        Ok(Self {
            category: when_given(self.category.as_ref(), exact_category, context)?,
            amount: when_given(self.amount.as_ref(), exact_amount, context)?,
            add: when_given(self.add.as_ref(), exact_amount, context)?,
            ..self
        })
    }
}

fn assign(input: AssignInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let budget = context.budget;
    let month = input.month.unwrap_or_else(|| context.this_month());
    let format = context.format();
    let given = [
        input.amount.is_some(),
        input.add.is_some(),
        input.like.is_some(),
    ]
    .map(usize::from);
    if given.iter().sum::<usize>() != 1 {
        return Err(Problem::invalid("Give one of `amount`, `add` or `like`."));
    }
    let assigned =
        |id: Id, month: Month| budget.kept(id, month).map_or(Money::ZERO, |c| c.assigned);

    let Some(named) = &input.category else {
        let Some(like) = input.like else {
            return Err(Problem::invalid("Name the category."));
        };
        let changes: Vec<_> = budget
            .categories()
            .iter()
            .filter(|category| !category.hidden || !assigned(category.id, month).is_zero())
            .filter_map(|category| {
                let goal = match like {
                    Like::LastMonth => assigned(category.id, month.previous()),
                    Like::Nothing => Money::ZERO,
                };
                budget.assignment(category.id, month, goal)
            })
            .collect();
        if changes.is_empty() {
            return Err(Problem::nothing_to_do(match like {
                Like::LastMonth => "It has last month's amounts already.",
                Like::Nothing => "Nothing is assigned.",
            }));
        }
        let categories = count(changes.len(), "category", "categories");
        let when = in_month(context, month);
        let did = match like {
            Like::LastMonth => format!("Assigned last month's amounts to {categories}{when}"),
            Like::Nothing => format!("Took back what was assigned to {categories}{when}"),
        };
        return Ok(Plan::budget(month, did, changes));
    };

    let category = category(budget, named)?;
    let now = assigned(category.id, month);
    let (goal, added) = match (&input.amount, &input.add, input.like) {
        (Some(amount), _, _) => (amount.read(format)?, None),
        (_, Some(add), _) => {
            let add = add.read(format)?;
            if add.is_zero() {
                return Err(Problem::invalid("Enter an amount above zero."));
            }
            (now + add, Some(add))
        }
        (_, _, Some(Like::LastMonth)) => (assigned(category.id, month.previous()), None),
        _ => (Money::ZERO, None),
    };
    let Some(change) = budget.assignment(category.id, month, goal) else {
        return Err(Problem::nothing_to_do(format!(
            "{} is assigned to {} already.",
            context.text(goal),
            category.name
        )));
    };
    let when = in_month(context, month);
    let name = &category.name;
    let did = match added {
        Some(add) if add.is_negative() => {
            format!("Took {} back from {name}{when}", context.text(-add))
        }
        Some(add) => format!("Assigned {} to {name}{when}", context.text(add)),
        None if now.is_zero() => format!("Assigned {} to {name}{when}", context.text(goal)),
        None => format!(
            "Changed what is assigned to {name} to {}{when}",
            context.text(goal)
        ),
    };
    Ok(Plan::budget(month, did, vec![change]))
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveMoneyInput {
    /// The category that gives, or "Ready to assign".
    pub from: Named,
    /// The category that gets it, or "Ready to assign".
    pub to: Named,
    pub amount: AmountInput,
    /// This month when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
}

define_write!(
    MOVE_MONEY = move_money(MoveMoneyInput),
    Post "/move-money",
    Write,
    "Move money",
    "Moves available money between two categories, or between a category and Ready to assign. One \
     that gives more than it has is overspent until it is covered, and the notes say so."
);

impl Exact for MoveMoneyInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        Ok(Self {
            from: exact_place(&self.from, context)?,
            to: exact_place(&self.to, context)?,
            amount: exact_amount(&self.amount, context)?,
            ..self
        })
    }
}

fn move_money(input: MoveMoneyInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let budget = context.budget;
    let month = input.month.unwrap_or_else(|| context.this_month());
    let (from, to) = (place(budget, &input.from)?, place(budget, &input.to)?);
    let amount = input.amount.above_zero(context.format())?;
    if from.id() == to.id() {
        return Err(Problem::invalid("Choose two different places."));
    }
    let mut notes = Vec::new();
    if let Place::Category(category) = from {
        let left = budget.category_month(category.id, month).available - amount;
        if left.is_negative() {
            notes.push(format!(
                "{} is left at {}.",
                category.name,
                context.text(left)
            ));
        }
    }
    let mut moves = Moves::new(context, month);
    if let Place::Category(category) = from {
        moves.add(category.id, -amount);
    }
    if let Place::Category(category) = to {
        moves.add(category.id, amount);
    }
    let did = format!(
        "Moved {} from {} to {}{}",
        context.text(amount),
        from.name(),
        to.name(),
        in_month(context, month)
    );
    Ok(Plan {
        notes,
        ..Plan::budget(month, did, moves.changes())
    })
}

/// Refuses to take more from a category than it has.
fn gives(
    context: &Context<'_>,
    from: &Place<'_>,
    amount: Money,
    month: Month,
) -> Result<(), Problem> {
    let Place::Category(category) = from else {
        return Ok(());
    };
    let has = context
        .budget
        .category_month(category.id, month)
        .available
        .or_zero();
    if amount <= has {
        return Ok(());
    }
    let has = context.text(has);
    Err(Problem::refused(format!("{} has {has}.", category.name))
        .next(format!("Enter {has} or less, or choose another category.")))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FundTargetsInput {
    /// This month when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
    /// Only these categories. Every underfunded one when left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<Named>,
}

define_write!(
    FUND_TARGETS = fund_targets(FundTargetsInput),
    Post "/months/{month}/fund-targets",
    Write,
    "Fund targets",
    "Gives underfunded categories what their targets still need this month, in the order of the \
     budget, until Ready to assign runs out. Overspent categories are left out: cover them first."
);

impl Exact for FundTargetsInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        let categories = self.categories.iter();
        let categories = categories.map(|named| exact_category(named, context));
        Ok(Self {
            categories: categories.collect::<Result<_, _>>()?,
            ..self
        })
    }
}

fn fund_targets(input: FundTargetsInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let budget = context.budget;
    let month = input.month.unwrap_or_else(|| context.this_month());
    let categories = if input.categories.is_empty() {
        // One that is put away asks for nothing, unless it is named.
        let mut shown = budget.categories();
        shown.retain(|category| !budget.is_hidden(category));
        shown
    } else {
        let mut named = Vec::new();
        for name in &input.categories {
            named.push(category(budget, name)?);
        }
        named
    };
    let needs: Vec<_> = categories
        .iter()
        .filter_map(|category| {
            let status = budget.target_status(category.id, month)?;
            let need = status.to_fund(budget.category_month(category.id, month));
            need.is_positive().then_some((*category, need))
        })
        .collect();
    if needs.is_empty() {
        return Err(Problem::nothing_to_do("No target needs more this month."));
    }
    let ready = budget.ready_to_assign(month).amount;
    if !ready.is_positive() {
        return Err(Problem::refused("There is nothing ready to assign.")
            .first("Move money from another category, or add income first."));
    }
    let funded = fund(needs.iter().copied(), ready);
    let mut moves = Moves::new(context, month);
    for (category, amount) in &funded {
        moves.add(category.id, *amount);
    }
    let total = context.text(funded.iter().map(|&(_, amount)| amount).sum());
    let when = in_month(context, month);
    let did = match funded.as_slice() {
        [(only, _)] => format!("Funded {} with {total}{when}", only.name),
        several => format!("Funded {} targets with {total}{when}", several.len()),
    };
    let mut plan = Plan::budget(month, did, moves.changes());
    let wanted: Money = needs.iter().map(|&(_, need)| need).sum();
    let left = wanted - funded.iter().map(|&(_, amount)| amount).sum();
    if left.is_positive() {
        plan.notes.push(format!(
            "Ready to assign ran out. {} more is needed.",
            context.text(left)
        ));
    }
    Ok(plan)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CoverOverspendingInput {
    /// The overspent category. Every overspent one when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Named>,
    /// The category that pays. Ready to assign when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Named>,
    /// This month when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Month>,
}

define_write!(
    COVER_OVERSPENDING = cover_overspending(CoverOverspendingInput),
    Post "/months/{month}/cover-overspending",
    Write,
    "Cover overspending",
    "Brings overspent categories back to zero with money from another category or from Ready to \
     assign. What is left overspent comes out of next month's Ready to assign."
);

impl Exact for CoverOverspendingInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        Ok(Self {
            category: when_given(self.category.as_ref(), exact_category, context)?,
            from: when_given(self.from.as_ref(), exact_place, context)?,
            ..self
        })
    }
}

fn cover_overspending(
    input: CoverOverspendingInput,
    context: &Context<'_>,
) -> Result<Plan, Problem> {
    let budget = context.budget;
    let month = input.month.unwrap_or_else(|| context.this_month());
    let from = match &input.from {
        Some(from) => place(budget, from)?,
        None => Place::ReadyToAssign,
    };
    let overspent = |id: Id| budget.category_month(id, month).overspent();
    let named = match &input.category {
        Some(name) => {
            let one = category(budget, name)?;
            if overspent(one.id).is_zero() {
                return Err(Problem::nothing_to_do(format!(
                    "{} is not overspent.",
                    one.name
                )));
            }
            vec![one]
        }
        None => budget
            .categories()
            .into_iter()
            .filter(|category| !overspent(category.id).is_zero())
            .collect(),
    };
    if named.is_empty() {
        return Err(Problem::nothing_to_do("No category is overspent."));
    }
    let total: Money = named.iter().map(|category| overspent(category.id)).sum();
    let mut moves = Moves::new(context, month);
    match from {
        Place::Category(from) => {
            gives(context, &Place::Category(from), total, month)?;
            moves.add(from.id, -total);
        }
        Place::ReadyToAssign => {
            let ready = budget.ready_to_assign(month).amount;
            if total > ready {
                return Err(Problem::refused(format!(
                    "Ready to assign has {}, and {} is overspent.",
                    context.text(ready),
                    context.text(total)
                ))
                .next("Cover it from a category that has money available."));
            }
        }
    }
    for category in &named {
        moves.add(category.id, overspent(category.id));
    }
    let what = match named.as_slice() {
        [only] => only.name.clone(),
        several => count(several.len(), "category", "categories"),
    };
    let did = format!(
        "Covered {what} with {} from {}{}",
        context.text(total),
        from.name(),
        in_month(context, month)
    );
    Ok(Plan::budget(month, did, moves.changes()))
}
