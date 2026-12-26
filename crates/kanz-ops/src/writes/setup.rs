//! The accounts, groups and categories of a budget, its settings and its start.

use kanz_core::{
    Account, AccountKind, Budget, Category, CategoryTarget, Change, Counts, DateFormat, Entity,
    Group, Id, Line, Loan, LoanKind, Money, Month, NumberFormat, Settings, TargetKind, Transaction,
    TransactionKind, Weekday, fold,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Exact, Ids, LoanTerms, count, define_write, exact_account, exact_amount, exact_category,
    exact_group, when_given,
};
use crate::{
    AmountInput, Area, Code, Context, Named, Plan, Problem, Which, account, category, group,
};

/// The colours of groups, in the order new ones take them.
const COLOURS: [&str; 12] = [
    "#3B5BC0", "#BC4A22", "#0C787C", "#C2408A", "#3E8A3A", "#5A6B7C", "#7C8A1E", "#8F6716",
    "#1F8FC4", "#8E3A9D", "#D18A00", "#6E56D6",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Makes one: `name`, and what the kind needs.
    Add,
    /// Gives it the new `name`.
    Rename,
    /// Puts an account, a group or a category at a `position` or in another `group`.
    Move,
    /// Hides a group or a category from lists and suggestions.
    Hide,
    /// Shows it again.
    Show,
    /// Gives a group another `colour`.
    Recolour,
    /// Closes an account that holds nothing.
    Close,
    /// Opens a closed account again.
    Reopen,
    /// Removes it. What it holds goes `into` another.
    Delete,
    /// Makes one of two categories: `target` goes `into` the other.
    Merge,
}

/// What an action is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Account,
    Group,
    Category,
}

/// A place in a list, counted from 0.
pub type Position = u32;

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManageSetupInput {
    pub action: Action,
    pub what: What,
    /// The one to change, by name or number. Not for `add`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Named>,
    /// The name of a new one, or the new name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The group of a category.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Named>,
    /// Its place among the others, from 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    /// The colour of a group, as #3B5BC0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// Where the content of a deleted or merged one goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<Named>,
    /// The kind of a new account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<AccountKind>,
    /// What is in a new account today. For a loan, what is still owed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<AmountInput>,
    /// False follows a new account beside the budget. A loan always is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_budget: Option<bool>,
    /// The terms of a new loan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loan: Option<LoanTerms>,
}

define_write!(
    MANAGE_SETUP = manage_setup(ManageSetupInput),
    Post "/setup",
    Write,
    "Change the setup",
    "Adds, renames, moves, hides, closes, deletes or merges accounts, groups and categories, \
     one at a time. Deleting a category moves its transactions and its money to another."
);

impl Exact for ManageSetupInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        let is_new = self.action == Action::Add;
        let is_new_account = is_new && self.what == What::Account;
        let one = match self.what {
            What::Account => exact_account,
            What::Group => exact_group,
            What::Category => exact_category,
        };
        let is_put_in_a_group =
            self.what == What::Category && matches!(self.action, Action::Add | Action::Move);
        let leaves_something = matches!(self.action, Action::Delete | Action::Merge);
        let loan = self.loan.filter(|_| is_new_account);
        Ok(Self {
            target: when_given(self.target.as_ref().filter(|_| !is_new), one, context)?,
            group: when_given(
                self.group.as_ref().filter(|_| is_put_in_a_group),
                exact_group,
                context,
            )?,
            into: when_given(
                self.into.as_ref().filter(|_| leaves_something),
                one,
                context,
            )?,
            balance: when_given(
                self.balance.as_ref().filter(|_| is_new_account),
                exact_amount,
                context,
            )?,
            loan: loan.map(|terms| terms.exact(context)).transpose()?,
            ..self
        })
    }
}

fn manage_setup(input: ManageSetupInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let mut ids = Ids::new(context);
    let (changes, did, record) = match (input.action, input.what) {
        (Action::Add, What::Account) => add_account(&input, context, &mut ids)?,
        (Action::Add, What::Group) => {
            let new = new_group(context, name(&input)?, input.colour.as_deref(), &mut ids)?;
            let did = format!("Added the group {}", new.name);
            let id = new.id;
            (vec![Change::new(new)], did, id)
        }
        (Action::Add, What::Category) => {
            let named = input
                .group
                .as_ref()
                .ok_or_else(|| Problem::invalid("Name the group."))?;
            let within = group(context.budget, named)?;
            let new = new_category(context, within, name(&input)?, &mut ids)?;
            let did = format!("Added the category {} in {}", new.name, within.name);
            let id = new.id;
            (vec![Change::new(new)], did, id)
        }
        (action, what) => {
            let named = input
                .target
                .as_ref()
                .ok_or_else(|| Problem::invalid("Name the one to change as `target`."))?;
            let budget = context.budget;
            match what {
                What::Account => change_account(action, &input, account(budget, named)?, context)?,
                What::Group => change_group(action, &input, group(budget, named)?, context)?,
                What::Category => {
                    change_category(action, &input, category(budget, named)?, context)?
                }
            }
        }
    };
    if changes.iter().all(Change::changes_nothing) {
        return Err(Problem::nothing_to_do("Nothing changes."));
    }
    Ok(Plan {
        changes,
        did,
        area: if input.what == What::Account {
            Area::Accounts
        } else {
            Area::Budget
        },
        month: context.this_month(),
        record: Some(record),
        notes: Vec::new(),
    })
}

/// The changes, the sentence and the record.
type Done = (Vec<Change>, String, Id);

fn name(input: &ManageSetupInput) -> Result<&str, Problem> {
    input
        .name
        .as_deref()
        .ok_or_else(|| Problem::invalid("Give it a name."))
}

/// Another one of its kind that has a name, by its number. A category shares its names with those of its
/// group alone.
fn another_called(
    budget: &Budget,
    what: What,
    name: &str,
    within: Option<Id>,
    except: Option<Id>,
) -> Option<Id> {
    let typed = fold(name);
    let has_it = |id: Id, other: &str| Some(id) != except && fold(other) == typed;
    match what {
        What::Account => (budget.accounts().iter())
            .find(|one| has_it(one.id, &one.name))
            .map(|one| one.id),
        What::Group => (budget.groups().iter())
            .find(|one| has_it(one.id, &one.name))
            .map(|one| one.id),
        What::Category => (budget.categories().iter())
            .find(|one| Some(one.group) == within && has_it(one.id, &one.name))
            .map(|one| one.id),
    }
}

/// The group or the category that has the name which a new one was to get, so that the new one is refused.
/// Two people can each make the same one: see R28 in `docs/architecture/sync.md`.
pub fn namesake(input: &ManageSetupInput, budget: &Budget) -> Option<(Entity, Id)> {
    let name = input.name.as_deref()?;
    let (entity, within) = match (input.action, input.what) {
        (Action::Add, What::Group) => (Entity::Group, None),
        (Action::Add, What::Category) => {
            let within = group(budget, input.group.as_ref()?).ok()?;
            (Entity::Category, Some(within.id))
        }
        _ => return None,
    };
    Some((
        entity,
        another_called(budget, input.what, name, within, None)?,
    ))
}

/// A name, trimmed, that no other one of its kind has.
fn free_name(
    context: &Context<'_>,
    what: What,
    name: &str,
    within: Option<Id>,
    except: Option<Id>,
) -> Result<String, Problem> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(Problem::invalid(match what {
            What::Account => "Give the account a name.",
            What::Group => "Give the group a name.",
            What::Category => "Give the category a name.",
        }));
    }
    if fold(&name) == "ready to assign" {
        return Err(Problem::invalid(
            "Ready to assign is taken. Choose another name.",
        ));
    }
    if another_called(context.budget, what, &name, within, except).is_some() {
        return Err(
            Problem::refused(format!("There is one called {name} already."))
                .next("Choose another name."),
        );
    }
    Ok(name)
}

fn new_group(
    context: &Context<'_>,
    name: &str,
    colour: Option<&str>,
    ids: &mut Ids,
) -> Result<Group, Problem> {
    let groups = context.budget.groups();
    let used = |colour: &str| groups.iter().filter(|group| group.colour == colour).count();
    Ok(Group {
        id: ids.next(),
        name: free_name(context, What::Group, name, None, None)?,
        colour: match colour {
            Some(colour) => read_colour(colour)?,
            None => COLOURS
                .into_iter()
                .min_by_key(|one| used(one))
                .unwrap_or(COLOURS[0])
                .into(),
        },
        position: groups.last().map_or(0, |last| last.position + 1),
        hidden: false,
    })
}

fn read_colour(colour: &str) -> Result<String, Problem> {
    let digits = colour.strip_prefix('#').unwrap_or(colour);
    if digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(format!("#{}", digits.to_ascii_uppercase()))
    } else {
        Err(Problem::invalid(format!("\"{colour}\" is not a colour."))
            .next("Write it like #3B5BC0."))
    }
}

pub(super) fn new_category(
    context: &Context<'_>,
    group: &Group,
    name: &str,
    ids: &mut Ids,
) -> Result<Category, Problem> {
    let last = context
        .budget
        .categories()
        .into_iter()
        .rfind(|one| one.group == group.id);
    Ok(Category {
        id: ids.next(),
        group: group.id,
        name: free_name(context, What::Category, name, Some(group.id), None)?,
        position: last.map_or(0, |last| last.position + 1),
        hidden: false,
        pinned: None,
        note: String::new(),
    })
}

fn add_account(
    input: &ManageSetupInput,
    context: &Context<'_>,
    ids: &mut Ids,
) -> Result<Done, Problem> {
    let kind = match (input.kind, &input.loan) {
        (Some(kind), None) => kind,
        (_, Some(_)) => AccountKind::Loan,
        (None, None) => return Err(Problem::invalid("Say what kind of account it is.")),
    };
    let balance = match &input.balance {
        Some(balance) => balance.read(context.format())?,
        None => Money::ZERO,
    };
    let on_budget = kind != AccountKind::Loan && input.on_budget.unwrap_or(true);
    let mut changes =
        new_account(context, name(input)?, kind, on_budget, ids).map(|one| vec![one])?;
    let Some(Change::Account(delta)) = changes.first() else {
        unreachable!("an account")
    };
    let account = delta.after.clone().expect("a new account");
    let mut opening = balance;
    if kind == AccountKind::Loan {
        let owed = balance.abs();
        let terms = input.loan.clone().unwrap_or_default();
        let loan = Loan {
            account: account.id,
            kind: LoanKind::Flexible,
            original: owed,
            rate: 0,
            payment: Money::ZERO,
            payment_day: None,
            category: None,
            who: String::new(),
            // The balance of today has the interest of this month in it.
            interest_through: Some(context.this_month()),
        };
        let loan = terms.over(loan, context)?;
        opening = if loan.kind == LoanKind::Lent {
            owed
        } else {
            -owed
        };
        let own = loan.category;
        let pays = loan.kind == LoanKind::Interest && loan.payment.is_positive();
        changes.push(Change::new(loan));
        if pays && let Some(category) = own.filter(|&id| context.budget.target(id).is_none()) {
            changes.push(Change::new(CategoryTarget {
                category,
                kind: TargetKind::Payment,
                amount: Money::ZERO,
                by: None,
                yearly: false,
                loan: Some(account.id),
                paused: false,
                since: context.this_month(),
            }));
        }
    }
    changes.extend(open_with(context, &account, opening, ids));
    let did = format!(
        "Added the account {}, with {}",
        account.name,
        context.text(opening)
    );
    Ok((changes, did, account.id))
}

fn new_account(
    context: &Context<'_>,
    name: &str,
    kind: AccountKind,
    on_budget: bool,
    ids: &mut Ids,
) -> Result<Change, Problem> {
    Ok(Change::new(Account {
        id: ids.next(),
        name: free_name(context, What::Account, name, None, None)?,
        kind,
        on_budget,
        position: context
            .budget
            .accounts()
            .last()
            .map_or(0, |last| last.position + 1),
        closed: false,
        added: context.today,
        reconciled: None,
        matched: None,
    }))
}

/// The transaction that puts in an account what was in it when it was added.
fn open_with(
    context: &Context<'_>,
    account: &Account,
    amount: Money,
    ids: &mut Ids,
) -> Option<Change> {
    (!amount.is_zero()).then(|| {
        Change::new(Transaction {
            id: ids.next(),
            date: context.today,
            account: account.id,
            title: String::new(),
            amount,
            kind: TransactionKind::Opening,
            transfer: None,
            deleted: None,
            lines: if account.on_budget {
                vec![Line {
                    category: Counts::ReadyToAssign,
                    amount,
                    memo: String::new(),
                }]
            } else {
                vec![]
            },
        })
    })
}

fn not_for(action: Action, what: &str) -> Problem {
    let action = serde_json::to_value(action).ok();
    let action = action
        .as_ref()
        .and_then(|word| word.as_str())
        .unwrap_or("that")
        .to_owned();
    Problem::invalid(format!("`{action}` is not something {what} can do."))
}

/// The positions of a list after one of its members moved.
fn reordered<T: Clone>(
    others: &[&T],
    moved: T,
    position: Option<Position>,
    place: impl Fn(&T, i64) -> T,
) -> Vec<(T, T)> {
    let at = position
        .and_then(|position| usize::try_from(position).ok())
        .unwrap_or(others.len())
        .min(others.len());
    let mut order: Vec<T> = others.iter().map(|&one| one.clone()).collect();
    order.insert(at, moved);
    order
        .into_iter()
        .zip(0..)
        .map(|(one, position)| {
            let after = place(&one, position);
            (one, after)
        })
        .collect()
}

fn change_account(
    action: Action,
    input: &ManageSetupInput,
    before: &Account,
    context: &Context<'_>,
) -> Result<Done, Problem> {
    let (budget, id) = (context.budget, before.id);
    let old = &before.name;
    let replace =
        |after: Account, did: String| Ok((vec![Change::replace(before.clone(), after)], did, id));
    match action {
        Action::Rename => {
            let name = free_name(context, What::Account, name(input)?, None, Some(id))?;
            let did = format!("Renamed {old} to {name}");
            replace(
                Account {
                    name,
                    ..before.clone()
                },
                did,
            )
        }
        Action::Close => {
            let balance = budget.balance(id);
            if !balance.is_zero() {
                return Err(Problem::refused(format!(
                    "{old} still holds {}.",
                    context.text(balance)
                ))
                .next("Bring it to zero with a transfer or an adjustment, then close it."));
            }
            replace(
                Account {
                    closed: true,
                    ..before.clone()
                },
                format!("Closed {old}"),
            )
        }
        Action::Reopen => replace(
            Account {
                closed: false,
                ..before.clone()
            },
            format!("Reopened {old}"),
        ),
        Action::Move => {
            let others: Vec<_> = budget
                .accounts()
                .into_iter()
                .filter(|one| one.id != id)
                .collect();
            let changes = reordered(&others, before.clone(), input.position, |one, position| {
                Account {
                    position,
                    ..one.clone()
                }
            })
            .into_iter()
            .filter(|(before, after)| before != after)
            .map(|(before, after)| Change::replace(before, after))
            .collect();
            Ok((changes, format!("Moved {old} in the list of accounts"), id))
        }
        Action::Delete => {
            if budget.is_used(id) {
                return Err(Problem::refused(format!("{old} has transactions."))
                    .next("Close it instead: its history stays."));
            }
            let mut changes: Vec<_> = budget
                .targets()
                .filter(|target| target.loan == Some(id))
                .map(|target| Change::remove(target.clone()))
                .collect();
            changes.extend(budget.loan(id).cloned().map(Change::remove));
            changes.push(Change::remove(before.clone()));
            Ok((changes, format!("Deleted the account {old}"), id))
        }
        _ => Err(not_for(action, "an account")),
    }
}

fn change_group(
    action: Action,
    input: &ManageSetupInput,
    before: &Group,
    context: &Context<'_>,
) -> Result<Done, Problem> {
    let (budget, id) = (context.budget, before.id);
    let old = &before.name;
    let replace =
        |after: Group, did: String| Ok((vec![Change::replace(before.clone(), after)], did, id));
    match action {
        Action::Rename => {
            let name = free_name(context, What::Group, name(input)?, None, Some(id))?;
            let did = format!("Renamed {old} to {name}");
            replace(
                Group {
                    name,
                    ..before.clone()
                },
                did,
            )
        }
        Action::Recolour => {
            let colour = input
                .colour
                .as_deref()
                .ok_or_else(|| Problem::invalid("Give a colour."))?;
            let colour = read_colour(colour)?;
            replace(
                Group {
                    colour,
                    ..before.clone()
                },
                format!("Changed the colour of {old}"),
            )
        }
        Action::Hide => replace(
            Group {
                hidden: true,
                ..before.clone()
            },
            format!("Hid {old}"),
        ),
        Action::Show => replace(
            Group {
                hidden: false,
                ..before.clone()
            },
            format!("Showed {old} again"),
        ),
        Action::Move => {
            let others: Vec<_> = budget
                .groups()
                .into_iter()
                .filter(|one| one.id != id)
                .collect();
            let changes = reordered(&others, before.clone(), input.position, |one, position| {
                Group {
                    position,
                    ..one.clone()
                }
            })
            .into_iter()
            .filter(|(before, after)| before != after)
            .map(|(before, after)| Change::replace(before, after))
            .collect();
            Ok((changes, format!("Moved the group {old}"), id))
        }
        Action::Delete => {
            let members: Vec<_> = budget
                .categories()
                .into_iter()
                .filter(|one| one.group == id)
                .collect();
            let mut changes = Vec::new();
            let mut did = format!("Deleted the group {old}");
            if !members.is_empty() {
                let Some(into) = &input.into else {
                    return Err(Problem::refused(format!(
                        "{old} has {}.",
                        count(members.len(), "category", "categories")
                    ))
                    .next("Say which group they go into."));
                };
                let into = group(budget, into)?;
                if into.id == id {
                    return Err(Problem::invalid("Choose another group."));
                }
                let last = budget
                    .categories()
                    .into_iter()
                    .rfind(|one| one.group == into.id);
                let first = last.map_or(0, |last| last.position + 1);
                for (member, position) in members.into_iter().zip(first..) {
                    let after = Category {
                        group: into.id,
                        position,
                        ..member.clone()
                    };
                    changes.push(Change::replace(member.clone(), after));
                }
                did = format!(
                    "{did}, its {} went into {}",
                    count(changes.len(), "category", "categories"),
                    into.name
                );
            }
            changes.push(Change::remove(before.clone()));
            Ok((changes, did, id))
        }
        _ => Err(not_for(action, "a group")),
    }
}

fn change_category(
    action: Action,
    input: &ManageSetupInput,
    before: &Category,
    context: &Context<'_>,
) -> Result<Done, Problem> {
    let (budget, id) = (context.budget, before.id);
    let old = &before.name;
    let replace =
        |after: Category, did: String| Ok((vec![Change::replace(before.clone(), after)], did, id));
    match action {
        Action::Rename => {
            let group = Some(before.group);
            let name = free_name(context, What::Category, name(input)?, group, Some(id))?;
            let did = format!("Renamed {old} to {name}");
            replace(
                Category {
                    name,
                    ..before.clone()
                },
                did,
            )
        }
        Action::Hide => replace(
            Category {
                hidden: true,
                pinned: None,
                ..before.clone()
            },
            format!("Hid {old}"),
        ),
        Action::Show => replace(
            Category {
                hidden: false,
                ..before.clone()
            },
            format!("Showed {old} again"),
        ),
        Action::Move => {
            let into = match &input.group {
                Some(named) => group(budget, named)?,
                None => budget
                    .group(before.group)
                    .ok_or_else(|| Problem::invalid("The group is not there."))?,
            };
            free_name(context, What::Category, old, Some(into.id), Some(id))?;
            let others: Vec<_> = budget
                .categories()
                .into_iter()
                .filter(|one| one.group == into.id && one.id != id)
                .collect();
            let changes = reordered(&others, before.clone(), input.position, |one, position| {
                Category {
                    group: into.id,
                    position,
                    ..one.clone()
                }
            })
            .into_iter()
            .filter(|(before, after)| before != after)
            .map(|(before, after)| Change::replace(before, after))
            .collect();
            let did = if into.id == before.group {
                format!("Moved {old} in {}", into.name)
            } else {
                format!("Moved {old} to the group {}", into.name)
            };
            Ok((changes, did, id))
        }
        Action::Delete | Action::Merge => delete_category(action, input, before, context),
        _ => Err(not_for(action, "a category")),
    }
}

/// Removes a category. Its transactions, what was assigned to it and the loan it pays go into
/// another one; its target goes with it.
fn delete_category(
    action: Action,
    input: &ManageSetupInput,
    before: &Category,
    context: &Context<'_>,
) -> Result<Done, Problem> {
    let (budget, id) = (context.budget, before.id);
    let old = &before.name;
    let assigned: Vec<(Month, Money)> = budget
        .category_months(id)
        .filter(|(_, cell)| !cell.assigned.is_zero())
        .map(|(month, cell)| (month, cell.assigned))
        .collect();
    let loans: Vec<_> = budget
        .loans()
        .filter(|loan| loan.category == Some(id))
        .collect();
    let holds = budget.is_used(id) || !assigned.is_empty() || !loans.is_empty();
    let into = input
        .into
        .as_ref()
        .map(|named| category(budget, named))
        .transpose()?;
    if into.is_some_and(|into| into.id == id) {
        return Err(Problem::invalid("Choose another category."));
    }
    let mut changes: Vec<_> = budget
        .target(id)
        .cloned()
        .map(Change::remove)
        .into_iter()
        .collect();
    let mut did = format!("Deleted the category {old}");
    if let Some(into) = into {
        let mut moved = 0;
        for one in context.select(Which::Naming(id))? {
            let mut after = one.clone();
            for line in &mut after.lines {
                if line.category == Counts::Category(id) {
                    line.category = Counts::Category(into.id);
                }
            }
            moved += 1;
            changes.push(Change::replace(one, after));
        }
        for (month, amount) in assigned {
            let there = budget
                .kept(into.id, month)
                .map_or(Money::ZERO, |cell| cell.assigned);
            changes.extend(budget.assignment(id, month, Money::ZERO));
            changes.extend(budget.assignment(into.id, month, there + amount));
        }
        for loan in loans {
            let after = Loan {
                category: Some(into.id),
                ..loan.clone()
            };
            changes.push(Change::replace(loan.clone(), after));
        }
        did = if action == Action::Merge {
            format!("Merged {old} into {}", into.name)
        } else {
            let what = count(moved, "transaction", "transactions");
            format!("{did}, its money and {what} went into {}", into.name)
        };
    } else if holds {
        return Err(
            Problem::refused(format!("{old} has transactions or money."))
                .next("Say which category they go into, or hide it."),
        );
    }
    changes.push(Change::remove(before.clone()));
    Ok((changes, did, id))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateSettingsInput {
    /// The three letters of the currency, such as MAD.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<NumberFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dates: Option<DateFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub week_starts: Option<Weekday>,
}

define_write!(
    UPDATE_SETTINGS = update_settings(UpdateSettingsInput),
    Patch "/settings",
    Write,
    "Change the settings",
    "Changes the currency, how numbers and dates are written, or the first day of the week. \
     Amounts themselves never change."
);

impl Exact for UpdateSettingsInput {
    fn exact(self, _: &Context<'_>) -> Result<Self, Problem> {
        Ok(self)
    }
}

fn update_settings(input: UpdateSettingsInput, context: &Context<'_>) -> Result<Plan, Problem> {
    let before = context.settings()?.clone();
    let after = settings(&input, before.clone())?;
    if before == after {
        return Err(Problem::nothing_to_do("Nothing changes."));
    }
    let parts: Vec<_> = [
        (before.currency != after.currency, "the currency"),
        (before.numbers != after.numbers, "how numbers are written"),
        (before.dates != after.dates, "how dates are written"),
        (
            before.week_starts != after.week_starts,
            "the first day of the week",
        ),
    ]
    .into_iter()
    .filter_map(|(changed, what)| changed.then_some(what))
    .collect();
    let did = format!("Changed {}", super::list(&parts));
    Ok(Plan::budget(
        context.this_month(),
        did,
        vec![Change::replace(before, after)],
    ))
}

fn settings(input: &UpdateSettingsInput, now: Settings) -> Result<Settings, Problem> {
    let currency = match &input.currency {
        Some(currency) => {
            let currency = currency.trim().to_uppercase();
            if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
                return Err(Problem::invalid(
                    "A currency has three letters, such as MAD.",
                ));
            }
            currency
        }
        None => now.currency,
    };
    Ok(Settings {
        currency,
        numbers: input.numbers.unwrap_or(now.numbers),
        dates: input.dates.unwrap_or(now.dates),
        week_starts: input.week_starts.unwrap_or(now.week_starts),
        began: now.began,
    })
}

/// The first account of a budget.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FirstAccount {
    pub name: String,
    /// A current account when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<AccountKind>,
    /// What is in it today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<AmountInput>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartBudgetInput {
    /// The three letters of the currency, such as MAD.
    pub currency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<NumberFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dates: Option<DateFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub week_starts: Option<Weekday>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<FirstAccount>,
}

define_write!(
    START_BUDGET = start_budget(StartBudgetInput),
    Post "/start",
    Write,
    "Start the budget",
    "Sets up a new budget: the currency, the formats and the first account. Only once, before \
     anything else."
);

impl Exact for StartBudgetInput {
    fn exact(self, context: &Context<'_>) -> Result<Self, Problem> {
        // Typed in the format that is chosen with it.
        let format = self.settings(context)?.format();
        let account = match self.account {
            Some(first) => Some(FirstAccount {
                balance: match &first.balance {
                    Some(balance) => Some(balance.exact(format)?),
                    None => None,
                },
                ..first
            }),
            None => None,
        };
        Ok(Self { account, ..self })
    }
}

impl StartBudgetInput {
    fn settings(&self, context: &Context<'_>) -> Result<Settings, Problem> {
        settings(
            &UpdateSettingsInput {
                currency: Some(self.currency.clone()),
                numbers: self.numbers,
                dates: self.dates,
                week_starts: self.week_starts,
            },
            Settings {
                currency: String::new(),
                numbers: NumberFormat::default(),
                dates: DateFormat::default(),
                week_starts: Weekday::Monday,
                began: context.this_month(),
            },
        )
    }
}

fn start_budget(input: StartBudgetInput, context: &Context<'_>) -> Result<Plan, Problem> {
    if context.budget.settings().is_some() {
        return Err(
            Problem::new(Code::Refused, "The budget has started already.").next(
                "Change its formats with `update_settings`, and add accounts with `manage_setup`.",
            ),
        );
    }
    let new = input.settings(context)?;
    let format = new.format();
    let mut changes = vec![Change::new(new)];
    let mut ids = Ids::new(context);
    if let Some(first) = &input.account {
        let kind = first.kind.unwrap_or(AccountKind::Current);
        if kind == AccountKind::Loan {
            return Err(Problem::invalid("Start with an account that holds money."));
        }
        let balance = match &first.balance {
            Some(balance) => balance.read(format)?,
            None => Money::ZERO,
        };
        let change = new_account(context, &first.name, kind, true, &mut ids)?;
        if let Change::Account(delta) = &change
            && let Some(account) = delta.after.clone()
        {
            changes.push(change);
            changes.extend(open_with(context, &account, balance, &mut ids));
        }
    }
    Ok(Plan::budget(
        context.this_month(),
        "Started the budget".to_owned(),
        changes,
    ))
}
