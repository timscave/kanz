//! The registry of operations, and the budget they work on.
//!
//! [`ALL`] has every operation once: the ones [`kanz_ops`] works out from the budget in memory, and
//! the few that read the file or the change log. The routes, the MCP tools and the commands are made
//! from it. [`Commands`] runs them.

use kanz_core::Id;

pub mod admin;
mod backups;
mod clock;
mod commands;
mod details;
mod envelope;
mod error;
pub mod export;
mod ledger;
mod limits;
mod log;
mod register;
mod registry;
pub mod sample;
mod token;
mod transactions;

pub use backups::{Restored, copies, restore};
pub use clock::{Clock, Now};
pub use commands::{Caller, Commands, Next, Published, Start};
pub use details::Detail;
pub use envelope::{Envelope, NextStep, WriteResult};
pub use error::problem;
pub use ledger::SqlLedger;
pub use limits::Limits;
pub use log::{
    ChangeDetail, ChangeList, ChangeMonth, ChangeView, Choice, ChoiceView, ExplainInput, Explained,
    GetChangeInput, ListChangesInput, Part, RedoInput, UndoInput,
};
pub use registry::{ALL, Operation, Run, operation};
pub use token::{new_token, token_hash};
pub use transactions::{FindTransactionsInput, Found, Show};

/// Which way a call came, as the change log keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    App,
    Api,
    Mcp,
    Cli,
    /// The budget itself.
    Budget,
}

impl Door {
    pub fn word(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Api => "api",
            Self::Mcp => "mcp",
            Self::Cli => "cli",
            Self::Budget => "budget",
        }
    }
}

/// The number of a connected app.
pub type ConnectionId = Id;
