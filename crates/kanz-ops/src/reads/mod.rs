//! Every read that the budget in memory answers.

use crate::Read;

mod goals;
mod month;
mod reports;
mod setup;

pub use goals::{GetLoanInput, Goals, LoanPlan, LoanView, WhatIf};
pub(crate) use goals::{ending, schedule};
pub use month::{
    CategoryDetail, GET_OVERVIEW, GetCategoryInput, GetMonthInput, MonthView, Overview, ToDo,
};
pub use reports::{IncomeReport, SpendingReport, SpendingReportInput};
pub use setup::{SearchInput, SearchResults, SettingsView, Setup};

pub static ALL: &[Read] = &[
    month::GET_OVERVIEW,
    month::GET_MONTH,
    month::GET_CATEGORY,
    goals::LIST_GOALS,
    goals::GET_LOAN,
    reports::SPENDING_REPORT,
    reports::INCOME_REPORT,
    setup::GET_SETTINGS,
    setup::GET_SETUP,
    setup::SEARCH,
    setup::LIST_TITLES,
];

/// Defines a read from its input type, its output type and its function.
macro_rules! define_read {
    ($name:ident = $function:ident($input:ty) -> $output:ty, $path:literal,
     $title:literal, $description:literal $(, not at $door:ident: $why:literal)*) => {
        pub const $name: crate::Read = crate::Read {
            definition: crate::Definition {
                name: stringify!($function),
                method: crate::Method::Get,
                path: $path,
                kind: crate::Kind::Read,
                title: $title,
                description: $description,
                not_at: &[$((crate::Door::$door, $why)),*],
                #[cfg(feature = "schema")]
                input: || schemars::schema_for!($input),
                #[cfg(feature = "schema")]
                output: Some(|| schemars::schema_for!($output)),
            },
            answer: |input, context| {
                let answer: $output = $function(crate::read_input::<$input>(input)?, context)?;
                serde_json::to_value(answer)
                    .map_err(|error| crate::Problem::new(crate::Code::Internal, error.to_string()))
            },
        };
    };
}
use define_read;
