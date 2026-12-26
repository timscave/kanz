//! When a change was made, for one that comes from another machine of the owner's (R19 and R32 in
//! `docs/architecture/sync.md`).

use kanz_core::Date;
use kanz_ops::{Code, Problem};
use kanz_store::Made;

use crate::{Envelope, Now, Who};

/// Two time zones are never further apart, so a day further off is of a clock that is wrong.
pub(crate) const DAYS_APART: i32 = 2;

/// Refuses the time a write was made from anyone who makes it only now.
pub fn may_tell(envelope: &Envelope, who: Who) -> Result<(), Problem> {
    let told = envelope.made_at.is_some() || envelope.made_on.is_some();
    if told && !who.is_a_device() {
        return Err(Problem::new(
            Code::InvalidInput,
            "Only another device of the owner says when a change was made.",
        )
        .next("Leave out made_at and made_on."));
    }
    Ok(())
}

/// When a write was made: what a device says, and now for everyone else. `began` is the day of the
/// first version of the budget.
///
/// A device made it on a budget that had begun. The version in `based_on` tells no more: it is the one
/// the change was compared at last, which can be much later than the change (R26).
pub fn made(envelope: &Envelope, now: Now, began: Option<Date>) -> Result<Made, Problem> {
    let (at, on) = match (envelope.made_at, envelope.made_on) {
        (None, None) => {
            return Ok(Made {
                at: None,
                on: now.today,
            });
        }
        (Some(at), Some(on)) => (at, on),
        _ => {
            return Err(Problem::new(
                Code::InvalidInput,
                "made_at and made_on come together.",
            ));
        }
    };
    let wrong = |but: String| {
        let said =
            format!("This was made on {on}, and {but}. The clock of one of the two is wrong.");
        Err(Problem::new(Code::InvalidInput, said))
    };
    if days(on) - days(now.today) > DAYS_APART {
        return wrong(format!("here it is {}", now.today));
    }
    if let Some(began) = began.filter(|began| days(*began) - days(on) > DAYS_APART) {
        return wrong(format!("the budget began on {began}"));
    }
    Ok(Made { at: Some(at), on })
}

fn days(date: Date) -> i32 {
    date.days_since_epoch()
}
