//! The one shape of an error, whichever door it comes out of: a code, a message, what to do next.

use kanz_core::{Entity, Id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What kind of refusal it is. A program reads this; a person reads the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// Something in the input cannot be used.
    InvalidInput,
    /// A name or a number matches nothing. The closest are in `candidates`.
    NotFound,
    /// A name matches several. They are in `candidates`.
    Ambiguous,
    /// The budget does not allow it.
    Refused,
    /// The budget is already as the change would leave it.
    NothingToDo,
    /// The real balance is not what the budget has.
    Differs,
    /// What it touches changed since the version it was based on.
    Stale,
    /// Later changes depend on the one to undo. Choose what to do with them.
    NeedsChoice,
    /// Over a limit for connected apps.
    OverLimit,
    /// There is no budget yet.
    NotSetUp,
    /// The idempotency key was used for another write.
    KeyReused,
    /// The caller is not allowed in.
    Unauthorized,
    /// Too much is asked at once. Nothing was done, and the same can be asked again.
    Busy,
    /// For a copy of a budget: the main server it asked has another one.
    OtherBudget,
    /// For a copy: the two versions of Kanz do not have the same data format.
    OtherFormat,
    /// For a copy: the main server was replaced by another machine, or has another history.
    Replaced,
    /// There is no room on the disk. Nothing was saved.
    DiskFull,
    /// There is no budget to ask. On a copy it has still to come from the main server. On another machine
    /// somebody put another file in its place, or took it away, while Kanz was running.
    NoBudget,
    /// A fault in Kanz.
    Internal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Problem {
    pub code: Code,
    /// What is wrong, in a sentence for a person.
    pub message: String,
    /// What to do about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// What a name may have meant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<Candidate>,
    /// The changes that stand in the way.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<LaterChange>,
    /// For the list of conflicts, and said by no door.
    #[serde(skip)]
    pub clue: Option<Box<Clue>>,
}

/// What a refusal is about, for somebody who has to choose what becomes of the change later.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clue {
    /// What has to be done before the same change can be made. Without it the change has to be another one.
    pub first: Option<String>,
    /// What has the name that is taken.
    pub has_the_name: Option<(Entity, Id)>,
    /// What is not there any more, or is closed.
    pub about: Option<(Entity, Id)>,
}

/// Something a name may have meant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Candidate {
    pub id: Id,
    pub name: String,
    /// Where it is, when names repeat: a category's group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<String>,
}

/// A change that stands in the way of a write or an undo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LaterChange {
    pub change: Id,
    pub did: String,
}

impl Problem {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            next: None,
            candidates: Vec::new(),
            changes: Vec::new(),
            clue: None,
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(Code::InvalidInput, message)
    }

    pub fn refused(message: impl Into<String>) -> Self {
        Self::new(Code::Refused, message)
    }

    /// Every record is already as the change would leave it. A change that cannot do what it was made
    /// for is [`Self::refused`].
    pub fn nothing_to_do(message: impl Into<String>) -> Self {
        Self::new(Code::NothingToDo, message)
    }

    #[must_use]
    pub fn next(mut self, next: impl Into<String>) -> Self {
        self.next = Some(next.into());
        self
    }

    /// The same change can be made once this is done. It is also what to do next, unless that was said.
    #[must_use]
    pub fn first(mut self, first: &str) -> Self {
        self.next.get_or_insert_with(|| first.to_owned());
        self.clue.get_or_insert_default().first = Some(first.to_owned());
        self
    }

    /// The name is taken by this one.
    #[must_use]
    pub fn taken_by(mut self, entity: Entity, id: Id) -> Self {
        self.clue.get_or_insert_default().has_the_name = Some((entity, id));
        self
    }

    /// This one is not there, or it is closed.
    #[must_use]
    pub fn about(mut self, entity: Entity, id: Id) -> Self {
        self.clue.get_or_insert_default().about = Some((entity, id));
        self
    }
}

/// Refuses a `based_on` that no version of the budget is. Nothing can be compared from there, and
/// what changed since would be passed over.
pub fn is_a_version(based_on: Option<u64>, latest: u64) -> Result<(), Problem> {
    match based_on {
        Some(based_on) if based_on > latest => Err(Problem::invalid(format!(
            "based_on is {based_on}, and the budget is at version {latest}."
        ))
        .next("Take the version from the answer you read, or leave out based_on.")),
        _ => Ok(()),
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(next) = &self.next {
            write!(f, " {next}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Problem {}
