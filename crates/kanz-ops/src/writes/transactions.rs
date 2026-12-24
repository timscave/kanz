//! What was spent, what came in, and what moved between accounts.

use kanz_core::{
    Account, Change, Cleared, Counts, Date, Id, Line, LoanKind, Money, Payee, READY_TO_ASSIGN,
    Transaction, TransactionKind, Transfer, fold, from_number,
};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use super::{Ids, count, define_write, list, nothing_to_do};
use crate::views::RESTORE_DAYS;
use crate::{AmountInput, Area, Code, Context, Named, Place, Plan, Problem, account, payee, place};

/// Which way the money went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Spent,
    Received,
}

impl Direction {
    fn signed(self, amount: Money) -> Money {
        match self {
            Self::Spent => -amount,
            Self::Received => amount,
        }
    }

    fn of(amount: Money) -> Self {
        if amount.is_positive() {
            Self::Received
        } else {
            Self::Spent
        }
    }
}

/// One part of a split.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitInput {
    /// Nothing leaves this part without a category for now.
    #[serde(default)]
    pub category: Option<Named>,
    /// Above zero, in the direction of the transaction. Below zero for a part that goes the other
    /// way, such as a deposit given back.
    pub amount: AmountInput,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memo: String,
}

/// Tells a field that was left out from one that was given as nothing.
fn given<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddTransactionInput {
    /// Always above zero: `direction` says which way it went. A sum is fine: "120+35.50".
    pub amount: AmountInput,
    /// Spent when left out.
    #[serde(default)]
    pub direction: Direction,
    /// The account it went through. It can be left out when there is only one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Named>,
    /// Who was paid, or who paid. A name that is not known yet makes a new payee.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payee: Option<Named>,
    /// Left out: the payee's usual category, or Ready to assign for money that came in. Null: none
    /// yet, and it waits on Home.
    #[serde(
        default,
        deserialize_with = "given",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<Named>")]
    pub category: Option<Option<Named>>,
    /// Several categories in place of one. The parts add up to the amount.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<SplitInput>,
    /// Today when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<Date>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memo: String,
    /// Whether the bank has it already.
    #[serde(default)]
    pub cleared: bool,
}

define_write!(
    ADD_TRANSACTION = add_transaction(AddTransactionInput),
    Post "/transactions",
    Write,
    "Add a transaction",
    "Enters money spent or received. Names are matched to what exists; a payee that is not known \
     is added. For money moved between two accounts use `transfer`, for a loan `record_loan_payment`."
);

fn add_transaction(input: AddTransactionInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let budget = context.budget;
    let account = the_account(input.account.as_ref(), context)?;
    let amount = input
        .direction
        .signed(input.amount.above_zero(context.format())?);
    let date = input.date.unwrap_or(context.today);
    let mut ids = Ids::new(context);
    let mut changes = Vec::new();
    let mut notes = Vec::new();
    let (payee, payee_name) = match &input.payee {
        Some(named) => {
            let (payee, new) = the_payee(named, context, &mut ids)?;
            changes.extend(new.then(|| Change::new(payee.clone())));
            (Some(payee.id), Some(payee.name))
        }
        None => (None, None),
    };

    let lines = if !account.on_budget {
        if matches!(input.category, Some(Some(_))) || !input.splits.is_empty() {
            return Err(beside(account));
        }
        Vec::new()
    } else if !input.splits.is_empty() {
        if matches!(input.category, Some(Some(_))) {
            return Err(Problem::invalid(
                "Give one category or several parts, not both.",
            ));
        }
        split_lines(&input.splits, amount, context)?
    } else {
        let usual = payee
            .and_then(|payee| budget.last_use(payee))
            .map(|last| last.category)
            .filter(|&id| id == READY_TO_ASSIGN || budget.category(id).is_some_and(|c| !c.hidden));
        let counts = match (&input.category, usual) {
            (Some(Some(named)), _) => counts(place(budget, named)?),
            (Some(None), _) => Counts::Uncategorised,
            (None, Some(usual)) => {
                let counts = from_number(Some(usual));
                let name = place_name(counts, context);
                notes.push(format!("{name} is where this payee usually goes."));
                counts
            }
            (None, None) if input.direction == Direction::Received => Counts::ReadyToAssign,
            (None, None) => Counts::Uncategorised,
        };
        vec![Line {
            category: counts,
            amount,
            memo: String::new(),
        }]
    };

    let transaction = Transaction {
        id: ids.next(),
        date,
        account: account.id,
        payee,
        memo: input.memo.trim().to_owned(),
        amount,
        cleared: if input.cleared {
            Cleared::Cleared
        } else {
            Cleared::Uncleared
        },
        kind: TransactionKind::Normal,
        transfer: None,
        deleted: None,
        lines,
    };
    let did = format!(
        "Added {}",
        describe(&transaction, payee_name.as_deref(), context)
    );
    let record = Some(transaction.id);
    changes.push(Change::new(transaction));
    Ok(Plan {
        changes,
        did,
        area: Area::Transactions,
        month: date.month(),
        record,
        notes,
    })
}

fn beside(account: &Account) -> Problem {
    Problem::refused(format!(
        "{} is beside the budget, so it takes no category.",
        account.name
    ))
}

/// The account that is named, or the only one there is.
fn the_account<'a>(named: Option<&Named>, context: &Context<'a>) -> Result<&'a Account, Problem> {
    let found = match named {
        Some(named) => account(context.budget, named)?,
        None => {
            let open: Vec<_> = context
                .budget
                .accounts()
                .into_iter()
                .filter(|account| account.on_budget && !account.closed)
                .collect();
            let &[only] = open.as_slice() else {
                let mut problem = Problem::invalid("Name the account.");
                problem.candidates = open
                    .iter()
                    .map(|account| crate::Candidate {
                        id: account.id,
                        name: account.name.clone(),
                        within: None,
                    })
                    .collect();
                return Err(problem);
            };
            only
        }
    };
    if found.closed {
        return Err(Problem::refused(format!("{} is closed.", found.name)).next("Reopen it first."));
    }
    Ok(found)
}

/// The payee of that name, or a new one. The flag says that it is new.
fn the_payee(
    named: &Named,
    context: &Context<'_>,
    ids: &mut Ids,
) -> Result<(Payee, bool), Problem> {
    let name = match named {
        Named::Id(_) => return Ok((payee(context.budget, named)?.clone(), false)),
        Named::Name(name) => name.split_whitespace().collect::<Vec<_>>().join(" "),
    };
    if name.is_empty() {
        return Err(Problem::invalid("Name the payee."));
    }
    let typed = fold(&name);
    let known = context
        .budget
        .payees()
        .find(|payee| fold(&payee.name) == typed);
    Ok(match known {
        Some(known) => (known.clone(), false),
        None => (
            Payee {
                id: ids.next(),
                name,
                hidden: false,
            },
            true,
        ),
    })
}

fn counts(place: Place<'_>) -> Counts<Id> {
    from_number(Some(place.id()))
}

fn place_name(counts: Counts<Id>, context: &Context<'_>) -> String {
    match counts {
        Counts::ReadyToAssign => "Ready to assign".to_owned(),
        Counts::Category(id) => context
            .budget
            .category(id)
            .map(|one| one.name.clone())
            .unwrap_or_default(),
        Counts::Uncategorised => "no category yet".to_owned(),
    }
}

/// The lines of a split, when they add up.
fn split_lines(
    splits: &[SplitInput],
    amount: Money,
    context: &Context<'_>,
) -> Result<Vec<Line>, Problem> {
    let direction = Direction::of(amount);
    let mut lines = Vec::new();
    for split in splits {
        let part = split.amount.read(context.format())?;
        if part.is_zero() {
            return Err(Problem::invalid("A part of a split has an amount."));
        }
        lines.push(Line {
            category: match &split.category {
                Some(named) => counts(place(context.budget, named)?),
                None => Counts::Uncategorised,
            },
            amount: direction.signed(part),
            memo: split.memo.trim().to_owned(),
        });
    }
    let total: Money = lines.iter().map(|line| line.amount).sum();
    let left = (amount - total) * direction;
    if left.is_zero() {
        return Ok(lines);
    }
    Err(Problem::invalid(if left.is_positive() {
        format!("{} is still to split.", context.text(left))
    } else {
        format!("The parts are {} too much.", context.text(-left))
    })
    .next(format!(
        "Together they make {}.",
        context.text(amount.abs())
    )))
}

impl std::ops::Mul<Direction> for Money {
    type Output = Money;

    /// The amount seen from a direction: above zero when it goes that way.
    fn mul(self, direction: Direction) -> Money {
        direction.signed(self)
    }
}

/// "−120.00 at Marché central in Groceries", for every sentence about a transaction.
fn describe(transaction: &Transaction, payee: Option<&str>, context: &Context<'_>) -> String {
    let amount = context.text(transaction.amount);
    let account = |id: Id| {
        context
            .budget
            .account(id)
            .map(|account| account.name.clone())
            .unwrap_or_default()
    };
    if let Some(transfer) = transaction.transfer {
        let (here, there) = (account(transaction.account), account(transfer.account));
        let (from, to) = if transaction.amount.is_negative() {
            (here, there)
        } else {
            (there, here)
        };
        return format!(
            "the transfer of {} from {from} to {to}",
            context.text(transaction.amount.abs())
        );
    }
    let payee = payee.map(str::to_owned).or_else(|| {
        let payee = transaction.payee.and_then(|id| context.budget.payee(id))?;
        Some(payee.name.clone())
    });
    let whom = match payee {
        Some(payee) if transaction.amount.is_positive() => format!(" from {payee}"),
        Some(payee) => format!(" at {payee}"),
        None => String::new(),
    };
    let place = match transaction.lines.as_slice() {
        [] => format!(" in {}", account(transaction.account)),
        [
            Line {
                category: Counts::Uncategorised,
                ..
            },
        ] => ", with no category yet".to_owned(),
        [
            Line {
                category: Counts::ReadyToAssign,
                ..
            },
        ] => " to Ready to assign".to_owned(),
        [line] => format!(" in {}", place_name(line.category, context)),
        lines => {
            let mut names: Vec<String> = Vec::new();
            for line in lines {
                let name = place_name(line.category, context);
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            format!(", split over {}", list(&names))
        }
    };
    format!("{amount}{whom}{place}")
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditTransactionInput {
    /// The number of the transaction.
    pub transaction: Id,
    /// Above zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<AmountInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Named>,
    /// Null takes the payee away.
    #[serde(
        default,
        deserialize_with = "given",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<Named>")]
    pub payee: Option<Option<Named>>,
    /// One category in place of what there is, a split included. Null leaves it without one.
    #[serde(
        default,
        deserialize_with = "given",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<Named>")]
    pub category: Option<Option<Named>>,
    /// Several categories. The parts add up to the amount.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<SplitInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<Date>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleared: Option<bool>,
    /// Unlocks a reconciled transaction. The account no longer matches the balance it was
    /// reconciled at.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlock: bool,
}

define_write!(
    EDIT_TRANSACTION = edit_transaction(EditTransactionInput),
    Patch "/transactions/{transaction}",
    Write,
    "Edit a transaction",
    "Changes what is given and keeps the rest. Giving a category settles a transaction that needs \
     one. A reconciled transaction is locked: its category, payee and memo can change, and anything \
     else needs `unlock`."
);

/// A transaction that is there and not deleted, with the other side of a transfer.
fn sides(id: Id, context: &Context<'_>) -> Result<(Transaction, Option<Transaction>), Problem> {
    let missing = || Problem::new(Code::NotFound, format!("There is no transaction {id}."));
    let transaction = context.ledger.transaction(id)?.ok_or_else(missing)?;
    let other = match transaction.transfer {
        Some(transfer) => context.ledger.transaction(transfer.transaction)?,
        None => None,
    };
    Ok((transaction, other))
}

fn not_deleted(transaction: &Transaction) -> Result<(), Problem> {
    if transaction.deleted.is_none() {
        return Ok(());
    }
    Err(Problem::refused("This transaction is deleted.").next("Restore it first."))
}

fn locked(context: &Context<'_>, transaction: &Transaction) -> Problem {
    let name = context
        .budget
        .account(transaction.account)
        .map_or("", |account| &account.name);
    Problem::new(
        Code::Locked,
        format!("This transaction was checked when {name} was reconciled, so it is locked."),
    )
    .next(format!(
        "Unlock it to change it. {name} will then differ from the balance it was reconciled at."
    ))
}

fn edit_transaction(input: EditTransactionInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let (before, other) = sides(input.transaction, context)?;
    not_deleted(&before)?;
    let mut after = before.clone();
    let mut ids = Ids::new(context);
    let mut changes = Vec::new();
    let mut payee_name = None;

    if let Some(named) = &input.account {
        let account = the_account(Some(named), context)?;
        if other.is_some() && account.id != before.account {
            return Err(Problem::refused("A transfer keeps its accounts.")
                .next("Delete it and make the other one."));
        }
        after.account = account.id;
    }
    match &input.payee {
        Some(_) if other.is_some() => {
            return Err(Problem::invalid("A transfer has no payee."));
        }
        Some(Some(named)) => {
            let (payee, new) = the_payee(named, context, &mut ids)?;
            changes.extend(new.then(|| Change::new(payee.clone())));
            after.payee = Some(payee.id);
            payee_name = Some(payee.name);
        }
        Some(None) => after.payee = None,
        None => {}
    }
    if let Some(date) = input.date {
        after.date = date;
    }
    if let Some(memo) = &input.memo {
        memo.trim().clone_into(&mut after.memo);
    }
    if input.amount.is_some() || input.direction.is_some() {
        let amount = match &input.amount {
            Some(amount) => amount.above_zero(context.format())?,
            None => before.amount.abs(),
        };
        after.amount = input
            .direction
            .unwrap_or(Direction::of(before.amount))
            .signed(amount);
        if other.is_some() && Direction::of(after.amount) != Direction::of(before.amount) {
            return Err(Problem::refused("A transfer keeps its direction.")
                .next("Delete it and make the other one."));
        }
    }
    edit_lines(&input, &before, &mut after, context)?;
    if input.unlock && before.cleared == Cleared::Reconciled {
        after.cleared = Cleared::Cleared;
    }
    if let Some(cleared) = input.cleared {
        let same = (before.cleared != Cleared::Uncleared) == cleared && !input.unlock;
        if !same {
            after.cleared = if cleared {
                Cleared::Cleared
            } else {
                Cleared::Uncleared
            };
        }
    }

    let figures = |one: &Transaction| (one.amount, one.date, one.account);
    let moved = figures(&before) != figures(&after);
    if before.cleared == Cleared::Reconciled
        && !input.unlock
        && (moved || after.cleared != before.cleared)
    {
        return Err(locked(context, &before));
    }
    if let Some(other) = other
        && (moved || after.memo != before.memo)
    {
        let mut mirrored = Transaction {
            date: after.date,
            amount: -after.amount,
            memo: after.memo.clone(),
            ..other.clone()
        };
        if let [line] = mirrored.lines.as_mut_slice() {
            line.amount = mirrored.amount;
        }
        if other.cleared == Cleared::Reconciled && moved {
            if !input.unlock {
                return Err(locked(context, &other));
            }
            mirrored.cleared = Cleared::Cleared;
        }
        owed_allows(&other, &mirrored, context)?;
        changes.push(Change::replace(other, mirrored));
    }
    owed_allows(&before, &after, context)?;
    if before == after {
        return Err(nothing_to_do("Nothing changes."));
    }
    let did = edited(&before, &after, payee_name.as_deref(), context);
    let (record, month) = (Some(after.id), after.date.month());
    changes.push(Change::replace(before, after));
    Ok(Plan {
        changes,
        did,
        area: Area::Transactions,
        month,
        record,
        notes: Vec::new(),
    })
}

/// Where the edited transaction counts.
fn edit_lines(
    input: &EditTransactionInput,
    before: &Transaction,
    after: &mut Transaction,
    context: &Context<'_>,
) -> Result<(), Problem> {
    let budget = context.budget;
    let account = budget
        .account(after.account)
        .ok_or_else(|| Problem::invalid("No account."))?;
    let within = after
        .transfer
        .and_then(|transfer| budget.account(transfer.account))
        .is_some_and(|other| other.on_budget);
    let named = matches!(input.category, Some(Some(_))) || !input.splits.is_empty();
    if !account.on_budget || within {
        if named {
            return Err(if within {
                Problem::refused("A transfer within the budget takes no category.")
            } else {
                beside(account)
            });
        }
        after.lines.clear();
        return Ok(());
    }
    if !input.splits.is_empty() {
        if matches!(input.category, Some(Some(_))) {
            return Err(Problem::invalid(
                "Give one category or several parts, not both.",
            ));
        }
        after.lines = split_lines(&input.splits, after.amount, context)?;
        return Ok(());
    }
    let one = |category: Counts<Id>| {
        vec![Line {
            category,
            amount: after.amount,
            memo: String::new(),
        }]
    };
    after.lines = match (&input.category, before.lines.as_slice()) {
        (Some(Some(named)), _) => one(counts(place(budget, named)?)),
        (Some(None), _) | (None, []) => one(Counts::Uncategorised),
        (None, [line]) => vec![Line {
            amount: after.amount,
            ..line.clone()
        }],
        (None, lines) => {
            if after.amount != before.amount {
                return Err(Problem::invalid(format!(
                    "It is split over {}.",
                    count(lines.len(), "part", "parts")
                ))
                .next("Give the new parts with the new amount."));
            }
            lines.to_vec()
        }
    };
    Ok(())
}

/// What an edit did: the one thing that changed, or that it changed.
fn edited(
    before: &Transaction,
    after: &Transaction,
    payee: Option<&str>,
    context: &Context<'_>,
) -> String {
    let same_but = |changed: Transaction| changed == *after;
    if same_but(Transaction {
        cleared: after.cleared,
        ..before.clone()
    }) {
        let what = describe(before, None, context);
        return match (before.cleared, after.cleared) {
            (Cleared::Reconciled, _) => format!("Unlocked {what}"),
            (_, Cleared::Uncleared) => format!("Marked {what} not cleared"),
            _ => format!("Marked {what} cleared"),
        };
    }
    if same_but(Transaction {
        lines: after.lines.clone(),
        ..before.clone()
    }) && let [Line { category, .. }] = after.lines.as_slice()
        && *category != Counts::Uncategorised
    {
        let bare = Transaction {
            lines: vec![],
            ..before.clone()
        };
        let what = describe(&bare, None, context);
        let account = context
            .budget
            .account(before.account)
            .map_or("", |one| &one.name);
        let what = what
            .strip_suffix(&format!(" in {account}"))
            .unwrap_or(&what)
            .to_owned();
        return format!("Put {what} in {}", place_name(*category, context));
    }
    let what = describe(after, payee, context);
    if before.amount == after.amount {
        format!("Changed {what}")
    } else {
        format!("Changed {what}, it was {}", context.text(before.amount))
    }
}

/// Refuses to make a payment on a loan more than is owed on it.
fn owed_allows(
    before: &Transaction,
    after: &Transaction,
    context: &Context<'_>,
) -> Result<(), Problem> {
    if after.transfer.is_none() {
        return Ok(());
    }
    paying(after.account, after.amount, before.amount, context)
}

/// Refuses a payment on a loan that is more than what is owed, whoever owes it. `amount` is what
/// it does in the account of the loan, and `was` is what it did there before it is changed.
fn paying(account: Id, amount: Money, was: Money, context: &Context<'_>) -> Result<(), Problem> {
    let Some(loan) = context.budget.loan(account) else {
        return Ok(());
    };
    let balance = context.budget.balance(account).working;
    let (pays, was, owed, whose) = if loan.kind == LoanKind::Lent {
        (-amount, -was, balance, "you are owed")
    } else {
        (amount, was, -balance, "you owe")
    };
    let most = owed.or_zero() + was;
    // Money that is borrowed or lent goes the other way.
    if was.is_negative() || pays <= most {
        return Ok(());
    }
    Err(Problem::refused(format!("That is more than {whose}."))
        .next(format!("Enter {} or less.", context.text(most))))
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteTransactionInput {
    /// The number of the transaction.
    pub transaction: Id,
    /// Deletes a reconciled one too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlock: bool,
}

define_write!(
    DELETE_TRANSACTION = delete_transaction(DeleteTransactionInput),
    Delete "/transactions/{transaction}",
    Destructive,
    "Delete a transaction",
    "Takes a transaction out of the budget, both sides when it is a transfer. It can be restored \
     for 30 days, and undone from History at any time."
);

fn delete_transaction(
    input: DeleteTransactionInput,
    context: &Context<'_>,
) -> Result<Plan, Problem> {
    let (one, other) = sides(input.transaction, context)?;
    if one.deleted.is_some() {
        return Err(nothing_to_do("It is deleted already."));
    }
    for side in [Some(&one), other.as_ref()].into_iter().flatten() {
        if side.cleared == Cleared::Reconciled && !input.unlock {
            return Err(locked(context, side));
        }
    }
    let did = format!("Deleted {}", describe(&one, None, context));
    let deleted = Some(context.today);
    Ok(both(one, other, did, |side| Transaction {
        deleted,
        ..side
    }))
}

/// A plan that does the same to a transaction and to the other side of it.
fn both(
    one: Transaction,
    other: Option<Transaction>,
    did: String,
    change: impl Fn(Transaction) -> Transaction,
) -> Plan {
    let (record, month) = (Some(one.id), one.date.month());
    let changes = [Some(one), other]
        .into_iter()
        .flatten()
        .map(|side| Change::replace(side.clone(), change(side)))
        .collect();
    Plan {
        changes,
        did,
        area: Area::Transactions,
        month,
        record,
        notes: Vec::new(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreTransactionInput {
    /// The number of the transaction.
    pub transaction: Id,
}

define_write!(
    RESTORE_TRANSACTION = restore_transaction(RestoreTransactionInput),
    Post "/transactions/{transaction}/restore",
    Write,
    "Restore a transaction",
    "Brings back a transaction that was deleted in the last 30 days, not cleared."
);

fn restore_transaction(
    input: RestoreTransactionInput,
    context: &Context<'_>,
) -> Result<Plan, Problem> {
    let (one, other) = sides(input.transaction, context)?;
    let Some(deleted) = one.deleted else {
        return Err(nothing_to_do("It is not deleted."));
    };
    if context.today.days_since_epoch() - deleted.days_since_epoch() > RESTORE_DAYS {
        return Err(
            Problem::refused(format!("It was deleted more than {RESTORE_DAYS} days ago."))
                .next("Undo the change that deleted it, in History, or add it again."),
        );
    }
    let did = format!("Restored {}", describe(&one, None, context));
    // Not cleared: the account may have been matched to its real balance without it since.
    Ok(both(one, other, did, |side| Transaction {
        deleted: None,
        cleared: Cleared::Uncleared,
        ..side
    }))
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarkClearedInput {
    /// The numbers of the transactions.
    pub transactions: Vec<Id>,
    /// False marks them not cleared.
    #[serde(default = "yes")]
    pub cleared: bool,
}

fn yes() -> bool {
    true
}

define_write!(
    MARK_CLEARED = mark_cleared(MarkClearedInput),
    Post "/transactions/cleared",
    Write,
    "Mark cleared",
    "Marks transactions as in the bank, or not yet, in one change. Reconciled ones are left as \
     they are."
);

fn mark_cleared(input: MarkClearedInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let state = if input.cleared {
        Cleared::Cleared
    } else {
        Cleared::Uncleared
    };
    let mut changes = Vec::new();
    let mut accounts: Vec<Id> = Vec::new();
    let mut locked = 0;
    let mut month = context.this_month();
    let mut seen = std::collections::BTreeSet::new();
    let mut only = None;
    for id in input.transactions {
        if !seen.insert(id) {
            continue;
        }
        let (one, _) = sides(id, context)?;
        not_deleted(&one)?;
        if one.cleared == Cleared::Reconciled {
            locked += 1;
        } else if one.cleared != state {
            if !accounts.contains(&one.account) {
                accounts.push(one.account);
            }
            month = one.date.month();
            only = Some(one.clone());
            changes.push(Change::replace(
                one.clone(),
                Transaction {
                    cleared: state,
                    ..one
                },
            ));
        }
    }
    let word = if input.cleared {
        "cleared"
    } else {
        "not cleared"
    };
    let did = match (changes.len(), only) {
        (0, _) | (_, None) => return Err(nothing_to_do(format!("They are {word} already."))),
        (1, Some(only)) => format!("Marked {} {word}", describe(&only, None, context)),
        (several, _) => {
            let name = |id: &Id| context.budget.account(*id).map_or("", |one| &one.name);
            let names: Vec<_> = accounts.iter().map(name).collect();
            format!("Marked {several} transactions {word} in {}", list(&names))
        }
    };
    let notes = (locked > 0)
        .then(|| {
            let what = count(locked, "transaction is", "transactions are");
            format!("{what} reconciled and stays locked.")
        })
        .into_iter()
        .collect();
    Ok(Plan {
        changes,
        did,
        area: Area::Transactions,
        month,
        record: None,
        notes,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCategoryInput {
    /// The numbers of the transactions.
    pub transactions: Vec<Id>,
    pub category: Named,
}

define_write!(
    SET_CATEGORY = set_category(SetCategoryInput),
    Post "/transactions/category",
    Write,
    "Give a category",
    "Puts transactions in one category, in one change. The ones that are split, and the ones that \
     take no category, are left as they are."
);

fn set_category(input: SetCategoryInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let category = counts(place(context.budget, &input.category)?);
    let name = place_name(category, context);
    let mut changes = Vec::new();
    let mut month = context.this_month();
    let mut seen = std::collections::BTreeSet::new();
    let (mut split, mut without) = (0, 0);
    let mut only = None;
    for id in input.transactions {
        if !seen.insert(id) {
            continue;
        }
        let (one, _) = sides(id, context)?;
        not_deleted(&one)?;
        match one.lines.as_slice() {
            [] => without += 1,
            [line] if line.category == category => {}
            [line] => {
                let lines = vec![Line {
                    category,
                    ..line.clone()
                }];
                let after = Transaction {
                    lines,
                    ..one.clone()
                };
                month = one.date.month();
                only = Some(edited(&one, &after, None, context));
                changes.push(Change::replace(one, after));
            }
            _ => split += 1,
        }
    }
    let did = match (changes.len(), only) {
        (0, _) | (_, None) => {
            return Err(nothing_to_do(format!("None of them can be put in {name}.")));
        }
        (1, Some(only)) => only,
        (several, _) => format!("Put {several} transactions in {name}"),
    };
    let notes = [
        (split, "is split and stays", "are split and stay"),
        (
            without,
            "takes no category and stays",
            "take no category and stay",
        ),
    ]
    .into_iter()
    .filter(|&(number, ..)| number > 0)
    .map(|(number, one, several)| {
        let one = format!("transaction {one}");
        let several = format!("transactions {several}");
        format!("{} as before.", count(number, &one, &several))
    });
    Ok(Plan {
        changes,
        did,
        area: Area::Transactions,
        month,
        record: None,
        notes: notes.collect(),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransferInput {
    /// The account the money leaves.
    pub from: Named,
    /// The account it goes to.
    pub to: Named,
    pub amount: AmountInput,
    /// Today when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<Date>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memo: String,
    /// The category the money comes out of, when it goes to an account beside the budget. A loan
    /// has its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Named>,
    #[serde(default)]
    pub cleared: bool,
}

define_write!(
    TRANSFER = transfer(TransferInput),
    Post "/transfers",
    Write,
    "Transfer",
    "Moves money between two accounts, with both sides linked. Within the budget it takes no \
     category."
);

fn transfer(input: TransferInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let from = the_account(Some(&input.from), context)?;
    let to = the_account(Some(&input.to), context)?;
    if from.id == to.id {
        return Err(Problem::invalid("Choose two different accounts."));
    }
    let amount = input.amount.above_zero(context.format())?;
    let made = Pair {
        from,
        to,
        amount,
        date: input.date.unwrap_or(context.today),
        memo: input.memo.trim(),
        category: input.category.as_ref(),
        cleared: input.cleared,
    }
    .changes(context)?;
    let did = format!(
        "Transferred {} from {} to {}",
        context.text(amount),
        from.name,
        to.name
    );
    Ok(Plan {
        did,
        area: Area::Transactions,
        ..made
    })
}

/// Both sides of a transfer.
pub(super) struct Pair<'a> {
    pub from: &'a Account,
    pub to: &'a Account,
    pub amount: Money,
    pub date: Date,
    pub memo: &'a str,
    pub category: Option<&'a Named>,
    pub cleared: bool,
}

impl Pair<'_> {
    /// The two transactions. The sentence is the caller's.
    pub fn changes(self, context: &Context<'_>) -> Result<Plan, Problem> {
        let budget = context.budget;
        let Self {
            from,
            to,
            amount,
            date,
            ..
        } = self;
        paying(from.id, -amount, Money::ZERO, context)?;
        paying(to.id, amount, Money::ZERO, context)?;
        let crosses = from.on_budget != to.on_budget;
        let category = if !crosses {
            if self.category.is_some() {
                return Err(Problem::invalid(
                    "A transfer between these two accounts takes no category.",
                ));
            }
            None
        } else if let Some(named) = self.category {
            Some(counts(place(budget, named)?))
        } else if to.on_budget {
            Some(Counts::ReadyToAssign)
        } else {
            let own = budget.loan(to.id).and_then(|loan| loan.category);
            Some(own.map_or(Counts::Uncategorised, Counts::Category))
        };
        let mut ids = Ids::new(context);
        let (out, into) = (ids.next(), ids.next());
        let side = |id, other, account: &Account, there: &Account, amount: Money| Transaction {
            id,
            date,
            account: account.id,
            payee: None,
            memo: self.memo.to_owned(),
            amount,
            cleared: if self.cleared {
                Cleared::Cleared
            } else {
                Cleared::Uncleared
            },
            kind: TransactionKind::Normal,
            transfer: Some(Transfer {
                transaction: other,
                account: there.id,
            }),
            deleted: None,
            lines: match category {
                Some(category) if account.on_budget => {
                    vec![Line {
                        category,
                        amount,
                        memo: String::new(),
                    }]
                }
                _ => vec![],
            },
        };
        Ok(Plan {
            changes: vec![
                Change::new(side(out, into, from, to, -amount)),
                Change::new(side(into, out, to, from, amount)),
            ],
            did: String::new(),
            area: Area::Transactions,
            month: date.month(),
            record: Some(out),
            notes: Vec::new(),
        })
    }
}
