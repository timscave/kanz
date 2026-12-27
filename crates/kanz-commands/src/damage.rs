//! Whether the budget file here is still the one that is served, and can be read (R4 in
//! `docs/architecture/sync.md`). A copy gets its budget again when it is not. A main server has nobody
//! to get it from: it stops, and says so.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{MutexGuard, PoisonError};

use kanz_ops::{Code, Problem};
use kanz_store::{Found, KeptBudget, Store, StoreError, can_be_read, step};

use crate::commands::{Latest, held};
use crate::{Commands, Who, not_here, problem};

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

/// How often something is done again for a file that is touched once more each time. Nobody waits for ever.
const TRIES: usize = 5;

/// Nothing was done, or all of it went back.
fn is_never_at_rest() -> Problem {
    Problem::new(
        Code::Busy,
        "Another program writes to kanz.db again and again, so this was not done.",
    )
    .next("Find out which program that is, such as one that syncs files, and try again.")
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
    Problem::new(
        Code::NoBudget,
        format!(
            "Something else than Kanz wrote kanz.db while Kanz was running. Kanz cannot go on, and cannot \
             let go of the file yet: {error}."
        ),
    )
    .next(
        "It is tried again every few seconds. If this stays, see whether another program still uses \
         kanz.db, whether the disk can be read, and whether there is room in backups/. Until then \
         kanz.db-wal may have changes that are in no other file. Do not delete it.",
    )
}

/// Somebody did something to an `offline.db`, or removed it. Nothing is only in it, so it is not compared and not
/// kept: the server makes it again, and this is said to whoever came upon it.
fn is_made_again() -> Problem {
    Problem::new(
        Code::Internal,
        "offline.db is not as Kanz left it, so it is made again.",
    )
    .next("Try again in a moment.")
}

/// For whoever asked for a change that was committed, when nobody can say what became of it.
fn may_be_made(why: Problem) -> Problem {
    let message = format!(
        "{} A change that was asked for right before that may have been made. Look for it before you make it \
         again.",
        why.message
    );
    Problem { message, ..why }
}

/// What is said of it wherever that is written down.
fn kept(left: Result<&KeptBudget, &StoreError>) -> String {
    let KeptBudget { whole, log } = match left {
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
    if whole.is_none() {
        says += " The budget that was open was written over, and could not be kept. Look for its latest backup \
                 in backups/.";
    }
    if let Some(log) = log {
        says += &last_changes(log);
    }
    says
}

fn last_changes(log: &Path) -> String {
    format!(
        " The last changes from before that are kept in {}, and may be in no other file. Do not delete it \
         before you know that nothing is missing.",
        log.display()
    )
}

impl Commands {
    /// Kanz may have been ended while it compared the file, right when the log had lost its name. The start
    /// after that finds it, and says so.
    pub(crate) fn keeps_a_log_from_before(&self) {
        let when = self.clock().now().name();
        // What cannot be kept now is found by the next start.
        if let Ok(Some(log)) = self.place.keeps_a_log_from_before(&when) {
            let happened = "Kanz was ended while something else than Kanz wrote kanz.db.";
            let _ = self.log_admin(Who::Owner, &format!("{happened}{}", last_changes(&log)));
        }
    }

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

    /// What is due every few seconds, also when nobody asks for anything. The file is looked at, and the last
    /// changes are put into it, so that an older copy of it is known for one.
    ///
    /// Under an `offline.db` the budget it was made from is looked after as well. What became of that one is
    /// told to whoever asks for it.
    pub fn looks_after_the_file(&self) -> Result<(), Problem> {
        let confirmed = self.confirmed();
        let put_in = confirmed
            .opened()
            .is_ok_and(|store| store.puts_the_log_in());
        // The budget is let go of in between, since each of the two waits for the disk.
        if put_in && let Ok(store) = confirmed.opened() {
            // Without it the next change does it.
            let _ = store.begins_the_log();
        }
        self.needs_a_budget()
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
        for _ in 0..TRIES {
            self.needs_a_budget()?;
            let touches = self.place.touches();
            let read = read();
            self.needs_a_budget()?;
            if self.place.touches() == touches {
                return read;
            }
        }
        Err(is_never_at_rest())
    }

    /// Does something with the store and looks at the file, and does it again when that was touched meanwhile.
    /// Only `may_repeat` knows whether something is saved by then, so nobody has this but those below.
    fn again<T>(
        &self,
        store: &mut Store,
        mut run: impl FnMut(&mut Store) -> T,
        may_repeat: impl Fn(&T) -> bool,
    ) -> (T, Result<(), Problem>) {
        let mut tries = 1;
        loop {
            let touches = self.place.touches();
            let did = run(store);
            let there = self.is_in_place(store);
            // An `offline.db` is never opened again. So nothing runs twice on it, where a row would be queued twice.
            if there.is_err() || self.place.touches() == touches || !may_repeat(&did) {
                return (did, there);
            }
            if tries == TRIES {
                return (did, Err(is_never_at_rest()));
            }
            tries += 1;
        }
    }

    /// Looks something up or works something out, for whoever has the store. It is asked again when the file
    /// was only touched. With the store that it gets nothing can be saved.
    pub(crate) fn steadily<T>(
        &self,
        store: &mut Store,
        mut ask: impl FnMut(&Store) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let (answer, there) = self.again(store, |store| ask(store), |_| true);
        there.and(answer)
    }

    /// The same for what has to write to find it out. All of it is taken back.
    pub(crate) fn tries<T>(
        &self,
        store: &mut Store,
        mut write: impl FnMut(&mut Store) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let run = |store: &mut Store| store.attempt(false, &mut write);
        let (answer, there) = self.again(store, run, |_| true);
        there.and(answer.map_err(problem).flatten())
    }

    /// Writes something in one transaction, and says what a look at the file said after it. **What is committed
    /// is never written again, whatever that is.** It runs again only when all of it went back, so that nothing
    /// of it is anywhere, and the file was only touched.
    pub(crate) fn once<T, E>(
        &self,
        store: &mut Store,
        mut write: impl FnMut(&mut Store) -> Result<T, E>,
    ) -> (Result<Result<T, E>, StoreError>, Result<(), Problem>) {
        let run = |store: &mut Store| {
            let done = store.attempt(true, &mut write);
            if matches!(done, Ok(Ok(_))) {
                step("it is committed");
            }
            done
        };
        self.again(store, run, |done| !matches!(done, Ok(Ok(_))))
    }

    /// Saves something once. Beside it is what whoever asked for it is told, once everybody else knows of it.
    ///
    /// The file was as it was left when it was committed. When nobody can tell right after that whose the file
    /// is now, it is still saved: it is in the log of this budget. Either that is put into the file later, or it
    /// goes to `backups/` and the person is told. A refusal would have it made a second time.
    pub(crate) fn saves<T>(
        &self,
        store: &mut Store,
        write: impl FnMut(&mut Store) -> Result<T, Problem>,
    ) -> Result<(T, Result<(), Problem>), Problem> {
        let (done, there) = self.once(store, write);
        match (done.map_err(problem).flatten(), there) {
            (Ok(_), Err(why)) if !self.has_a_budget() => Err(may_be_made(why)),
            (Ok(done), Err(why)) if !self.place.has_what_was_saved() => {
                Ok((done, Err(may_be_made(why))))
            }
            (Ok(done), _) => Ok((done, Ok(()))),
            (Err(error), there) => there.and(Err(error)),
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
        if self.is_offline() {
            // Without `kanz.db` there is nothing to make it of, and it is the last whole budget. So it goes on
            // when it was only touched.
            let is_the_last = || self.confirmed().has_lost_its_file();
            if found == Found::Written && is_the_last() && store.goes_on_as_it_is().unwrap_or(false)
            {
                return Ok(());
            }
            self.has_found_damage();
            return Err(is_made_again());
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
            _ if self.is_offline() => Err(is_made_again()),
            _ if self.is_copy() => Err(not_here(None)),
            found => Err(is_another(found, "")),
        }
    }

    /// The file has what no write of this program explains, and it is as this program left it. So
    /// another program wrote to its log, as SQLite does it. Both are left as they are.
    pub(crate) fn is_written_by_another(&self) -> Problem {
        if self.is_offline() {
            self.has_found_damage();
            return is_made_again();
        }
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
        self.had.fetch_max(self.budget().version, Ordering::AcqRel);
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

    /// Notes that the file was just made here, so that nobody has to read it for that.
    pub(crate) fn has_a_new_file(&self) {
        *held(&self.known) = Known::Whole;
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;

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

    /// What is only asked is asked again. What is saved is not, and what failed is, since it went back.
    #[test]
    fn only_what_is_not_saved_is_done_again() {
        let folder = tempfile::tempdir().unwrap();
        let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
        let path = commands.path();
        for (is_touched, fails, asks, saves) in [
            (true, true, 2, 2),
            (true, false, 2, 1),
            (false, true, 1, 1),
            (false, false, 1, 1),
        ] {
            for (is_asked, expected) in [(true, asks), (false, saves)] {
                let mut times = 0;
                let mut run = || {
                    times += 1;
                    if is_touched && times == 1 {
                        fs::write(path, fs::read(path).unwrap()).unwrap();
                    }
                    match fails && times == 1 {
                        true => Err(Problem::new(Code::Internal, "It failed.")),
                        false => Ok(()),
                    }
                };
                let mut store = held(&commands.store);
                let done = match is_asked {
                    true => commands.steadily(&mut store, |_| run()),
                    false => (commands.saves(&mut store, |_| run())).and_then(|(_, told)| told),
                };
                drop(store);
                assert_eq!(times, expected, "{is_touched}, {fails}, {is_asked}");
                assert_eq!(done.is_err(), fails && !is_touched);
                commands.needs_a_budget().unwrap();
            }
        }
    }

    /// Each time there is a moment of rest, and it is touched again before the answer is there.
    #[test]
    fn nobody_waits_for_ever_while_it_is_touched_again_and_again() {
        let folder = tempfile::tempdir().unwrap();
        let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
        let path = commands.path();
        let times = Cell::new(0);
        let touches = || {
            times.set(times.get() + 1);
            fs::write(path, fs::read(path).unwrap()).unwrap();
            Ok(())
        };
        let read = || commands.reading(|_| touches());
        let ask = || commands.steadily(&mut held(&commands.store), |_| touches());
        for does in [&read as &dyn Fn() -> Result<(), Problem>, &ask] {
            times.set(0);
            assert_eq!(does().unwrap_err().code, Code::Busy);
            assert_eq!(times.get(), TRIES);
            commands.needs_a_budget().unwrap();
        }
    }

    /// A program begins to write to the file before the commit, and goes on for longer than anybody waits.
    /// Nothing is saved, and nobody is told that it may be.
    #[cfg(debug_assertions)]
    #[test]
    fn what_is_not_committed_is_refused() {
        use std::time::{Duration, SystemTime};

        let folder = tempfile::tempdir().unwrap();
        let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
        let (path, mut times) = (commands.path().to_owned(), 0);
        let touch = move || {
            let file = fs::File::options().write(true).open(&path);
            let later = SystemTime::now() + Duration::from_secs(5);
            file.unwrap().set_modified(later).unwrap();
        };
        let refused = commands.saves(&mut held(&commands.store), |store| {
            times += 1;
            let sql = store.connection();
            sql.execute("UPDATE budget SET replaced = replaced", [])
                .unwrap();
            touch();
            // It is written between each two looks, however busy the computer is.
            let touch = touch.clone();
            kanz_store::at_each_step(Some(Box::new(move |step| {
                if kanz_store::STEPS_OF_A_LOOK.contains(&step) {
                    touch();
                }
            })));
            Ok(())
        });
        kanz_store::at_each_step(None);
        let refused = refused.unwrap_err();
        assert_eq!((times, refused.code), (1, Code::NoBudget));
        assert!(
            refused.message.contains("cannot go on"),
            "{}",
            refused.message
        );
        assert!(!refused.message.contains("may have been made"));
        commands.needs_a_budget().unwrap();
    }
}
