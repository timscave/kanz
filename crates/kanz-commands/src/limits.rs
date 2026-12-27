//! What a connected app may do in one go. The owner's own app has no limits, and the assistant on
//! the owner's computer has the ones the owner sets: every change can be undone. A script has some
//! always, so that one that goes wrong cannot do much harm.

use kanz_core::{Change, Money};
use kanz_ops::{Code, Context, Problem};

/// What one may do. `None` is without a limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limit {
    /// The money one change may move.
    pub amount: Option<Money>,
    /// The transactions and assignments one change may touch.
    pub lines: Option<u32>,
    pub changes_an_hour: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// For every connected app but the assistant.
    pub scripts: Limit,
    pub assistant: Limit,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            scripts: Limit {
                amount: Some(Money::units(5000)),
                lines: Some(50),
                changes_an_hour: Some(120),
            },
            assistant: Limit::default(),
        }
    }
}

/// The money a change moves: the largest transaction it touches, or all it assigns.
fn moves(changes: &[Change]) -> Money {
    let mut largest = Money::ZERO;
    let mut assigned = Money::ZERO;
    for change in changes {
        match change {
            Change::Transaction(delta) => {
                for side in [&delta.before, &delta.after].into_iter().flatten() {
                    largest = largest.max(side.amount.abs());
                }
            }
            Change::Assignment(delta) => {
                let amount = |side: &Option<kanz_core::Assignment>| {
                    side.as_ref().map_or(Money::ZERO, |one| one.amount)
                };
                assigned += (amount(&delta.after) - amount(&delta.before)).or_zero();
            }
            _ => {}
        }
    }
    largest.max(assigned)
}

fn lines(changes: &[Change]) -> usize {
    let counts =
        |change: &&Change| matches!(change, Change::Transaction(_) | Change::Assignment(_));
    changes.iter().filter(counts).count()
}

impl Limit {
    /// Refuses what is over it. `who` it holds for starts the sentence, `next` says what to do, and
    /// `made` is how many changes it made in the last hour.
    pub(crate) fn check(
        &self,
        who: &str,
        next: &str,
        changes: &[Change],
        made: u32,
        context: &Context<'_>,
    ) -> Result<(), Problem> {
        let over = |message: String| Problem::new(Code::OverLimit, message).next(next);
        let moved = moves(changes);
        if let Some(most) = self.amount.filter(|most| moved > *most) {
            return Err(over(format!(
                "{who} may change {} at once, and this is {}.",
                context.text(most),
                context.text(moved)
            )));
        }
        let lines = lines(changes);
        if let Some(most) = self.lines.filter(|most| lines > *most as usize) {
            return Err(over(format!(
                "{who} may change {most} lines at once, and this is {lines}."
            )));
        }
        if let Some(most) = self.changes_an_hour.filter(|most| made >= *most) {
            let often = over(format!("{who} may make {most} changes an hour."));
            return Err(often.next(format!("Wait an hour at most. {next}")));
        }
        Ok(())
    }
}
