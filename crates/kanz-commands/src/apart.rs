//! What a change means in another history of the same budget (R44 in `docs/architecture/sync.md`).
//! `kanz-store` compares the two files, and asks here which numbers an input has and what a change of the
//! log would be in the queue.

use std::collections::BTreeSet;

use kanz_core::Id;
use kanz_ops::Effect;
use kanz_store::{
    ApplicationKind, AsQueued, Asks, Inputs, Of, OnlyHere, QueueRow, Renumbered, Touch,
};
use serde_json::Value;

use crate::commands::said;
use crate::compare::{touches_of, uses};
use crate::formats::{Write, to_this_format};
use crate::numbers::{Numbered, all_numbers, with_numbers};
use crate::{DATA_FORMAT, Operation, operation};

/// The inputs of the operations here.
pub struct TheInputs;

/// What was asked, when this version of Kanz can read it.
fn read(asks: &Asks) -> Option<(&'static Operation, Value)> {
    let operation = operation(&asks.operation).filter(|one| one.writes())?;
    let input = serde_json::from_str(&asks.input).ok()?;
    (asks.format == DATA_FORMAT).then_some((operation, input))
}

/// The same for a change of the log, with what it touches.
fn read_from_the_log(change: &OnlyHere<'_>, operation: String) -> Option<(Asks, Vec<Touch>)> {
    let asked = change.asked?;
    let input = serde_json::from_str(&asked.input).ok()?;
    let write = to_this_format(asked.format, Write { operation, input })?;
    let asks = Asks {
        format: DATA_FORMAT,
        operation: write.operation,
        input: write.input.to_string(),
    };
    let (operation, input) = read(&asks)?;
    let touches = touches_of(operation, &input, change.changes, change.takes_back);
    Some((asks, touches))
}

impl Inputs for TheInputs {
    fn uses(&self, row: &QueueRow) -> BTreeSet<Id> {
        uses(row)
    }

    fn as_queued(&self, change: &OnlyHere<'_>) -> AsQueued {
        let operation = match change.kind {
            ApplicationKind::Do => change.operation,
            ApplicationKind::Undo => "undo",
            ApplicationKind::Redo => "redo",
        };
        AsQueued {
            operation: operation.to_owned(),
            did: said(change.kind, change.did),
            asks: read_from_the_log(change, operation.to_owned()),
        }
    }

    fn numbers(&self, asks: &Asks) -> Option<BTreeSet<(Of, Id)>> {
        let (operation, input) = read(asks)?;
        let all = all_numbers(operation, &input).into_iter();
        Some(all.filter_map(|(what, id)| Some((of(what)?, id))).collect())
    }

    fn renumbered(&self, asks: &Asks, now: &Renumbered) -> Option<String> {
        let (operation, input) = read(asks)?;
        let number = |what, id| now.get(&(of(what)?, id)).copied();
        Some(with_numbers(operation, input, number).to_string())
    }

    fn effect(&self, effect: &str, now: &Renumbered) -> String {
        let Ok(mut read) = serde_json::from_str::<Effect>(effect) else {
            return effect.to_owned();
        };
        for one in read.categories.iter_mut().chain(&mut read.accounts) {
            one.id = now.get(&(Of::Record, one.id)).copied().unwrap_or(one.id);
        }
        serde_json::to_string(&read).unwrap_or_else(|_| effect.to_owned())
    }
}

fn of(what: Numbered) -> Option<Of> {
    match what {
        Numbered::Record => Some(Of::Record),
        Numbered::Change => Some(Of::Change),
        Numbered::Version => None,
    }
}
