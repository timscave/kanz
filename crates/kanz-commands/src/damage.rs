//! Whether the budget file of a copy can still be read while it is served. One that cannot counts as one
//! that is not here, as at a start, and comes again from the main server (R4 in
//! `docs/architecture/sync.md`). A main server has nobody to get it from, so nothing here is about one.

use kanz_store::{StoreError, Written, can_be_read, written};

use crate::Commands;
use crate::commands::held;

/// What is known of the file that is served.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Known {
    /// Nobody has looked yet, or a read of it failed since.
    #[default]
    Nothing,
    /// All of it could be read, and nobody wrote to it since then.
    Whole(Written),
    /// It is damaged or gone. Nothing repairs it but another file in its place.
    Damaged,
}

impl Commands {
    /// Whether the budget of this copy is damaged or gone. All of the file is read for that, but only when
    /// somebody wrote to it since the last time, or when a read of it failed.
    pub(crate) fn is_damaged(&self) -> bool {
        if !self.is_copy() || !self.has_a_budget() {
            return false;
        }
        // Until it is known, so that two who ask at once read the file once.
        let mut known = held(&self.known);
        if *known == Known::Damaged {
            return true;
        }
        *known = match written(self.path()) {
            Ok(None) => Known::Damaged,
            Ok(Some(now)) if *known == Known::Whole(now) => return false,
            // It is written with each change, and nobody trusts it for long. It is read when something failed.
            Ok(Some(_)) if self.is_offline() && *known != Known::Nothing => return false,
            Ok(Some(now)) => match can_be_read(self.path()) {
                Ok(true) => Known::Whole(now),
                Ok(false) => Known::Damaged,
                Err(_) => Known::Nothing,
            },
            // The disk does not answer. That says nothing of what is in the file.
            Err(_) => Known::Nothing,
        };
        *known == Known::Damaged
    }

    /// Notes that something could not be read. Whether it was the fault of the file is looked at when
    /// somebody asks for it next.
    pub(crate) fn doubts_its_file(&self) {
        let mut known = held(&self.known);
        if matches!(*known, Known::Whole(_)) {
            *known = Known::Nothing;
        }
    }

    /// Whether the budget of this copy is damaged or gone, for somebody who could not read something.
    pub fn has_lost_its_file(&self) -> bool {
        self.doubts_its_file();
        self.is_damaged()
    }

    /// Notes that the file was just made here, so that nobody has to read it for that.
    pub(crate) fn has_a_new_file(&self) {
        if let Ok(Some(now)) = written(self.path()) {
            *held(&self.known) = Known::Whole(now);
        }
    }

    pub(crate) fn is_known_to_be_damaged(&self) -> bool {
        *held(&self.known) == Known::Damaged
    }

    pub(crate) fn has_found_damage(&self) {
        *held(&self.known) = Known::Damaged;
    }

    /// Whether a change of the log could not be written for something that is wrong with the file here: it
    /// cannot be read, or it does not add up by itself. Otherwise the change does not fit it.
    pub fn is_to_blame_for(&self, error: &StoreError) -> bool {
        let adds_up = || self.check().is_ok_and(|problems| problems.is_empty());
        let is_to_blame = error.is_corrupt() || !adds_up();
        if is_to_blame {
            self.has_found_damage();
        }
        is_to_blame
    }
}
