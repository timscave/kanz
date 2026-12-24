//! Goals and loans.

use kanz_core::{
    Id, Loan, LoanKind, Money, Month, NeverPaidOff, Schedule, TargetKind, percent,
    short_month_and_year,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::define_read;
use crate::views::{CategoryView, Reference, TransactionView};
use crate::{Amount, AmountInput, Code, Context, Named, Nothing, Problem, Which, account};

/// A loan in a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoanSummary {
    pub account: Reference,
    pub kind: LoanKind,
    /// Who it is with.
    pub who: String,
    /// What is still owed, by you or to you.
    pub owed: Amount,
    /// What a month asks for: its payment, or what its target works out.
    pub monthly: Amount,
    pub more_needed: Amount,
    /// The month it ends, by its payment or its target.
    pub ends: Option<Month>,
    pub ends_text: Option<String>,
    pub category: Option<Reference>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Goals {
    /// What all goals have together.
    pub saved: Amount,
    /// What they want together.
    pub wanted: Amount,
    /// What is owed on loans.
    pub owed: Amount,
    /// What goals and loans ask for each month.
    pub monthly: Amount,
    /// What they still need this month.
    pub more_needed: Amount,
    /// How many need more this month.
    pub behind: u32,
    /// The soonest due first.
    pub goals: Vec<CategoryView>,
    pub paying_off: Vec<LoanSummary>,
    pub owed_to_you: Vec<LoanSummary>,
}

define_read!(
    LIST_GOALS = list_goals(Nothing) -> Goals,
    "/goals",
    "Goals",
    "Every goal with what is saved, what it asks for each month and when it is due, then the loans \
     being paid off and the money lent."
);

fn list_goals(_: Nothing, context: &Context<'_>) -> Result<Goals, Problem> {
    let budget = context.budget;
    let month = context.this_month();
    let mut goals: Vec<_> = budget
        .categories()
        .into_iter()
        .filter(|one| {
            budget
                .target(one.id)
                .is_some_and(|t| t.kind == TargetKind::ByDate)
        })
        .map(|one| context.category_view(one, month))
        .filter(|view| !view.hidden)
        .collect();
    goals.sort_by_key(|view| view.target.as_ref().and_then(|target| target.due));
    let mut paying_off = Vec::new();
    let mut owed_to_you = Vec::new();
    for account in budget.accounts() {
        let Some(loan) = budget.loan(account.id).filter(|_| !account.closed) else {
            continue;
        };
        let summary = summary(loan, context);
        if loan.kind == LoanKind::Lent {
            &mut owed_to_you
        } else {
            &mut paying_off
        }
        .push(summary);
    }
    let sum = |amounts: &mut dyn Iterator<Item = Money>| context.amount(amounts.sum());
    let active = || {
        goals
            .iter()
            .filter_map(|view| view.target.as_ref())
            .filter(|target| target.state != kanz_core::TargetState::Paused)
    };
    let behind = active()
        .filter(|target| target.more_needed.milli > 0)
        .count()
        + paying_off
            .iter()
            .filter(|loan: &&LoanSummary| loan.more_needed.milli > 0)
            .count();
    Ok(Goals {
        saved: sum(&mut goals.iter().map(|view| view.available.money().or_zero())),
        wanted: sum(&mut goals
            .iter()
            .filter_map(|view| view.target.as_ref())
            .map(|t| t.amount.money())),
        owed: sum(&mut paying_off.iter().map(|loan| loan.owed.money())),
        monthly: sum(&mut active()
            .map(|target| target.monthly.money())
            .chain(paying_off.iter().map(|loan| loan.monthly.money()))),
        more_needed: sum(&mut active()
            .map(|target| target.more_needed.money())
            .chain(paying_off.iter().map(|loan| loan.more_needed.money()))),
        behind: u32::try_from(behind).unwrap_or(u32::MAX),
        goals,
        paying_off,
        owed_to_you,
    })
}

/// What is owed, above zero whoever owes it.
fn owed(loan: &Loan, context: &Context<'_>) -> Money {
    let balance = context.budget.balance(loan.account).working;
    if loan.kind == LoanKind::Lent {
        balance
    } else {
        -balance
    }
    .or_zero()
}

fn summary(loan: &Loan, context: &Context<'_>) -> LoanSummary {
    let budget = context.budget;
    let month = context.this_month();
    let category = loan.category.and_then(|id| budget.category(id));
    let status = category
        .filter(|one| {
            budget
                .target(one.id)
                .is_some_and(|t| t.loan == Some(loan.account))
        })
        .and_then(|one| budget.target_status(one.id, month));
    let owed = owed(loan, context);
    let ends = schedule(loan, loan.payment, context)
        .ok()
        .and_then(|plan| plan.paid_off())
        .or(status.and_then(|status| status.due))
        .filter(|_| owed.is_positive());
    let name = budget
        .account(loan.account)
        .map_or("", |account| &account.name);
    LoanSummary {
        account: Reference::new(loan.account, name),
        kind: loan.kind,
        who: loan.who.clone(),
        owed: context.amount(owed),
        monthly: context.amount(status.map_or(loan.payment, |status| status.monthly)),
        more_needed: context.amount(status.map_or(Money::ZERO, |status| status.more_needed)),
        ends,
        ends_text: ends.map(short_month_and_year),
        category: category.map(|one| Reference::new(one.id, &one.name)),
    }
}

/// Whether there was a payment this month. What a friend pays back goes out of the loan's account.
fn paid_this_month(loan: &Loan, context: &Context<'_>) -> bool {
    let through = context
        .budget
        .account_month(loan.account, context.this_month());
    if loan.kind == LoanKind::Lent {
        through.money_out.is_negative()
    } else {
        through.money_in.is_positive()
    }
}

/// The payments still to make when `payment` is paid every month.
///
/// A loan with interest goes on this month when its payment is not made yet, and its interest of
/// this month is on it already. One without starts the month after.
fn schedule(loan: &Loan, payment: Money, context: &Context<'_>) -> Result<Schedule, NeverPaidOff> {
    let month = context.this_month();
    let now = loan.kind == LoanKind::Interest && !paid_this_month(loan, context);
    let first = if now { month } else { month.next() };
    Schedule::new(owed(loan, context), loan.rate, payment, first, now)
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetLoanInput {
    /// The loan, by the name or number of its account.
    pub loan: Named,
    /// What if this much more was paid each month?
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<AmountInput>,
    /// What if this was paid each month?
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payment: Option<AmountInput>,
}

/// What is owed at the end of a month.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoanPoint {
    pub month: Month,
    pub owed: Amount,
}

/// How a loan ends with the same payment every month.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoanPlan {
    pub payment: Amount,
    /// How many payments are left.
    pub payments: u32,
    pub paid_off: Option<Month>,
    pub paid_off_text: Option<String>,
    /// The interest still to pay.
    pub interest: Amount,
    /// What is owed after each payment.
    pub points: Vec<LoanPoint>,
    /// In words, when this payment never ends the loan.
    pub never: Option<String>,
}

/// A plan with another payment, against the one there is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WhatIf {
    pub plan: LoanPlan,
    /// How many months sooner it ends.
    pub months_sooner: Option<i32>,
    pub less_interest: Option<Amount>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoanView {
    pub loan: LoanSummary,
    pub original: Amount,
    pub paid: Amount,
    /// "6.5%".
    pub rate_text: Option<String>,
    /// In basis points: 650 is 6.5%.
    pub rate: u32,
    pub payment: Amount,
    pub payment_day: Option<u8>,
    /// The category its payments come out of, this month.
    pub category: Option<CategoryView>,
    /// The payment of this month is recorded.
    pub paid_this_month: bool,
    /// With the payment that is set. Nothing without one.
    pub plan: Option<LoanPlan>,
    pub what_if: Option<WhatIf>,
    /// What was owed at the end of each month until now.
    pub history: Vec<LoanPoint>,
    /// Payments and interest, newest first. Left out where they are not at hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transactions: Option<Vec<TransactionView>>,
}

define_read!(
    GET_LOAN = get_loan(GetLoanInput) -> LoanView,
    "/loans/{loan}",
    "One loan",
    "A loan with its terms, its balance month by month and its payoff plan: the last payment, the \
     payments left and the interest still to pay. `extra` or `payment` shows what another payment \
     would change, and changes nothing."
);

fn get_loan(input: GetLoanInput, context: &Context<'_>) -> Result<LoanView, Problem> {
    let budget = context.budget;
    let month = context.this_month();
    let account = account(budget, &input.loan)?;
    let loan = budget.loan(account.id).ok_or_else(|| {
        Problem::new(
            Code::InvalidInput,
            format!("{} is not a loan.", account.name),
        )
    })?;
    let owed = owed(loan, context);
    let plan = loan
        .payment
        .is_positive()
        .then(|| schedule(loan, loan.payment, context));
    let other = match (&input.extra, &input.payment) {
        (Some(extra), _) => Some(loan.payment + extra.above_zero(context.format())?),
        (None, Some(payment)) => Some(payment.above_zero(context.format())?),
        (None, None) => None,
    };
    let what_if = other.map(|payment| {
        let other = schedule(loan, payment, context);
        let saves = match (&other, &plan) {
            (Ok(other), Some(Ok(plan))) => Some(other.saves(plan)),
            _ => None,
        };
        WhatIf {
            plan: plan_view(payment, &other, context),
            months_sooner: saves.map(|(sooner, _)| sooner),
            less_interest: saves.map(|(_, less)| context.amount(less)),
        }
    });
    let mut balance = Money::ZERO;
    let months: std::collections::BTreeMap<_, _> = budget.account_months(account.id).collect();
    let first = months.keys().next().copied();
    let history = first
        .filter(|&first| first <= month)
        .into_iter()
        .flat_map(|first| first.through(month))
        .map(|at| {
            balance += months.get(&at).map_or(Money::ZERO, |change| change.total());
            let owed = if loan.kind == LoanKind::Lent {
                balance
            } else {
                -balance
            };
            LoanPoint {
                month: at,
                owed: context.amount(owed),
            }
        })
        .collect();
    let transactions = context
        .ledger
        .select(Which::InAccount(account.id))?
        .map(|some| {
            some.iter()
                .map(|one| context.transaction_view(one))
                .collect()
        });
    Ok(LoanView {
        original: context.amount(loan.original),
        paid: context.amount((loan.original - owed).or_zero()),
        rate_text: (loan.rate > 0).then(|| percent(i64::from(loan.rate))),
        rate: loan.rate,
        payment: context.amount(loan.payment),
        payment_day: loan.payment_day,
        category: loan
            .category
            .and_then(|id: Id| budget.category(id))
            .map(|one| context.category_view(one, month)),
        paid_this_month: paid_this_month(loan, context),
        plan: plan.map(|plan| plan_view(loan.payment, &plan, context)),
        what_if,
        history,
        transactions,
        loan: summary(loan, context),
    })
}

fn plan_view(
    payment: Money,
    schedule: &Result<Schedule, NeverPaidOff>,
    context: &Context<'_>,
) -> LoanPlan {
    let paid = context.amount(payment);
    let never = schedule.as_ref().err().map(|never| match never {
        NeverPaidOff::PaymentTooSmall => {
            format!("{} a month does not cover the interest.", paid.text)
        }
        NeverPaidOff::TooLong => {
            format!(
                "At {} a month it takes more than a hundred years.",
                paid.text
            )
        }
    });
    let empty = Schedule {
        instalments: Vec::new(),
        interest: Money::ZERO,
    };
    let schedule = schedule.as_ref().unwrap_or(&empty);
    LoanPlan {
        payment: paid,
        payments: u32::try_from(schedule.instalments.len()).unwrap_or(u32::MAX),
        paid_off: schedule.paid_off(),
        paid_off_text: schedule.paid_off().map(short_month_and_year),
        interest: context.amount(schedule.interest),
        points: schedule
            .instalments
            .iter()
            .map(|one| LoanPoint {
                month: one.month,
                owed: context.amount(one.owed),
            })
            .collect(),
        never,
    }
}
