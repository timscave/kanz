//! The budget rules. Pure: no I/O, no clock, no database.

mod amount;
mod budget;
mod date;
mod fold;
mod format;
mod loan;
mod money;
mod records;
mod report;
mod state;
mod target;

pub use amount::{AmountError, read_amount};
pub use budget::{
    CategoryMonth, Counts, Identity, MonthFlow, Months, ReadyToAssign, ready_to_assign, work_out,
};
pub use date::{Date, Month, NotADate, Weekday};
pub use fold::fold;
pub use format::{
    DateFormat, Format, NumberFormat, day_and_month, history_day, list_day, long_day,
    month_and_year, month_day, month_in_year, month_name, ordinal, percent, short_day, short_month,
    short_month_and_year,
};
pub use loan::{Instalment, NeverPaidOff, Schedule, monthly_interest};
pub use money::Money;
pub use records::{
    Account, AccountKind, Assignment, Category, CategoryTarget, Change, Cleared, Delta, Entity,
    Group, Id, Line, Loan, LoanKind, Note, Payee, READY_TO_ASSIGN, Record, Settings, TargetKind,
    Transaction, TransactionKind, Transfer, from_number, to_number,
};
pub use report::{IncomeAndSpending, Parts, Spent, Window, average, parts};
pub use state::{AccountMonth, Balance, Broken, Budget, LastUse, Snapshot, Touched, Unfit};
pub use target::{Owed, Target, TargetState, TargetStatus, each_month, fund};
