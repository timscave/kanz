//! The parts results are made of. Every amount comes with its text, and every record with its name,
//! so that a caller repeats figures and never works one out or looks a number up.

use kanz_core::{
    Account, AccountKind, Category, CategoryTarget, Cleared, Counts, Date, Group, Id, LoanKind,
    Money, Month, TargetKind, TargetState, TargetStatus, Transaction, TransactionKind, long_day,
    month_and_year, short_month_and_year,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Amount, Context};

/// A record by its number and name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reference {
    pub id: Id,
    pub name: String,
}

impl Reference {
    pub fn new(id: Id, name: &str) -> Self {
        Self {
            id,
            name: name.to_owned(),
        }
    }
}

/// The target of a category in a month.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TargetView {
    pub kind: TargetKind,
    /// In words: "3 300.00 every month", "9 200.00 by Nov 2027".
    pub text: String,
    /// The amount to have, or to assign each month. For a loan, what is owed.
    pub amount: Amount,
    /// The month it is due, the next time for a yearly one.
    pub due: Option<Month>,
    pub due_text: Option<String>,
    pub yearly: bool,
    pub loan: Option<Reference>,
    /// What this month asks for.
    pub monthly: Amount,
    /// What is still to assign this month.
    pub more_needed: Amount,
    /// What is still to save. Nothing when the target has no end.
    pub to_go: Option<Amount>,
    /// The month it ends if every month gets what this one got.
    pub at_this_pace: Option<Month>,
    pub at_this_pace_text: Option<String>,
    pub state: TargetState,
    /// The month it was set.
    pub since: Month,
}

/// A category in a month.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CategoryView {
    pub id: Id,
    pub name: String,
    pub group: Reference,
    pub colour: String,
    pub hidden: bool,
    pub pinned: bool,
    /// Left from the month before.
    pub carried: Amount,
    pub assigned: Amount,
    /// What was spent, below zero, and what came back.
    pub activity: Amount,
    pub available: Amount,
    /// What Fund targets would give it.
    pub to_fund: Amount,
    pub target: Option<TargetView>,
}

/// What a person did with an account, and what is in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccountView {
    pub id: Id,
    pub name: String,
    pub kind: AccountKind,
    /// Whether its money is in the budget.
    pub on_budget: bool,
    pub closed: bool,
    /// Everything entered.
    pub balance: Amount,
    /// What the bank has.
    pub cleared: Amount,
    pub not_cleared: Amount,
    pub not_cleared_count: u32,
    pub reconciled: Option<Date>,
    /// "Last reconciled 3 Dec", or that it never was.
    pub reconciled_text: String,
    /// It has transactions since it was last reconciled, a week ago or more.
    pub to_reconcile: bool,
    /// What kind of loan it is, when it is one.
    pub loan: Option<LoanKind>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LineView {
    /// Nothing when it still needs a category. 0 is Ready to assign.
    pub category: Option<Reference>,
    pub colour: Option<String>,
    pub amount: Amount,
    pub memo: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TransactionView {
    pub id: Id,
    pub date: Date,
    /// "Tue 8 Dec".
    pub date_text: String,
    /// The payee, or what stands for one: "To Savings", "Interest".
    pub title: String,
    pub payee: Option<Reference>,
    pub account: Reference,
    /// The account on the other side of a transfer.
    pub transfer: Option<Reference>,
    /// Below zero when money left the account.
    pub amount: Amount,
    pub memo: String,
    pub cleared: Cleared,
    pub kind: TransactionKind,
    pub needs_category: bool,
    /// Where it counts: one line, or several when it is split.
    pub lines: Vec<LineView>,
    /// The day it was deleted. It can be restored for 30 days.
    pub deleted: Option<Date>,
    /// What the account held after it, in a list of one account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<Amount>,
}

/// How long a deleted transaction can be restored, in days.
pub const RESTORE_DAYS: i32 = 30;
/// How long after a reconcile an account asks for another, in days.
const RECONCILE_DAYS: i32 = 7;

impl Context<'_> {
    pub fn category_view(&self, category: &Category, month: Month) -> CategoryView {
        let cell = self.budget.category_month(category.id, month);
        let group = self.budget.group(category.group);
        let target = self.budget.target(category.id).and_then(|target| {
            let status = self.budget.status_of(target, month)?;
            Some((
                self.target_view(target, status, month),
                status.to_fund(cell),
            ))
        });
        let (target, to_fund) = target.unzip();
        CategoryView {
            id: category.id,
            name: category.name.clone(),
            group: Reference::new(category.group, group.map_or("", |group| &group.name)),
            colour: group.map(|group| group.colour.clone()).unwrap_or_default(),
            hidden: category.hidden || group.is_some_and(|group| group.hidden),
            pinned: category.pinned.is_some(),
            carried: self.amount(cell.carried),
            assigned: self.amount(cell.assigned),
            activity: self.amount(cell.activity),
            available: self.amount(cell.available),
            to_fund: self.amount(to_fund.unwrap_or_default()),
            target,
        }
    }

    pub fn target_view(
        &self,
        target: &CategoryTarget,
        status: TargetStatus,
        month: Month,
    ) -> TargetView {
        let loan = target.loan.and_then(|loan| self.budget.account(loan));
        let amount = match target.kind {
            TargetKind::PayOff => target
                .loan
                .map_or(Money::ZERO, |loan| self.budget.owed(loan, month).now),
            TargetKind::Payment => target
                .loan
                .and_then(|loan| self.budget.loan(loan))
                .map_or(Money::ZERO, |l| l.payment),
            _ => target.amount,
        };
        TargetView {
            kind: target.kind,
            text: self.target_text(target, amount, status.due),
            amount: self.amount(amount),
            due: status.due,
            due_text: status.due.map(short_month_and_year),
            yearly: target.yearly,
            loan: loan.map(|account| Reference::new(account.id, &account.name)),
            monthly: self.amount(status.monthly),
            more_needed: self.amount(status.more_needed),
            to_go: status.to_go.map(|to_go| self.amount(to_go)),
            at_this_pace: status.at_this_pace,
            at_this_pace_text: status.at_this_pace.map(short_month_and_year),
            state: status.state,
            since: target.since,
        }
    }

    fn target_text(&self, target: &CategoryTarget, amount: Money, due: Option<Month>) -> String {
        let amount = self.text(amount);
        let due = due.map(short_month_and_year).unwrap_or_default();
        match target.kind {
            TargetKind::Monthly | TargetKind::Payment => format!("{amount} every month"),
            TargetKind::Refill => format!("Refill to {amount} every month"),
            TargetKind::ByDate if target.yearly => format!("{amount} a year, due {due}"),
            TargetKind::ByDate => format!("{amount} by {due}"),
            TargetKind::PayOff => format!("Pay off by {due}"),
        }
    }

    pub fn account_view(&self, account: &Account) -> AccountView {
        let balance = self.budget.balance(account.id);
        let waiting = balance.uncleared + balance.to_reconcile > 0;
        let long_ago = account.reconciled.is_none_or(|date| {
            self.today.days_since_epoch() - date.days_since_epoch() >= RECONCILE_DAYS
        });
        AccountView {
            id: account.id,
            name: account.name.clone(),
            kind: account.kind,
            on_budget: account.on_budget,
            closed: account.closed,
            balance: self.amount(balance.working),
            cleared: self.amount(balance.cleared),
            not_cleared: self.amount(balance.working - balance.cleared),
            not_cleared_count: balance.uncleared,
            reconciled: account.reconciled,
            reconciled_text: match account.reconciled {
                Some(date) => format!("Last reconciled {}", kanz_core::day_and_month(date)),
                None => "Not reconciled yet".to_owned(),
            },
            to_reconcile: account.on_budget && !account.closed && waiting && long_ago,
            loan: self.budget.loan(account.id).map(|loan| loan.kind),
        }
    }

    pub fn transaction_view(&self, transaction: &Transaction) -> TransactionView {
        let budget = self.budget;
        let account =
            |id: Id| Reference::new(id, budget.account(id).map_or("", |account| &account.name));
        let payee = transaction
            .payee
            .and_then(|id| budget.payee(id))
            .map(|payee| Reference::new(payee.id, &payee.name));
        let transfer = transaction.transfer.map(|other| account(other.account));
        TransactionView {
            id: transaction.id,
            date: transaction.date,
            date_text: kanz_core::list_day(transaction.date, self.today),
            title: title(transaction, payee.as_ref(), transfer.as_ref()),
            payee,
            account: account(transaction.account),
            transfer,
            amount: self.amount(transaction.amount),
            memo: transaction.memo.clone(),
            cleared: transaction.cleared,
            kind: transaction.kind,
            needs_category: transaction.needs_category(),
            lines: transaction
                .lines
                .iter()
                .map(|line| self.line_view(line))
                .collect(),
            deleted: transaction.deleted,
            balance: None,
        }
    }

    fn line_view(&self, line: &kanz_core::Line) -> LineView {
        let category = match line.category {
            Counts::Category(id) => self.budget.category(id),
            _ => None,
        };
        LineView {
            category: match line.category {
                Counts::ReadyToAssign => Some(Reference::new(
                    kanz_core::READY_TO_ASSIGN,
                    "Ready to assign",
                )),
                Counts::Category(id) => Some(Reference::new(
                    id,
                    category.map_or("", |category| &category.name),
                )),
                Counts::Uncategorised => None,
            },
            colour: category
                .and_then(|category| self.budget.group(category.group))
                .map(|group: &Group| group.colour.clone()),
            amount: self.amount(line.amount),
            memo: line.memo.clone(),
        }
    }
}

/// What a transaction is called in a list.
fn title(
    transaction: &Transaction,
    payee: Option<&Reference>,
    transfer: Option<&Reference>,
) -> String {
    if let Some(other) = transfer {
        let way = if transaction.amount.is_negative() {
            "To"
        } else {
            "From"
        };
        return format!("{way} {}", other.name);
    }
    match (transaction.kind, payee) {
        (TransactionKind::Interest, _) => "Interest".to_owned(),
        (TransactionKind::Opening, _) => "Opening balance".to_owned(),
        (TransactionKind::Adjustment, None) => "Adjustment".to_owned(),
        (_, Some(payee)) => payee.name.clone(),
        (_, None) => "No payee".to_owned(),
    }
}

/// "December 2026".
pub fn month_title(month: Month) -> String {
    month_and_year(month)
}

/// "Tuesday 15 December".
pub fn day_title(date: Date) -> String {
    long_day(date)
}
