//! Every write: what it asks for, what it checks, what it changes and what it says.

use kanz_core::{Budget, Change, Entity, Id, LoanKind, Money, Month, Unfit};

use serde::Serialize;

use crate::{
    AmountInput, Context, Named, Plan, Planned, Problem, Write, account, category, group, place,
};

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
            plan: |input, context| {
                crate::writes::plan(crate::read_input::<$input>(input)?, context, $function)
            },
        };
    };
}
use define_write;

/// An input that says by itself what is meant (R18 in `docs/architecture/sync.md`).
///
/// Each name is the number it stands for, each amount a number, and what the operation would look up
/// is written out. A day and a month that were left out stay out: they are those of the day the
/// change was made. What the operation does not look at is left out.
trait Exact: Sized {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem>;

    /// What a caller should know of what was looked up. The exact input does not show it any more.
    fn looked_up(&self, _: &Context<'_>) -> Option<String> {
        None
    }
}

/// Plans a write from its exact input and from nothing else, so that the exact one plans the same
/// again.
fn plan<T: Exact + Serialize>(
    input: T,
    context: &Context<'_>,
    plan: fn(T, &Context<'_>) -> Result<Plan, Problem>,
) -> Result<Planned, Problem> {
    let note = input.looked_up(context);
    let input = input.exact(context)?;
    let exact = serde_json::to_value(&input).expect("an input is JSON");
    let mut plan = plan(input, context)?;
    plan.notes.splice(0..0, note.clone());
    Ok(Planned { plan, exact, note })
}

/// The number of a category, or 0 for Ready to assign.
fn exact_place(named: &Named, context: &Context<'_>) -> Result<Named, Problem> {
    Ok(place(context.budget, named)?.id().into())
}

fn exact_category(named: &Named, context: &Context<'_>) -> Result<Named, Problem> {
    Ok(category(context.budget, named)?.id.into())
}

fn exact_group(named: &Named, context: &Context<'_>) -> Result<Named, Problem> {
    Ok(group(context.budget, named)?.id.into())
}

fn exact_account(named: &Named, context: &Context<'_>) -> Result<Named, Problem> {
    Ok(account(context.budget, named)?.id.into())
}

fn exact_amount(amount: &AmountInput, context: &Context<'_>) -> Result<AmountInput, Problem> {
    amount.exact(context.format())
}

/// A field that may be left out.
fn when_given<T>(
    field: Option<&T>,
    exact: impl Fn(&T, &Context<'_>) -> Result<T, Problem>,
    context: &Context<'_>,
) -> Result<Option<T>, Problem> {
    field.map(|field| exact(field, context)).transpose()
}

/// Refuses changes that put money in a closed account, or pay more on a loan than was owed. An
/// edit, a deletion or a restore can do so as well as a payment.
pub fn fits(before: &Budget, after: &Budget, changes: &[Change]) -> Result<(), Problem> {
    let Some((account, unfit)) = after.unfit(before, changes) else {
        return Ok(());
    };
    let name = after.account(account).map_or("", |account| &account.name);
    Err(match unfit {
        Unfit::Closed => Problem::refused(format!("{name} is closed."))
            .first("Reopen it first.")
            .about(Entity::Account, account),
        Unfit::Overpaid => {
            let lent = |loan: &kanz_core::Loan| loan.kind == LoanKind::Lent;
            let whose = if after.loan(account).is_some_and(lent) {
                "you are owed"
            } else {
                "you owe"
            };
            Problem::refused(format!("That would be more than {whose} on {name}."))
                .first("Change or delete a payment made since first.")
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
