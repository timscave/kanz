//! What a budget is made of: the records a person changes, one by one.
//!
//! Everything else (balances, months, monthly amounts) is worked out from these.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Counts, Date, DateFormat, Format, Money, Month, NumberFormat, Target, Weekday};

/// The number of a record. No two records of a budget share one, whatever they are, and a number is
/// never used again.
pub type Id = i64;

macro_rules! texts {
    ($(#[$meta:meta])* $name:ident { $($(#[$inner:meta])* $variant:ident),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        pub enum $name { $($(#[$inner])* $variant),* }
    };
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Settings {
    /// The three letters of the currency, such as MAD.
    pub currency: String,
    pub numbers: NumberFormat,
    pub dates: DateFormat,
    pub week_starts: Weekday,
    /// The first month of the budget.
    pub began: Month,
}

impl Settings {
    /// There is one record of settings, and this is its number.
    pub const ID: Id = 1;

    pub fn format(&self) -> Format {
        Format {
            numbers: self.numbers,
            dates: self.dates,
        }
    }
}

texts! {
    AccountKind { Cash, Current, Savings, Loan }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Account {
    pub id: Id,
    pub name: String,
    pub kind: AccountKind,
    /// Whether its money is in the budget. A loan is followed beside it. Never changes.
    pub on_budget: bool,
    pub position: i64,
    pub closed: bool,
    /// The day it was added.
    pub added: Date,
    /// The day it last matched the real balance.
    pub reconciled: Option<Date>,
    /// The balance it matched that day. A budget of 0.1.0 did not keep it.
    pub matched: Option<Money>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Group {
    pub id: Id,
    pub name: String,
    /// Its colour on every screen, as `#3B5BC0`.
    pub colour: String,
    pub position: i64,
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Category {
    pub id: Id,
    pub group: Id,
    pub name: String,
    pub position: i64,
    pub hidden: bool,
    /// Its place among the pinned categories of Home; `None` when it is not one.
    pub pinned: Option<i64>,
    pub note: String,
}

texts! {
    TargetKind {
        Monthly,
        Refill,
        ByDate,
        /// Pays a loan off by a date.
        PayOff,
        /// The payment of a loan, every month.
        Payment,
    }
}

/// The target of a category. Its number is the category's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CategoryTarget {
    pub category: Id,
    pub kind: TargetKind,
    /// Zero for the kinds that follow a loan.
    pub amount: Money,
    pub by: Option<Month>,
    pub yearly: bool,
    pub loan: Option<Id>,
    pub paused: bool,
    /// The month it was set.
    pub since: Month,
}

impl CategoryTarget {
    /// The rule it stands for. `loan` is the loan it names; without it there is nothing to ask for.
    pub fn rule(&self, loan: Option<&Loan>) -> Option<Target> {
        Some(match self.kind {
            TargetKind::Monthly => Target::Monthly {
                amount: self.amount,
            },
            TargetKind::Refill => Target::Refill {
                amount: self.amount,
            },
            TargetKind::ByDate => Target::ByDate {
                amount: self.amount,
                by: self.by?,
                yearly: self.yearly,
            },
            TargetKind::PayOff => Target::PayOff { by: self.by? },
            TargetKind::Payment => Target::Monthly {
                amount: loan?.payment,
            },
        })
    }
}

texts! {
    LoanKind {
        /// With a rate and a payment.
        Interest,
        /// Without interest, paid back as it comes or by a date.
        Flexible,
        /// Money lent to someone.
        Lent,
    }
}

/// The terms of a loan. Its number is its account's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Loan {
    pub account: Id,
    pub kind: LoanKind,
    pub original: Money,
    /// A year's, in basis points: 650 is 6.5%.
    pub rate: u32,
    /// What is paid each month; zero when nothing is set.
    pub payment: Money,
    /// The day of the month it is paid.
    pub payment_day: Option<u8>,
    /// The category its payments are taken from.
    pub category: Option<Id>,
    /// Who it is owed to, or by.
    pub who: String,
    /// The last month whose interest was added.
    pub interest_through: Option<Month>,
}

/// What was assigned to a category in a month. No record means nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Assignment {
    pub month: Month,
    pub category: Id,
    pub amount: Money,
}

impl Assignment {
    /// The number of the assignment of a category in a month.
    pub fn id(category: Id, month: Month) -> Id {
        category * 100_000 + Id::from(month.year()) * 12 + Id::from(month.number()) - 1
    }
}

/// What a person wrote about a month.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Note {
    pub month: Month,
    pub text: String,
}

texts! {
    TransactionKind {
        Normal,
        /// The balance an account began with.
        Opening,
        /// Makes an account match its real balance.
        Adjustment,
        /// Interest added to a loan.
        Interest,
    }
}

/// One part of a transaction, and where it counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Line {
    /// A category, [`READY_TO_ASSIGN`] for income, or nothing yet.
    #[serde(with = "category_number")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<Id>"))]
    pub category: Counts<Id>,
    pub amount: Money,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memo: String,
}

/// The number that stands for Ready to assign where a category is named.
pub const READY_TO_ASSIGN: Id = 0;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Transaction {
    pub id: Id,
    pub date: Date,
    pub account: Id,
    /// What it is called, in the words of the person. Empty when nothing was typed.
    pub title: String,
    /// Below zero when money leaves the account.
    pub amount: Money,
    pub kind: TransactionKind,
    /// The other side of a transfer.
    pub transfer: Option<Transfer>,
    /// The day it was deleted. A deleted transaction counts nowhere and can be restored.
    pub deleted: Option<Date>,
    /// Where it counts in the budget: one line, or several that add up to the amount. None in an
    /// account beside the budget, and none for a transfer between two accounts of the budget.
    pub lines: Vec<Line>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Transfer {
    /// The transaction on the other side.
    pub transaction: Id,
    /// The account on the other side.
    pub account: Id,
}

impl Transaction {
    pub fn needs_category(&self) -> bool {
        self.deleted.is_none()
            && self
                .lines
                .iter()
                .any(|line| line.category == Counts::Uncategorised)
    }
}

/// Where a line counts, as one number: 0 for Ready to assign, nothing when it needs a category.
pub fn to_number(counts: Counts<Id>) -> Option<Id> {
    match counts {
        Counts::ReadyToAssign => Some(READY_TO_ASSIGN),
        Counts::Category(id) => Some(id),
        Counts::Uncategorised => None,
    }
}

pub fn from_number(number: Option<Id>) -> Counts<Id> {
    match number {
        Some(READY_TO_ASSIGN) => Counts::ReadyToAssign,
        Some(id) => Counts::Category(id),
        None => Counts::Uncategorised,
    }
}

mod category_number {
    use super::*;

    pub fn serialize<S: Serializer>(counts: &Counts<Id>, serializer: S) -> Result<S::Ok, S::Error> {
        to_number(*counts).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Counts<Id>, D::Error> {
        Option::deserialize(deserializer).map(from_number)
    }
}

/// A record before and after it changed. Without a before it is new, without an after it is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Delta<T> {
    pub before: Option<T>,
    pub after: Option<T>,
}

/// A kind of record, with its number.
pub trait Record: Clone + PartialEq {
    fn id(&self) -> Id;
    fn change(delta: Delta<Self>) -> Change;
}

macro_rules! records {
    ($($name:ident $kind:ty, |$record:ident| $id:expr;)*) => {
        /// The kinds of record.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        pub enum Entity { $($name),* }

        impl Entity {
            pub const ALL: &[Self] = &[$(Self::$name),*];
        }

        /// One record that changed.
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(tag = "entity", rename_all = "snake_case")]
        pub enum Change { $($name(Delta<$kind>)),* }

        impl Change {
            pub fn entity(&self) -> Entity {
                match self { $(Self::$name(_) => Entity::$name),* }
            }

            /// The number of the record.
            pub fn id(&self) -> Id {
                match self {
                    $(Self::$name(delta) => {
                        delta.after.as_ref().or(delta.before.as_ref()).map_or(0, Record::id)
                    })*
                }
            }

            /// The change that takes this one back.
            pub fn inverse(self) -> Self {
                match self {
                    $(Self::$name(Delta { before, after }) => {
                        Self::$name(Delta { before: after, after: before })
                    })*
                }
            }

            pub fn changes_nothing(&self) -> bool {
                match self { $(Self::$name(delta) => delta.before == delta.after),* }
            }
        }

        $(impl Record for $kind {
            fn id(&self) -> Id {
                let $record = self;
                $id
            }
            fn change(delta: Delta<Self>) -> Change {
                Change::$name(delta)
            }
        })*
    };
}
records! {
    Settings Settings, |_one| Settings::ID;
    Account Account, |account| account.id;
    Group Group, |group| group.id;
    Category Category, |category| category.id;
    Loan Loan, |loan| loan.account;
    Target CategoryTarget, |target| target.category;
    Assignment Assignment, |assignment| Assignment::id(assignment.category, assignment.month);
    Note Note, |note| Id::from(note.month.year()) * 12 + Id::from(note.month.number()) - 1;
    Transaction Transaction, |transaction| transaction.id;
}

impl Change {
    pub fn new<T: Record>(record: T) -> Self {
        T::change(Delta {
            before: None,
            after: Some(record),
        })
    }

    pub fn replace<T: Record>(before: T, after: T) -> Self {
        T::change(Delta {
            before: Some(before),
            after: Some(after),
        })
    }

    pub fn remove<T: Record>(record: T) -> Self {
        T::change(Delta {
            before: Some(record),
            after: None,
        })
    }
}
