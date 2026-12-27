//! The registry of operations, and the budget they work on.
//!
//! [`ALL`] has every operation once: the ones [`kanz_ops`] works out from the budget in memory, and
//! the few that read the file or the change log. [`admin::ADMIN`] has what is about the file and who
//! may connect, and [`sync::SYNC`] what is about the main server of a copy. The routes, the MCP tools
//! and the commands are made from the three. [`Commands`] runs the first two, and `kanz-sync` the
//! last.

use kanz_core::Id;

pub mod admin;
mod apart;
mod backups;
mod clock;
mod commands;
mod compare;
pub mod conflicts;
mod copy;
mod damage;
mod details;
mod envelope;
mod error;
pub mod export;
mod follow;
pub mod formats;
mod gone;
mod ledger;
mod limits;
mod log;
mod lost;
mod made;
mod numbers;
mod offline;
mod opener;
mod promote;
pub mod queue;
mod register;
mod registry;
pub mod sample;
pub mod sync;
mod token;
mod transactions;

pub use apart::TheInputs;
pub use backups::{Restored, backups_in, restore};
pub use clock::{Clock, Now};
pub use commands::{
    Again, Answered, Caller, Closed, Commands, Next, Published, SETTINGS_FILE, Start, Unopened, Who,
};
pub use copy::{CopySays, DATA_FORMAT, Hello, LARGEST_BODY, LogPart, ROOM, is_possible, too_large};
pub use details::Detail;
pub use envelope::{Envelope, NextStep, WriteEffect, WriteMoved, WriteResult};
pub use error::problem;
pub use follow::{Contents, Holds, TOGETHER, not_here};
pub use kanz_ops::Door;
pub use kanz_store::Last;
pub use ledger::SqlLedger;
pub use limits::{Limit, Limits};
pub use log::{
    ChangeDetail, ChangeList, ChangeMonth, ChangeView, Choice, ChoiceView, ExplainInput, Explained,
    GetChangeInput, ListChangesInput, Part, RedoInput, UndoInput,
};
pub use lost::Lost;
pub use numbers::{Numbered, fields_with_numbers, renumber, temporary_numbers};
pub use promote::{Heard, ToTell};
pub use registry::{ALL, Operation, Run, operation};
pub use token::{is_device_token, new_device_token, new_token, token_hash};
pub use transactions::{FindTransactionsInput, Found, Show};

/// The number of a connected app.
pub type ConnectionId = Id;
