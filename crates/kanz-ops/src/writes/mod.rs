//! Every write: what it asks for, what it checks, what it changes and what it says.

use kanz_core::{Budget, Change, Id, LoanKind, Money, Month, Unfit};

use crate::{Context, Plan, Problem, Write};

mod accounts;
mod goals;
mod money;
mod setup;
mod transactions;

pub use accounts::{LoanTerms, ReconcileInput, RecordLoanPaymentInput, SetLoanInput, interest};
pub use goals::{PinCategoryInput, SetGoalInput, SetNoteInput};
pub use money::{AssignInput, CoverOverspendingInput, FundTargetsInput, Like, MoveMoneyInput};
pub use setup::{
    Action, FirstAccount, ManageSetupInput, Position, StartBudgetInput, UpdateSettingsInput, What,
};
pub use transactions::{
    AddTransactionInput, DeleteTransactionInput, Direction, EditTransactionInput,
    RestoreTransactionInput, SetCategoryInput, SplitInput, TransferInput,
};

/// Every write that needs no file but to be written. Undo and redo need the change log.
pub static ALL: &[Write] = &[
    transactions::ADD_TRANSACTION,
    transactions::EDIT_TRANSACTION,
    transactions::DELETE_TRANSACTION,
    transactions::RESTORE_TRANSACTION,
    transactions::SET_CATEGORY,
    transactions::TRANSFER,
    money::ASSIGN,
    money::MOVE_MONEY,
    money::FUND_TARGETS,
    money::COVER_OVERSPENDING,
    goals::SET_GOAL,
    goals::PIN_CATEGORY,
    goals::SET_NOTE,
    accounts::RECONCILE,
    accounts::RECORD_LOAN_PAYMENT,
    accounts::SET_LOAN,
    setup::MANAGE_SETUP,
    setup::UPDATE_SETTINGS,
    setup::START_BUDGET,
];

/// Defines a write from its input type and its function.
macro_rules! define_write {
    ($name:ident = $function:ident($input:ty), $method:ident $path:literal, $kind:ident,
     $title:literal, $description:literal $(, not at $door:ident: $why:literal)*) => {
        pub const $name: crate::Write = crate::Write {
            definition: crate::Definition {
                name: stringify!($function),
                method: crate::Method::$method,
                path: $path,
                kind: crate::Kind::$kind,
                title: $title,
                description: $description,
                not_at: &[$((crate::Door::$door, $why)),*],
                #[cfg(feature = "schema")]
                input: || schemars::schema_for!($input),
                #[cfg(feature = "schema")]
                output: None,
            },
            plan: |input, context| $function(crate::read_input::<$input>(input)?, context),
        };
    };
}
use define_write;

/// Refuses changes that put money in a closed account, or pay more on a loan than was owed. An
/// edit, a deletion or a restore can do so as well as a payment.
pub fn fits(before: &Budget, after: &Budget, changes: &[Change]) -> Result<(), Problem> {
    let Some((account, unfit)) = after.unfit(before, changes) else {
        return Ok(());
    };
    let name = after.account(account).map_or("", |account| &account.name);
    Err(match unfit {
        Unfit::Closed => Problem::refused(format!("{name} is closed.")).next("Reopen it first."),
        Unfit::Overpaid => {
            let lent = |loan: &kanz_core::Loan| loan.kind == LoanKind::Lent;
            let whose = if after.loan(account).is_some_and(lent) {
                "you are owed"
            } else {
                "you owe"
            };
            Problem::refused(format!("That would be more than {whose} on {name}."))
                .next("Change or delete a payment made since first.")
        }
    })
}

/// The numbers new records get.
struct Ids(Id);

impl Ids {
    fn new(context: &Context<'_>) -> Self {
        Self(context.next_id)
    }

    fn next(&mut self) -> Id {
        let id = self.0;
        self.0 += 1;
        id
    }
}

/// Amounts to add to what categories are assigned in a month, gathered before they become changes:
/// a category named twice changes once.
struct Moves<'a, 'b> {
    context: &'a Context<'b>,
    month: Month,
    moves: Vec<(Id, Money)>,
}

impl<'a, 'b> Moves<'a, 'b> {
    fn new(context: &'a Context<'b>, month: Month) -> Self {
        Self {
            context,
            month,
            moves: Vec::new(),
        }
    }

    fn add(&mut self, category: Id, amount: Money) {
        match self.moves.iter_mut().find(|(one, _)| *one == category) {
            Some((_, total)) => *total += amount,
            None => self.moves.push((category, amount)),
        }
    }

    fn changes(self) -> Vec<Change> {
        let budget = self.context.budget;
        self.moves
            .iter()
            .filter_map(|&(category, amount)| {
                let now = budget
                    .kept(category, self.month)
                    .map_or(Money::ZERO, |cell| cell.assigned);
                budget.assignment(category, self.month, now + amount)
            })
            .collect()
    }
}

/// " in January 2027" when a sentence is about another month than this one.
fn in_month(context: &Context<'_>, month: Month) -> String {
    if month == context.this_month() {
        String::new()
    } else {
        format!(" in {}", kanz_core::month_and_year(month))
    }
}

/// "one", "one and two", "one, two and three".
fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// "1 target", "4 targets".
fn count(number: usize, one: &str, several: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { several })
}

/// Nothing would change: said, and not written to History.
fn nothing_to_do(why: impl Into<String>) -> Problem {
    Problem::refused(why)
}

impl Plan {
    fn budget(month: Month, did: String, changes: Vec<Change>) -> Self {
        Self {
            changes,
            did,
            area: crate::Area::Budget,
            month,
            record: None,
            notes: Vec::new(),
        }
    }
}
