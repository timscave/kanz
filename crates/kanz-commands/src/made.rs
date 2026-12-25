//! When a change was made, for one that comes from another machine of the owner's (R19 and R32 in
//! `docs/architecture/sync.md`).

use kanz_core::Date;
use kanz_ops::{Code, Problem};
use kanz_store::Made;

use crate::{Envelope, Now, Who};

/// Two time zones are never further apart, so a day after that is of a clock that is wrong.
const DAYS_AHEAD: i32 = 2;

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

/// When a write was made: what a device says, and now for everyone else.
pub fn made(envelope: &Envelope, now: Now) -> Result<Made, Problem> {
    let (at, on) = match (envelope.made_at, envelope.made_on) {
        (None, None) => (now.at, now.today),
        (Some(at), Some(on)) => (at, on),
        _ => {
            return Err(Problem::new(
                Code::InvalidInput,
                "made_at and made_on come together.",
            ));
        }
    };
    if days(on) - days(now.today) > DAYS_AHEAD {
        return Err(Problem::new(
            Code::InvalidInput,
            format!(
                "This was made on {on}, and here it is {}. The clock of one of the two is wrong.",
                now.today
            ),
        ));
    }
    Ok(Made { at, on })
}

fn days(date: Date) -> i32 {
    date.days_since_epoch()
}
