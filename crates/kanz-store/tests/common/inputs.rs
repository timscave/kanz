//! A stand-in for the operations, which this crate knows nothing of: `category` and `transaction` are
//! records, and `change` is a change.

use std::collections::BTreeSet;

use kanz_core::Id;
use kanz_store::{AsQueued, Asks, Inputs, Of, OnlyHere, QueueRow, Renumbered};
use serde_json::Value;

pub struct Plain;

const FIELDS: [(&str, Of); 3] = [
    ("category", Of::Record),
    ("transaction", Of::Record),
    ("change", Of::Change),
];

impl Inputs for Plain {
    fn uses(&self, _row: &QueueRow) -> BTreeSet<Id> {
        BTreeSet::new()
    }

    fn as_queued(&self, change: &OnlyHere<'_>) -> AsQueued {
        AsQueued {
            operation: change.operation.to_owned(),
            did: change.did.to_owned(),
            asks: None,
        }
    }

    fn numbers(&self, asks: &Asks) -> Option<BTreeSet<(Of, Id)>> {
        let input: Value = serde_json::from_str(&asks.input).ok()?;
        let all = FIELDS.iter();
        Some(
            all.filter_map(|(name, of)| Some((*of, input[name].as_i64()?)))
                .collect(),
        )
    }

    fn renumbered(&self, asks: &Asks, now: &Renumbered) -> Option<String> {
        let mut input: Value = serde_json::from_str(&asks.input).ok()?;
        for (name, of) in FIELDS {
            let id = input[name].as_i64();
            if let Some(now) = id.and_then(|id| now.get(&(of, id))) {
                input[name] = (*now).into();
            }
        }
        Some(input.to_string())
    }

    fn effect(&self, effect: &str, _now: &Renumbered) -> String {
        effect.to_owned()
    }
}
