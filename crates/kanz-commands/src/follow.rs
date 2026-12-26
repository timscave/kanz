//! What a copy does with its own budget: it writes what the log of the main server brought, and it
//! begins and stops to follow one (`docs/architecture/sync.md`). `kanz-sync` says when.

use std::sync::PoisonError;

use kanz_core::Id;
use kanz_ops::{Code, Problem};
use kanz_store::{
    Accepted, Follows, Last, Logged, Standing, Store, StoreError, Waiting, step, twice,
};

use crate::admin::Moment;
use crate::commands::{Role, held, said};
use crate::{Commands, problem};

/// How many changes of the log are written together at most. Nobody else gets the budget meanwhile. With a small
/// budget all of them are worked out in less than a single wait for a slow disk. With 30 000 transactions each
/// took about half a millisecond, and 64 of them 37 ms, on a computer that was busy (#228). A copy takes in many
/// hundreds a second that way, and an import on the main server saves less than a hundred.
pub const TOGETHER: usize = 64;

/// What this machine has, for a main server to be compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holds {
    pub standing: Standing,
    /// Nothing on a machine that is no copy.
    pub follows: Option<Follows>,
    /// The name of the join by which it follows. What the main server says is written only for the one
    /// it was asked for: see [`Commands::accept`].
    pub joined: Option<String>,
    /// Whether there is a budget that can be read. The one of a copy may have been damaged while it is
    /// served.
    pub is_here: bool,
    /// Whether one was started in it. One that was not counts as none.
    pub is_started: bool,
    /// The last version of the budget here, or the one in `queue.db` when that is lost.
    pub last: Option<Last>,
    pub synced_at: Option<i64>,
}

/// How much there is in a budget, for somebody who is asked whether another one may take its place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    pub accounts: usize,
    /// How many changes its History has.
    pub changes: i64,
    /// When it was last changed.
    pub changed: Option<Moment>,
    /// What this machine has that is in no budget file: the changes that wait, and the conflicts.
    pub waiting: Waiting,
}

/// A copy whose budget still has to come. `next` is what a person has to do for that, if anything.
pub fn not_here(next: Option<&str>) -> Problem {
    Problem::new(Code::NoBudget, "The budget is not on this computer yet.")
        .next(next.unwrap_or("It comes by itself once the main server answers."))
}

impl Holds {
    /// The last version of this budget that the machine had. `queue.db` knows of it before `kanz.db` has it, and
    /// still does when that one is an older file (R10). What waits here may have been made on it.
    pub fn last_known(&self) -> Option<Last> {
        let of_the_queue = self.follows.as_ref().and_then(|one| one.last.clone());
        later(of_the_queue, self.last.clone())
    }
}

/// What `queue.db` has when it is later, and otherwise what is in the budget.
fn later(of_the_queue: Option<Last>, here: Option<Last>) -> Option<Last> {
    let version = here.as_ref().map_or(0, |here| here.version);
    of_the_queue.filter(|one| one.version > version).or(here)
}

impl Commands {
    /// Why nothing of the budget can be asked, if so.
    pub(crate) fn missing(&self) -> Option<Problem> {
        let missing = self.missing.read().unwrap_or_else(PoisonError::into_inner);
        missing.clone()
    }

    /// Whether there is a budget here, as far as is known. [`Self::needs_a_budget`] looks.
    pub fn has_a_budget(&self) -> bool {
        self.missing().is_none()
    }

    /// Says what has to be done before the budget of a copy comes. See [`not_here`].
    pub fn waits_for(&self, next: Option<&str>) {
        let mut missing = self.missing.write().unwrap_or_else(PoisonError::into_inner);
        if missing.is_some() && self.is_copy() {
            *missing = Some(not_here(next));
        }
    }

    /// What this machine has, to compare it with a main server. A main server whose budget has another
    /// file in its place has nothing to say here: what is there is for a person to decide.
    pub fn holds(&self) -> Result<Holds, Problem> {
        let mut is_here = self.needs_a_budget().is_ok() && !self.is_damaged();
        // One after the other: another program may hold up the file of the machine, and nobody's write
        // waits for that.
        let (last, is_started) = {
            let mut store = held(&self.store);
            // Another file may have been found while this waited.
            match self.is_in_place(&mut store) {
                Err(why) if !self.is_copy() => return Err(why),
                there => is_here &= there.is_ok(),
            }
            let mut is_damage = false;
            let last = match is_here {
                true => self.steadily(&mut store, |store| {
                    twice(|| store.last()).map_err(|error| {
                        is_damage = error.is_damage();
                        problem(error)
                    })
                }),
                false => Ok(None),
            };
            let last = match last {
                Err(_) if self.is_copy() && (is_damage || !self.has_a_budget()) => {
                    self.has_found_damage();
                    is_here = false;
                    None
                }
                last => last?,
            };
            (last, store.budget().settings().is_some())
        };
        let machine = held(&self.machine);
        let follows = machine.follows().map_err(problem)?;
        let standing = machine.standing().map_err(problem)?;
        self.set_role(Role::of(&standing));
        Ok(Holds {
            standing,
            is_here,
            is_started,
            last: last.or_else(|| follows.as_ref()?.last.clone()),
            synced_at: machine.synced_at().map_err(problem)?,
            joined: machine.joined().map_err(problem)?,
            follows,
        })
    }

    pub fn contents(&self) -> Result<Contents, Problem> {
        self.read_in_place(|| self.contents_once())
    }

    fn contents_once(&self) -> Result<Contents, Problem> {
        let store = self.opened()?;
        let says = "SELECT (SELECT count(*) FROM changes),
            (SELECT at FROM applications ORDER BY version DESC LIMIT 1)";
        let says = (store.connection()).query_row(says, [], |row| Ok((row.get(0)?, row.get(1)?)));
        let (changes, changed): (_, Option<i64>) = says.map_err(|error| problem(error.into()))?;
        Ok(Contents {
            accounts: store.budget().accounts().len(),
            changes,
            changed: changed.map(|at| self.moment(at)),
            waiting: held(&self.machine).how_many_wait().map_err(problem)?,
        })
    }

    /// Writes what the log of the main server brought, in order, and tells about each. `synced` is the
    /// moment, when this is all that the main server has.
    ///
    /// `joined` is the join that the log was opened for, from [`Self::holds`]. It is compared with the
    /// one in `queue.db` while nobody else can write or join: a log that comes late, from a main server
    /// that is none of this machine any more, writes nothing.
    ///
    /// It stops at the first that does not follow the budget here or does not fit it. Those before it
    /// stay. Those that are written together are on the disk before anybody sees one of them, and when
    /// they do not get there the budget is the one from before.
    ///
    /// Answers whether changes of this machine are queued again: they waited for one that was set aside, and
    /// that one came from another machine (R29).
    pub fn accept(
        &self,
        joined: &str,
        all: &[Logged],
        synced: Option<i64>,
    ) -> Result<bool, StoreError> {
        let mut are_queued_again = false;
        for part in all.chunks(TOGETHER) {
            are_queued_again |= self.accept_together(joined, part)?;
        }
        if let Some(at) = synced.filter(|_| !all.is_empty()) {
            held(&self.machine).is_synced_at(joined, at);
        }
        Ok(are_queued_again)
    }

    fn accept_together(&self, joined: &str, all: &[Logged]) -> Result<bool, StoreError> {
        let (Some(first), Some(last)) = (all.first(), all.last()) else {
            return Ok(false);
        };
        // Whoever joins or leaves has this too, or has the budget alone.
        let mut store = held(&self.store);
        // Before the versions, which say nothing about the history of another one.
        if held(&self.machine).joined()?.as_deref() != Some(joined) {
            return Err(StoreError::NotFollowed);
        }
        // Nothing follows a budget that is not here.
        let came = first.version;
        let is_gone = |_| StoreError::NotNext { after: 0, came };
        self.is_in_place(&mut store).map_err(is_gone)?;
        let after = store.budget().version;
        let is_next = first.version == after + 1;
        #[cfg(debug_assertions)]
        let is_next = is_next || kanz_store::is_left_out(kanz_store::Rule::NextVersion);
        if !is_next {
            return Err(StoreError::NotNext {
                after,
                came: first.version,
            });
        }
        // Once for all of them (R10). The versions in between are known by the file.
        let last = Last {
            version: last.version,
            stamp: last.stamp.clone(),
        };
        held(&self.machine).comes_to(joined, &last)?;
        let waiting = held(&self.machine).keys_without_a_version()?;
        // All of them in one transaction, so it is one write that is saved once.
        let (accepted, there) = self.once(&mut store, |store| store.accept_all(all));
        there.map_err(is_gone)?;
        let Accepted { applied, stopped } = accepted.flatten()?;
        step("the log is in kanz.db");
        // R14: whoever waits for one of these is answered from here on, and finds it in the budget.
        let at = self.clock().now().at;
        let (mut over, mut released) = (Ok(()), Vec::new());
        for logged in &all[..applied.len()] {
            if let Some(key) = logged.key.as_ref().filter(|key| waiting.contains(key)) {
                match self.is_over(&store, key, logged.version, at) {
                    Ok(waited) => released.extend(waited),
                    Err(error) => over = over.and(Err(error)),
                }
            }
        }
        // They are in the budget, whatever became of the rows. Those are looked for again (R14).
        let said = all.iter().map(|one| said(one.kind, &one.change.did));
        self.publish_all(store.connection(), applied.into_iter().zip(said).collect());
        let are_queued_again = self.let_go(&released);
        over?;
        stopped.map_or(Ok(are_queued_again), Err)
    }

    /// `kanz.db` has a change of this machine. Its row says so soon, or at once where something may need it.
    /// Answers with those that waited for it alone.
    fn is_over(
        &self,
        store: &Store,
        key: &str,
        version: u64,
        at: i64,
    ) -> Result<Vec<Id>, StoreError> {
        let machine = held(&self.machine);
        if machine.is_over_soon(key, version, at)? {
            return Ok(Vec::new());
        }
        let released = machine.is_over(store.connection(), key, version, at)?;
        Ok(released.unwrap_or_default())
    }

    /// Makes this machine a copy, with the budget as it is: the main server has all of its history.
    /// `follows` has the version that was compared with it. False, and nothing is done, when something
    /// was written since. A later one that this machine had stays known: see [`Holds::last_known`].
    pub fn follow_main(&self, follows: &Follows, count: i64, did: &str) -> Result<bool, Problem> {
        let no_write = self.opened()?;
        let is_as_it_was = no_write.last().map_err(problem)? == follows.last;
        #[cfg(debug_assertions)]
        let is_as_it_was = is_as_it_was || kanz_store::is_left_out(kanz_store::Rule::ComparedAgain);
        if !is_as_it_was {
            return Ok(false);
        }
        let at = self.clock().now().at;
        let machine = held(&self.machine);
        let had = machine.follows().map_err(problem)?;
        let follows = Follows {
            last: later(had.and_then(|had| had.last), follows.last.clone()),
            main: follows.main.clone(),
        };
        if let Err(error) = machine.follow(&follows, count, at, did) {
            // A commit that failed may be found after all.
            let _ = self.read_role(&machine);
            return Err(problem(error));
        }
        self.set_role(Role::Copy);
        Ok(true)
    }

    /// Makes a copy a main server of its own, with the budget as it is, and makes what waits there (R43).
    /// Nobody gets in between.
    pub fn leave_main(&self, did: &str) -> Result<(), Problem> {
        let mut store = self.opened()?;
        let at = self.clock().now().at;
        let machine = held(&self.machine);
        let left = machine.leave(&mut store, at, did);
        // Also when it failed: `queue.db` may have it already, and then the machine is no copy.
        let known = self.read_role(&machine);
        drop(machine);
        if self.role() == Role::Main {
            // What fails now, as on a full disk, still waits, and is tried again by the next start.
            let _ = self.make_all(&mut store);
        }
        left.map_err(problem)?;
        known
    }
}
