//! Matching an account to its real balance, and paying loans.

use kanz_core::{
    Account, AccountKind, Change, Counts, Date, Id, Line, Loan, LoanKind, Money, Month,
    Transaction, TransactionKind, monthly_interest,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::transactions::{Pair, one_line};
use super::{Exact, Ids, define_write, exact_account, exact_amount, exact_category, when_given};
use crate::reads::{ending, schedule};
use crate::{AmountInput, Area, Code, Context, Named, Plan, Problem, Which, account, category};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReconcileInput {
    pub account: Named,
    /// What is really in the account.
    pub balance: AmountInput,
    /// Adds what is missing or too much as an adjustment, when the balance differs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adjust: bool,
}

define_write!(
    RECONCILE = reconcile(ReconcileInput),
    Post "/accounts/{account}/reconcile",
    Write,
    "Reconcile an account",
    "Compares what is really in an account with its balance. When they match, the day is kept. When \
     they differ it says by how much and changes nothing, unless `adjust` is set: then the \
     difference is added as an adjustment, to or from Ready to assign."
);

impl Exact for ReconcileInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        Ok(Self {
            account: exact_account(&self.account, context)?,
            balance: exact_amount(&self.balance, context)?,
            ..self
        })
    }
}

fn reconcile(input: ReconcileInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let account = account(context.budget, &input.account)?;
    let real = input.balance.read(context.format())?;
    let since = interest_since(account, context)?;
    let has = context.budget.balance(account.id) - since;
    let difference = real - has;
    if !difference.is_zero() && !input.adjust {
        return Err(Problem::new(
            Code::Differs,
            format!(
                "It differs by {}. You have {}, and the budget has {}{}.",
                context.text(difference.abs()),
                context.text(real),
                context.text(has),
                if since.is_zero() {
                    ""
                } else {
                    " without the interest added since"
                }
            ),
        )
        .next("Find the missing or wrong transaction and check again, or add an adjustment.")
        .first("Find the missing or wrong transaction first."));
    }
    let mut changes = Vec::new();
    let mut notes = Vec::new();
    if !difference.is_zero() {
        changes.push(Change::new(Transaction {
            id: context.next_id,
            date: context.today,
            account: account.id,
            title: String::new(),
            amount: difference,
            kind: TransactionKind::Adjustment,
            transfer: None,
            deleted: None,
            lines: if account.on_budget {
                vec![Line {
                    category: Counts::ReadyToAssign,
                    amount: difference,
                    memo: String::new(),
                }]
            } else {
                vec![]
            },
        }));
        notes.push(format!(
            "An adjustment of {} was added.",
            context.text(difference)
        ));
    }
    let after = Account {
        reconciled: Some(context.today),
        matched: Some(real),
        ..account.clone()
    };
    if after != *account {
        changes.push(Change::replace(account.clone(), after));
    }
    if changes.is_empty() {
        return Err(Problem::nothing_to_do(format!(
            "{} was reconciled today.",
            account.name
        )));
    }
    Ok(Plan {
        changes,
        did: format!("Reconciled {} at {}", account.name, context.text(real)),
        area: Area::Accounts,
        month: context.this_month(),
        record: Some(account.id),
        notes,
    })
}

/// The interest that the budget added for the months after the one a change was made in. Whoever
/// looked at the balance that day did not see it (R32 in `docs/architecture/sync.md`).
fn interest_since(account: &Account, context: &Context<'_>) -> Result<Money, Problem> {
    if !context.made_before {
        return Ok(Money::ZERO);
    }
    let added = context.select(Which::AddedInterest(account.id, context.this_month()))?;
    Ok(added.iter().map(|one| one.amount).sum())
}

/// A loan and its account.
fn the_loan<'a>(named: &Named, context: &Context<'a>) -> Result<(&'a Account, &'a Loan), Problem> {
    let account = account(context.budget, named)?;
    let loan = context
        .budget
        .loan(account.id)
        .ok_or_else(|| Problem::invalid(format!("{} is not a loan.", account.name)))?;
    Ok((account, loan))
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordLoanPaymentInput {
    /// The loan, by the name or number of its account.
    pub loan: Named,
    /// The loan's payment when left out, or what is still owed when that is less.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<AmountInput>,
    /// The budget account it is paid from, or paid back into for money you lent. The one used last
    /// when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Named>,
    /// Today when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<Date>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
}

define_write!(
    RECORD_LOAN_PAYMENT = record_loan_payment(RecordLoanPaymentInput),
    Post "/loans/{loan}/payments",
    Write,
    "Record a payment",
    "Pays a loan from a budget account, out of the loan's category. For money you lent, records \
     what came back, which goes to Ready to assign. A payment above what is owed is refused."
);

impl Exact for RecordLoanPaymentInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        let (account, loan) = the_loan(&self.loan, context)?;
        let left = still_owed(loan, context);
        if left.is_zero() {
            // Money was paid, only by another payment than this one.
            return Err(Problem::refused(format!("{} is paid off.", account.name)));
        }
        let amount = match &self.amount {
            Some(amount) => amount.above_zero(context.format())?,
            None if loan.payment.is_positive() => loan.payment.min(left),
            None => return Err(Problem::invalid("Enter an amount above zero.")),
        };
        let own = match &self.account {
            Some(named) => crate::account(context.budget, named)?,
            None => usual_account(account, context)?,
        };
        Ok(Self {
            loan: account.id.into(),
            amount: Some(amount.into()),
            account: Some(own.id.into()),
            ..self
        })
    }
}

/// What is left to pay on a loan, whoever owes it.
fn still_owed(loan: &Loan, context: &Context<'_>) -> Money {
    let balance = context.budget.balance(loan.account);
    let lent = loan.kind == LoanKind::Lent;
    if lent { balance } else { -balance }.or_zero()
}

fn record_loan_payment(
    input: RecordLoanPaymentInput,
    context: &Context<'_>,
) -> Result<Plan, Problem> {
    let budget = context.budget;
    let (account, loan) = the_loan(&input.loan, context)?;
    let lent = loan.kind == LoanKind::Lent;
    let left = still_owed(loan, context);
    let given = "an exact input has it";
    let amount = input.amount.expect(given).read(context.format())?;
    if amount > left {
        let whose = if lent { "you are owed" } else { "you owe" };
        return Err(Problem::refused(format!("That is more than {whose}."))
            .next(format!("Enter {} or less.", context.text(left))));
    }
    let own = crate::account(budget, &input.account.expect(given))?;
    if !own.on_budget {
        return Err(
            Problem::invalid(format!("{} is beside the budget.", own.name))
                .next("Choose an account of the budget."),
        );
    }
    let date = input.date.unwrap_or(context.today);
    let (from, to) = if lent { (account, own) } else { (own, account) };
    let plan = Pair {
        from,
        to,
        amount,
        date,
        title: &one_line(&input.title),
        category: None,
    }
    .changes(context)?;
    let mut notes = Vec::new();
    if !lent && let Some(category) = loan.category.and_then(|id| budget.category(id)) {
        let has = budget.category_month(category.id, date.month()).available;
        if has < amount {
            notes.push(format!(
                "{} has {}. The payment still goes through, and the category is overspent until you \
                 cover it.",
                category.name,
                context.text(has)
            ));
        }
    }
    let left = left - amount;
    notes.push(if left.is_zero() {
        format!("{} is paid off.", account.name)
    } else {
        format!("{} is left.", context.text(left))
    });
    Ok(Plan {
        did: format!(
            "Recorded a payment of {} on {}",
            context.text(amount),
            account.name
        ),
        area: Area::Accounts,
        notes,
        ..plan
    })
}

/// The account the last payment of a loan went through, or the first current account.
fn usual_account<'a>(loan: &Account, context: &Context<'a>) -> Result<&'a Account, Problem> {
    let budget = context.budget;
    let last = context
        .ledger
        .select(Which::InAccount(loan.id))?
        .into_iter()
        .flatten()
        .find_map(|one| one.transfer);
    let open: Vec<_> = budget
        .accounts()
        .into_iter()
        .filter(|account| account.on_budget && !account.closed)
        .collect();
    open.iter()
        .find(|account| last.is_some_and(|last| last.account == account.id))
        .or_else(|| {
            open.iter()
                .find(|account| account.kind == AccountKind::Current)
        })
        .or(open.first())
        .copied()
        .ok_or_else(|| Problem::refused("There is no account to pay from.").first("Add one first."))
}

/// The terms of a loan. What is left out stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LoanTerms {
    /// With interest, without, or money you lent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<LoanKind>,
    /// What was borrowed at first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<AmountInput>,
    /// The rate of a year in percent: 6.5 is 6.5%.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<AmountInput>,
    /// What is paid each month. 0 for no set payment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payment: Option<AmountInput>,
    /// The day of the month it is paid, from 1 to 31.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payment_day: Option<u8>,
    /// The category its payments come out of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Named>,
    /// Who it is owed to, or by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
}

impl Exact for LoanTerms {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        Ok(Self {
            original: when_given(self.original.as_ref(), exact_amount, context)?,
            rate: when_given(self.rate.as_ref(), exact_amount, context)?,
            payment: when_given(self.payment.as_ref(), exact_amount, context)?,
            category: when_given(self.category.as_ref(), exact_category, context)?,
            ..self
        })
    }
}

impl LoanTerms {
    /// These terms over those there are.
    pub(super) fn over(&self, loan: Loan, context: &Context<'_>) -> Result<Loan, Problem> {
        let format = context.format();
        let not_below_zero = |amount: &AmountInput| {
            let amount = amount.read(format)?;
            if amount.is_negative() {
                return Err(Problem::invalid("Enter an amount above zero."));
            }
            Ok(amount)
        };
        let mut after = loan;
        if let Some(kind) = self.kind {
            after.kind = kind;
        }
        if let Some(original) = &self.original {
            after.original = not_below_zero(original)?;
        }
        if let Some(rate) = &self.rate {
            // 6.5 is read as 6 500 thousandths, and kept as 650 hundredths of a percent.
            let rate = not_below_zero(rate)?.milli();
            after.rate = u32::try_from(rate / 10)
                .ok()
                .filter(|&rate| rate <= 10_000)
                .ok_or_else(|| Problem::invalid("A rate is between 0 and 100 percent."))?;
        }
        if let Some(payment) = &self.payment {
            after.payment = not_below_zero(payment)?;
        }
        if let Some(day) = self.payment_day {
            if !(1..=31).contains(&day) {
                return Err(Problem::invalid("The payment day is between 1 and 31."));
            }
            after.payment_day = Some(day);
        }
        if let Some(named) = &self.category {
            after.category = Some(category(context.budget, named)?.id);
        }
        if let Some(who) = &self.who {
            who.trim().clone_into(&mut after.who);
        }
        if after.kind == LoanKind::Interest {
            if after.rate == 0 {
                return Err(Problem::invalid("Enter the rate of the loan.")
                    .next("A loan without interest is a flexible one."));
            }
        } else {
            after.rate = 0;
        }
        Ok(after)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SetLoanInput {
    /// The loan, by the name or number of its account.
    pub loan: Named,
    #[serde(flatten)]
    pub terms: LoanTerms,
}

define_write!(
    SET_LOAN = set_loan(SetLoanInput),
    Patch "/loans/{loan}",
    Write,
    "Change a loan",
    "Changes the terms of a loan: its payment, payment day, rate, category or who it is with. The \
     payoff plan is worked out again. `get_loan` shows what a payment would change before you make it."
);

impl Exact for SetLoanInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        Ok(Self {
            loan: exact_account(&self.loan, context)?,
            terms: self.terms.exact(context)?,
        })
    }
}

fn set_loan(input: SetLoanInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let (account, before) = the_loan(&input.loan, context)?;
    let mut after = input.terms.over(before.clone(), context)?;
    let lent = |loan: &Loan| loan.kind == LoanKind::Lent;
    if lent(before) != lent(&after) {
        return Err(
            Problem::refused("What you owe and what you lent are not the same loan.")
                .next("Add another account for it."),
        );
    }
    if after.kind == LoanKind::Interest && before.kind != LoanKind::Interest {
        // From next month on: the months before had none. A month that has its interest from another
        // time gets none again, also when it is later than the day this was made.
        after.interest_through = before.interest_through.max(Some(context.this_month()));
    }
    if after == *before {
        return Err(Problem::nothing_to_do("Nothing changes."));
    }
    let name = &account.name;
    let did = if (Loan {
        payment: after.payment,
        ..before.clone()
    }) == after
    {
        format!(
            "Changed the payment of {name} to {} a month",
            context.text(after.payment)
        )
    } else {
        format!("Changed the terms of {name}")
    };
    let plan = |loan: &Loan| {
        let pays = loan.payment.is_positive() && loan.kind == LoanKind::Interest;
        pays.then(|| schedule(loan, loan.payment, context))
    };
    let notes = plan(&after)
        .map(|new| {
            let old = plan(before);
            format!(
                "{}.",
                ending(&after, after.payment, &new, old.as_ref(), context).trim_end_matches('.')
            )
        })
        .into_iter()
        .collect();
    Ok(Plan {
        changes: vec![Change::replace(before.clone(), after)],
        did,
        area: Area::Accounts,
        month: context.this_month(),
        record: Some(account.id),
        notes,
    })
}

/// The interest that is due on a loan for its earliest month without it, up to this month. The
/// budget adds it by itself on the first, so it is no operation. Call it until there is none.
pub fn interest(loan: &Loan, context: &Context<'_>) -> Option<Plan> {
    if loan.kind != LoanKind::Interest || loan.rate == 0 {
        return None;
    }
    let account = context.budget.account(loan.account)?;
    let from = loan.interest_through?.next();
    let this_month = context.this_month();
    if from > this_month || account.closed {
        return None;
    }
    let owed = |month: Month| -context.budget.balance_at(loan.account, month.previous());
    let (month, amount) = from
        .through(this_month)
        .map(|month| (month, monthly_interest(owed(month), loan.rate)))
        .find(|(_, amount)| amount.is_positive())?;
    let mut ids = Ids::new(context);
    let id = ids.next();
    Some(Plan {
        changes: vec![
            Change::new(added_interest(id, loan.account, month, amount)),
            Change::replace(
                loan.clone(),
                Loan {
                    interest_through: Some(month),
                    ..loan.clone()
                },
            ),
        ],
        did: format!(
            "Interest of {} added to {}",
            context.text(amount),
            account.name
        ),
        area: Area::Accounts,
        month,
        record: Some(id),
        notes: Vec::new(),
    })
}

fn added_interest(id: Id, account: Id, month: Month, amount: Money) -> Transaction {
    Transaction {
        id,
        date: month.first_day(),
        account,
        title: String::new(),
        amount: -amount,
        kind: TransactionKind::Interest,
        transfer: None,
        deleted: None,
        lines: vec![],
    }
}
