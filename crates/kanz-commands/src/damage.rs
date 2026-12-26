//! Whether the budget file here is still the one that is served, and can be read (R4 in
//! `docs/architecture/sync.md`). A copy gets its budget again when it is not. A main server has nobody
//! to get it from: it stops, and says so.

use std::sync::{MutexGuard, PoisonError};

use kanz_ops::{Code, Problem};
use kanz_store::{Found, Kept, Store, StoreError, can_be_read};

use crate::commands::{Latest, held};
use crate::{Commands, Who, not_here};

/// What is known of the file of a copy, beside what the disk says of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Known {
    /// Nobody has looked yet, or a read of it failed since.
    #[default]
    Nothing,
    /// All of it could be read.
    Whole,
    /// It is damaged or gone. Nothing repairs it but another file in its place.
    Damaged,
}

/// In a sentence.
fn happened(found: Found) -> &'static str {
    match found {
        Found::Gone => "kanz.db was removed or moved away while Kanz was running.",
        Found::Another => "Another file was put in the place of kanz.db while Kanz was running.",
        Found::Written | Found::AsLeft => {
            "Something else than Kanz wrote kanz.db while Kanz was running, such as another file that was \
             copied over it."
        }
    }
}

/// For a main server whose file is not the one that was opened. `kept` is what became of that one.
fn is_another(found: Found, kept: &str) -> Problem {
    let next = match found {
        Found::Gone => {
            "Stop Kanz, then put the file back, or bring one in with `kanz backups restore`."
        }
        Found::Another => {
            "To use that file, start Kanz again. It is better to stop Kanz and to bring the file in \
             with `kanz backups restore`: then your other computers know of it too."
        }
        Found::Written | Found::AsLeft => {
            "To use what is there now, start Kanz again. To use a backup, it is better to stop Kanz \
             and to bring it in with `kanz backups restore`: then your other computers know of it too."
        }
    };
    let happened = happened(found);
    Problem::new(
        Code::NoBudget,
        format!("{happened} Nothing can be looked at or changed until Kanz starts again."),
    )
    .next(format!("{next}{kept}"))
}

/// Nobody knows yet whether the file has another budget, or the log could not be moved away from it. So
/// nothing is given up, and it is looked at again.
fn is_not_known(error: &StoreError) -> Problem {
    let happened = happened(Found::Written);
    Problem::new(
        Code::NoBudget,
        format!("{happened} Kanz cannot go on, and cannot let go of the file yet: {error}."),
    )
    .next(
        "It is tried again every few seconds. If this stays, see whether another program still writes to \
         kanz.db, whether the disk can be read, and whether there is room in backups/. Until then \
         kanz.db-wal may have changes that are in no other file. Do not delete it.",
    )
}

/// What is said of it wherever that is written down.
fn kept(left: Result<&Kept, &StoreError>) -> String {
    let Kept { whole, log } = match left {
        Ok(kept) => kept,
        Err(error) => {
            return format!(
                " The budget that was open could not be kept: {error}. Make room for it first. It is \
                 tried once more when Kanz stops."
            );
        }
    };
    let mut says = String::new();
    if let Some(whole) = whole {
        says += &format!(
            " The budget that was open is kept in {}, with all its changes. `kanz backups restore` with \
             that file brings it back.",
            whole.display()
        );
    }
    if let Some(log) = log {
        says += &format!(
            " The last changes from before that are kept in {}, and may be in no other file. Do not delete \
             it before you know that nothing is missing.",
            log.display()
        );
    }
    says
}

impl Commands {
    /// Refuses what needs the budget while it is not here: on a copy that waits for it, and when
    /// another file is in its place. **Whatever reads the file or writes to it asks this first**, and
    /// asks again before it says what it read.
    pub fn needs_a_budget(&self) -> Result<(), Problem> {
        if let Some(why) = self.missing() {
            return Err(why);
        }
        // A look at the disk, for which no write is waited for.
        if self.place.look() == Found::AsLeft {
            return Ok(());
        }
        self.is_in_place(&mut held(&self.store))
    }

    /// The store with the budget in it. Another file may have been found while this waited for it.
    pub(crate) fn opened(&self) -> Result<MutexGuard<'_, Store>, Problem> {
        let mut store = held(&self.store);
        self.is_in_place(&mut store)?;
        Ok(store)
    }

    /// Reads something of the budget file. Somebody may write over the file meanwhile, or take it away, so it
    /// is looked at again before anybody is told. When it was only touched, what was read may be of a file that
    /// was half there, and it is read again.
    pub(crate) fn read_in_place<T>(
        &self,
        read: impl Fn() -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        loop {
            self.needs_a_budget()?;
            let touches = self.place.touches();
            let read = read();
            self.needs_a_budget()?;
            if self.place.touches() == touches {
                return read;
            }
        }
    }

    /// Does something with the store, and once more when it failed since the file was touched meanwhile. What
    /// is done is done.
    pub(crate) fn steadily<T, E>(
        &self,
        store: &mut Store,
        mut run: impl FnMut(&mut Store) -> Result<T, E>,
    ) -> Result<T, E> {
        loop {
            let touches = self.place.touches();
            let done = run(store);
            if done.is_ok() || self.is_in_place(store).is_err() || self.place.touches() == touches {
                return done;
            }
        }
    }

    /// The same as [`Self::needs_a_budget`], for whoever has the store.
    pub(crate) fn is_in_place(&self, store: &mut Store) -> Result<(), Problem> {
        // Somebody else may have come here first.
        if let Some(why) = self.missing() {
            return Err(why);
        }
        let found = self.place.look();
        if found == Found::AsLeft {
            return Ok(());
        }
        let left = match store.leave(&self.clock().now().name()) {
            // It is the same budget, and was opened again. There is nothing to say about that.
            Ok(None) => {
                *held(&self.known) = Known::Whole;
                return Ok(());
            }
            Ok(Some(kept)) => Ok(kept),
            Err(error) => Err(error),
        };
        let kept = match (found, &left) {
            // A copy gets its budget again, and what is there now is kept with the log that is beside it.
            (Found::Written, Err(_)) if self.is_copy() => String::new(),
            (Found::Written, Err(error)) => return Err(is_not_known(error)),
            (_, left) => kept(left.as_ref()),
        };
        let why = match self.is_copy() {
            true => {
                self.has_found_damage();
                not_here(None)
            }
            false => is_another(found, &kept),
        };
        // Whoever reads the answer may be a program, and after a new start nobody has it any more.
        let _ = self.log_admin(Who::Owner, &format!("{}{kept}", happened(found)));
        // What could not be kept stays open. It is tried again as it closes.
        if left.is_ok()
            && let Ok(nothing) = Store::nowhere()
        {
            *store = nothing;
        }
        held(&self.readers).clear();
        Err(self.has_none(why))
    }

    /// The same for whoever cannot let go of the file now, which the next one does. What was read before
    /// this may be of another file, and nothing is noted of that in `queue.db`.
    pub(crate) fn was_in_place(&self) -> Result<(), Problem> {
        match self.place.look() {
            Found::AsLeft => Ok(()),
            _ if self.is_copy() => Err(not_here(None)),
            found => Err(is_another(found, "")),
        }
    }

    /// The file has what no write of this program explains, and it is as this program left it. So
    /// another program wrote to its log, as SQLite does it. Both are left as they are.
    pub(crate) fn is_written_by_another(&self) -> Problem {
        let why = match self.is_copy() {
            true => {
                self.has_found_damage();
                not_here(None)
            }
            false => is_another(Found::Written, ""),
        };
        self.has_none(why)
    }

    /// From now on nothing of the budget can be asked.
    fn has_none(&self, why: Problem) -> Problem {
        *self.missing.write().unwrap_or_else(PoisonError::into_inner) = Some(why.clone());
        *self.latest.write().unwrap_or_else(PoisonError::into_inner) = Latest::default();
        let gone = self
            .when_gone
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(told) = &*gone {
            told();
        }
        why
    }

    /// Whether the budget of this copy is damaged. All of the file is read for that, once, and again
    /// when a read of it failed.
    pub(crate) fn is_damaged(&self) -> bool {
        if !self.is_copy() || !self.has_a_budget() {
            return false;
        }
        // Until it is known, so that two who ask at once read the file once.
        let mut known = held(&self.known);
        if *known == Known::Nothing {
            *known = match can_be_read(self.path()) {
                Ok(true) => Known::Whole,
                Ok(false) if self.place.look() == Found::AsLeft => Known::Damaged,
                // The disk does not answer, or somebody writes to the file. That says nothing of what is in it.
                Ok(false) | Err(_) => Known::Nothing,
            };
        }
        *known == Known::Damaged
    }

    /// Notes that something could not be read. Whether it was the fault of the file is looked at when
    /// somebody asks for it next.
    pub(crate) fn doubts_its_file(&self) {
        let mut known = held(&self.known);
        if *known == Known::Whole {
            *known = Known::Nothing;
        }
    }

    /// Whether the budget of this copy was here and is damaged or gone now, for somebody who could not read
    /// something.
    pub fn has_lost_its_file(&self) -> bool {
        self.doubts_its_file();
        self.is_damaged() || (self.is_copy() && *held(&self.known) == Known::Damaged)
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::path::Path;

    use jiff::tz::TimeZone;

    use super::*;
    use crate::sample;

    /// It happens after the first look, in the middle of a read. What was read may be half of each file.
    #[test]
    fn it_is_looked_at_again_before_anything_is_answered() {
        let folder = tempfile::tempdir().unwrap();
        let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
        let (path, times) = (commands.path(), Cell::new(0));
        let does = |what: fn(&Path)| {
            times.set(0);
            commands.reading(|_| {
                if times.replace(times.get() + 1) == 0 {
                    what(path);
                }
                Ok(())
            })
        };
        does(|_| ()).unwrap();
        assert_eq!(times.get(), 1);
        // It is the same budget, and nobody knows what was read of it.
        does(|path| fs::write(path, fs::read(path).unwrap()).unwrap()).unwrap();
        assert_eq!(times.get(), 2);
        let gone = does(|path| fs::remove_file(path).unwrap());
        assert_eq!(gone.unwrap_err().code, Code::NoBudget);
        assert_eq!(times.get(), 1);
        assert!(!commands.has_a_budget());
    }

    /// Only what failed, and only for that reason.
    #[test]
    fn what_failed_since_the_file_was_touched_is_done_again() {
        let folder = tempfile::tempdir().unwrap();
        let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
        let path = commands.path();
        for (is_touched, fails, expected) in [
            (true, true, 2),
            (true, false, 1),
            (false, true, 1),
            (false, false, 1),
        ] {
            let mut times = 0;
            let done = commands.steadily(&mut held(&commands.store), |_| {
                times += 1;
                if is_touched && times == 1 {
                    fs::write(path, fs::read(path).unwrap()).unwrap();
                }
                if fails && times == 1 { Err(()) } else { Ok(()) }
            });
            assert_eq!(times, expected, "{is_touched}, {fails}");
            assert_eq!(done.is_err(), fails && !is_touched);
            commands.needs_a_budget().unwrap();
        }
    }
}
