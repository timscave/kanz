//! What every write takes beside its own fields, and what every write answers.

use kanz_core::{Change, Date, Id};
use kanz_ops::{Effect, Problem};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The fields every write takes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
pub struct Envelope {
    /// Work out the effect and change nothing.
    #[serde(default)]
    pub dry_run: bool,
    /// A text you choose, for a write you may send again. The same key a second time answers with
    /// the first result and changes nothing.
    #[serde(default)]
    pub idempotency_key: Option<String>,
    /// Why, in a few words. It is kept with the change.
    #[serde(default)]
    pub reason: Option<String>,
    /// The version you had seen. The write is refused when what it touches changed since.
    #[serde(default)]
    pub based_on: Option<u64>,
    /// Answer with the records it changed too, for a client that holds the budget.
    #[serde(default)]
    pub patch: bool,
    /// When it was made, in seconds since 1970, for a write that another device of the owner sends
    /// later (R19). The schema leaves it and the next one out: nobody else may give them.
    #[serde(default)]
    #[schemars(skip)]
    pub made_at: Option<i64>,
    /// The day it was then, where it was made. It is today for the operation.
    #[serde(default)]
    #[schemars(skip)]
    pub made_on: Option<Date>,
}

const FIELDS: [&str; 7] = [
    "dry_run",
    "idempotency_key",
    "reason",
    "based_on",
    "patch",
    "made_at",
    "made_on",
];

impl Envelope {
    /// Takes the fields of the envelope out of an input.
    pub fn take(input: &mut Value) -> Result<Self, Problem> {
        let Some(fields) = input.as_object_mut() else {
            return Ok(Self::default());
        };
        let own: Map<_, _> = FIELDS
            .iter()
            .filter_map(|&field| Some((field.to_owned(), fields.remove(field)?)))
            .collect();
        let mut envelope: Self = kanz_ops::read_input(Value::Object(own))?;
        for text in [&mut envelope.idempotency_key, &mut envelope.reason] {
            *text = text
                .take()
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty());
        }
        Ok(envelope)
    }

    /// The key to look for. A dry run has none: it does nothing that could be done twice.
    pub(crate) fn key(&self) -> Option<&str> {
        self.idempotency_key.as_deref().filter(|_| !self.dry_run)
    }
}

/// The operation that takes a change back, or puts it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NextStep {
    /// `undo` or `redo`.
    pub operation: String,
    pub change: Id,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WriteResult {
    /// What it did, in a sentence. History says the same.
    pub did: String,
    /// What is left where it gave and where it took, in a sentence.
    pub leaves: Option<String>,
    pub effect: Effect,
    /// How to take it back. Nothing for a dry run, or when interest is put back.
    pub undo: Option<NextStep>,
    /// The number of the change in History. Nothing for a dry run.
    pub change: Option<Id>,
    /// The version of the budget after it.
    pub version: u64,
    pub dry_run: bool,
    /// Whether it is kept here and not on the main server yet. Then it has no number, and its figures
    /// are not in the budget here before it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
    /// The record it made or changed.
    pub record: Option<Id>,
    /// What it did to each record, when it was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<Value>>")]
    pub patch: Option<Vec<Change>>,
}
