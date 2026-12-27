//! An input that waits, brought from the data format it was written in to the one of this version (R38
//! in `docs/architecture/sync.md`). A person can queue a change, update Kanz, and only then get the
//! connection back.
//!
//! Whoever raises [`DATA_FORMAT`] adds a step here. Kanz does not build without it.

use kanz_ops::Problem;
use kanz_store::{Asks, Machine, Told};
use serde_json::Value;

use crate::commands::to_value;
use crate::compare::uses;
use crate::conflicts::{CANNOT_READ, NOT_BEFORE, TRY_AGAIN};
use crate::{DATA_FORMAT, problem};

/// What was asked for: an operation by its name, and its exact input. It is private, so nothing prints
/// it.
#[derive(Clone, PartialEq)]
pub struct Write {
    pub operation: String,
    pub input: Value,
}

/// Brings a write from one data format to the next one. Nothing for one that means nothing there: a
/// person is told of it then.
///
/// It sees what was asked and no budget, and it is never changed once it was in a release. A write that
/// is the same in both comes back as it is.
pub type Step = fn(Write) -> Option<Write>;

/// The first one brings from format 1 to 2, and the last one to [`DATA_FORMAT`].
const STEPS: &[Step] = &[];

const _: () = assert!(
    STEPS.len() as i64 == DATA_FORMAT - 1,
    "each data format after the first needs the step that brings an input to it: add one to STEPS in \
     crates/kanz-commands/src/formats.rs"
);

/// A write in the data format of this version. `format` is the one that it was written in, as the row of
/// the queue or the line of `applications` says it.
///
/// Nothing when it cannot be brought here. That is so for one of a later version, and for the format 0,
/// which has names and amounts as somebody wrote them, and means nothing without the budget of that day.
pub fn to_this_format(format: i64, write: Write) -> Option<Write> {
    by(STEPS, format, write)
}

/// The same by other steps, of which the last one brings to [`DATA_FORMAT`].
fn by(steps: &[Step], format: i64, write: Write) -> Option<Write> {
    let missing = usize::try_from(DATA_FORMAT.checked_sub(format)?).ok()?;
    let first = steps.len().checked_sub(missing)?;
    steps[first..]
        .iter()
        .try_fold(write, |write, step| step(write))
}

/// Brings what waits in the queue of a machine to the data format of this version, before anything of it
/// is looked at.
pub(crate) fn bring_the_queue(machine: &Machine) -> Result<(), Problem> {
    bring_the_queue_by(machine, STEPS)
}

/// The same by other steps, for a test that makes up a format. The last one brings to [`DATA_FORMAT`].
#[doc(hidden)]
pub fn bring_the_queue_by(machine: &Machine, steps: &[Step]) -> Result<(), Problem> {
    let again = "If you still want it, make it again on the budget as it is now.";
    let told = |message: &str, next: &str| -> Result<String, Problem> {
        Ok(to_value(&Problem::refused(message).next(next))?.to_string())
    };
    let told = [told(CANNOT_READ, again)?, told(NOT_BEFORE, TRY_AGAIN)?];
    let [unreadable, readable_again] = &told;
    let told = Told {
        unreadable,
        readable_again,
    };
    let bring = |asks: &Asks| {
        let write = Write {
            operation: asks.operation.clone(),
            input: serde_json::from_str(&asks.input).ok()?,
        };
        let now = by(steps, asks.format, write)?;
        Some(Asks {
            format: DATA_FORMAT,
            operation: now.operation,
            input: now.input.to_string(),
        })
    };
    (machine.bring_to(DATA_FORMAT, told, bring, &uses)).map_err(problem)
}
