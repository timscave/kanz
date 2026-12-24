//! What a connected app may do in one go. The owner's own app has no limits: they are there so that
//! an agent that misreads something cannot do much harm.

use kanz_core::{Change, Money};
use kanz_ops::{Code, Context, Problem};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The money one change may move.
    pub amount: Money,
    /// The transactions and assignments one change may touch.
    pub lines: u32,
    pub changes_an_hour: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            amount: Money::units(5000),
            lines: 50,
            changes_an_hour: 120,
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

impl Limits {
    /// Refuses what is over a limit. `made` is how many changes the app made in the last hour.
    pub fn check(
        &self,
        changes: &[Change],
        made: u32,
        context: &Context<'_>,
    ) -> Result<(), Problem> {
        let over = |message: String| {
            Err(Problem::new(Code::OverLimit, message).next("Make the change in the app."))
        };
        let moved = moves(changes);
        if moved > self.amount {
            return over(format!(
                "A connected app may change {} at once, and this is {}.",
                context.text(self.amount),
                context.text(moved)
            ));
        }
        let lines = lines(changes);
        if lines > self.lines as usize {
            return over(format!(
                "A connected app may change {} lines at once, and this is {lines}.",
                self.lines
            ));
        }
        if made >= self.changes_an_hour {
            return Err(Problem::new(
                Code::OverLimit,
                format!(
                    "A connected app may make {} changes an hour.",
                    self.changes_an_hour
                ),
            )
            .next("Wait, or make the change in the app."));
        }
        Ok(())
    }
}
