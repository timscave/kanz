//! What a budget can be asked and told, without a file.
//!
//! Each operation is its input and one function: a read answers from the [`Budget`], and a write
//! plans the changes it makes to it and says what it did. The server and the page run the same
//! ones, so the page can show a change the moment it is asked for, and the server's answer agrees.

use kanz_core::{Budget, Change, Date, Format, Id, Money, Month, Transaction};
use kanz_core::{Category, Settings};
use schemars::JsonSchema;
#[cfg(feature = "schema")]
use schemars::Schema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod amount;
mod effect;
mod names;
mod numbers;
mod opened;
mod path;
mod problem;
pub mod reads;
pub mod views;
pub mod writes;

pub use amount::{Amount, AmountInput};
pub use effect::{Effect, Figures, Moved, effect};
pub use names::{Named, Place, account, category, fit, group, place};
pub use numbers::{PROVISIONAL, made, number_by_kind, places};
pub use opened::{OPENED, history, replaced};
pub use path::{CURRENT, escape, in_words};
pub use problem::{Candidate, Code, LaterChange, Problem, is_a_version};

/// The transactions an operation needs beside the budget. The server has them all. The page has the
/// ones on screen, and leaves the rest to the server.
pub trait Ledger {
    /// A transaction, deleted or not.
    fn transaction(&self, id: Id) -> Result<Option<Transaction>, Problem>;
    /// The transactions of some of the budget. `None` when they are not at hand.
    fn select(&self, which: Which) -> Result<Option<Vec<Transaction>>, Problem>;
}

/// Which transactions to select, newest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// Every one that names an account or a category, deleted ones included.
    Naming(Id),
    /// The latest of a category in a month.
    InCategory(Id, Month),
    /// The latest of an account.
    InAccount(Id),
    /// The interest of an account for the months after one, as the budget added it by itself. Without
    /// what a person changed since.
    AddedInterest(Id, Month),
}

/// What an operation works from.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub budget: &'a Budget,
    pub ledger: &'a dyn Ledger,
    pub today: Date,
    /// Another machine of the owner's says when it was made, and `today` is that day. The budget can
    /// be further by now.
    pub made_before: bool,
    /// The number the next record gets. From [`PROVISIONAL`] on they are for [`number_by_kind`].
    pub next_id: Id,
}

impl Context<'_> {
    pub fn format(&self) -> Format {
        self.budget.format()
    }

    pub fn amount(&self, money: Money) -> Amount {
        Amount::new(money, self.format())
    }

    /// An amount in a sentence.
    pub fn text(&self, money: Money) -> String {
        self.format().money(money)
    }

    pub fn this_month(&self) -> Month {
        self.today.month()
    }

    pub fn settings(&self) -> Result<&Settings, Problem> {
        self.budget.settings().ok_or_else(|| {
            Problem::new(Code::NotSetUp, "There is no budget yet.")
                .next("Start one: choose the currency and the formats, and add an account.")
        })
    }

    pub fn group_name(&self, category: &Category) -> &str {
        self.budget
            .group(category.group)
            .map_or("", |group| &group.name)
    }

    /// The transactions an operation cannot do without.
    pub fn select(&self, which: Which) -> Result<Vec<Transaction>, Problem> {
        self.ledger
            .select(which)?
            .ok_or_else(|| Problem::new(Code::Internal, "The transactions are not at hand here."))
    }
}

/// What History can be filtered by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Transactions,
    Budget,
    Accounts,
}

/// What a write does.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// What it did, in a sentence. History, the notice and the result all show this one.
    pub did: String,
    pub area: Area,
    /// The month whose figures tell its effect.
    pub month: Month,
    /// The record it made or changed.
    pub record: Option<Id>,
    /// What a caller should know beside the sentence.
    pub notes: Vec<String>,
}

/// What an operation may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Read,
    Write,
    /// A write that takes something away. It can be undone like any other.
    Destructive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    pub fn word(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

/// The ways to the budget. The change log keeps which one a change came by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    App,
    /// A script with a token of its own.
    Api,
    Mcp,
    Cli,
    /// The budget itself.
    Budget,
}

impl Door {
    /// Where a person, or an assistant for them, asks for something. An operation is at each of
    /// them, unless its definition says why not.
    pub const ASKED_AT: [Self; 3] = [Self::App, Self::Mcp, Self::Cli];

    pub fn word(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Api => "api",
            Self::Mcp => "mcp",
            Self::Cli => "cli",
            Self::Budget => "budget",
        }
    }

    /// One that somebody comes by, by its word.
    pub fn read(word: &str) -> Option<Self> {
        let all = [Self::App, Self::Api, Self::Mcp, Self::Cli];
        all.into_iter().find(|door| door.word() == word)
    }
}

/// An operation as every door presents it.
#[derive(Clone, Copy, Debug)]
pub struct Definition {
    /// The MCP tool, the operation id in OpenAPI and the command.
    pub name: &'static str,
    pub method: Method,
    /// Under `/v1`. A part in braces is a field of the input.
    pub path: &'static str,
    pub kind: Kind,
    /// A few words, as a title.
    pub title: &'static str,
    /// What it does and what to give it, for an agent and for the documentation.
    pub description: &'static str,
    /// The doors of [`Door::ASKED_AT`] that do not have it, each with the reason.
    pub not_at: &'static [(Door, &'static str)],
    #[cfg(feature = "schema")]
    pub input: fn() -> Schema,
    /// The result of a read. A write answers with the result all writes share.
    #[cfg(feature = "schema")]
    pub output: Option<fn() -> Schema>,
}

impl Definition {
    pub fn is_at(&self, door: Door) -> bool {
        self.not_at.iter().all(|(other, _)| *other != door)
    }
}

pub struct Read {
    pub definition: Definition,
    pub answer: fn(Value, &Context<'_>) -> Result<Value, Problem>,
}

pub struct Write {
    pub definition: Definition,
    pub plan: fn(Value, &Context<'_>) -> Result<Planned, Problem>,
}

/// A plan, and the input it was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub plan: Plan,
    /// The input with nothing left to look up. It means the same on a budget where the names and the
    /// formats are others by now.
    pub exact: Value,
    /// The one of the notes that tells what was looked up. Whoever plans the exact input again does
    /// not have it.
    pub note: Option<String>,
}

/// Reads the input of an operation, and says what is wrong with it in words.
pub fn read_input<T: DeserializeOwned>(input: Value) -> Result<T, Problem> {
    let input = if input.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        input
    };
    serde_json::from_value(input).map_err(|error| {
        let message = error.to_string();
        let message = match message
            .strip_prefix("missing field `")
            .and_then(|m| m.split('`').next())
        {
            Some(field) => format!("\"{field}\" is missing."),
            None => format!("The input cannot be read: {message}."),
        };
        Problem::invalid(message)
    })
}

/// The input of an operation that asks for nothing.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct Nothing {}

/// The reads that need no file.
pub fn read(name: &str) -> Option<&'static Read> {
    reads::ALL.iter().find(|read| read.definition.name == name)
}

/// The writes that need no file but to be written.
pub fn write(name: &str) -> Option<&'static Write> {
    writes::ALL
        .iter()
        .find(|write| write.definition.name == name)
}
