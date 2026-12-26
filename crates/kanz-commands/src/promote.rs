//! A copy that takes the place of its main server, and what the two hear of each other from then on (R40,
//! R41 in `docs/architecture/sync.md`). `kanz-sync` asks the other machine.

use std::path::PathBuf;

use kanz_ops::Problem;
use kanz_store::{OldMain, step};

use crate::commands::{Role, held};
use crate::copy::{Hello, is_possible};
use crate::{Commands, Who, backups, problem};

/// The machine that this one took the place of, and what it has to hear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToTell {
    pub old: OldMain,
    /// The identity of the budget it was the main server of.
    pub budget: String,
    /// The highest count of it that is known here.
    pub count: i64,
}

/// What came of telling it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// It is not the main server of this budget any more. It is told nothing more.
    Knows,
    /// It has another budget by now, or none, so it has nothing to do with this one. It is told nothing more.
    Elsewhere,
    /// A backup was restored there more often than was known here, so the count here is higher now. It has to
    /// hear that.
    Raised,
    /// A person made it the main server after this one: this machine is the one that stops.
    Stopped,
    /// It is a main server of the same budget too, and only a person can say which one it is to be.
    Two,
    /// It answers, and does not take the token of this machine any more. So nobody can tell it.
    Refuses,
    /// It does not answer, or says that it is the main server all the same. It is told again.
    NotYet,
}

impl Commands {
    /// Makes this machine the main server of the budget it has, after a backup of that, and makes what waits
    /// (R43). `above` is a count that another machine named. Answers with the backup.
    ///
    /// Killed before the one transaction in `queue.db` it is what it was. After that the next start does what
    /// is left, before it answers anybody.
    pub fn take_over(&self, above: i64, did: &str) -> Result<PathBuf, Problem> {
        self.needs_a_budget()?;
        backups::make(self, Who::Owner, true)?;
        step("the copy is backed up");
        // Another file may have come there meanwhile. That one takes over nothing.
        let mut store = self.opened()?;
        let at = self.clock().now().at;
        let machine = held(&self.machine);
        let taken = machine.take_over(&mut store, above, at, did);
        // Also when it failed: `queue.db` may have it already.
        let known = self.read_role(&machine);
        drop(machine);
        if self.role() == Role::Main {
            // What fails now, as on a full disk, still waits, and is tried again by the next start.
            let _ = self.make_all(&mut store);
        }
        taken.map_err(problem)?;
        known?;
        Ok(backups::of_today(self))
    }

    /// The machine that has to hear that this one took its place, if there is one.
    pub fn whom_to_tell(&self) -> Result<Option<ToTell>, Problem> {
        let machine = held(&self.machine);
        let old = machine.old_main().map_err(problem)?;
        let standing = machine.standing().map_err(problem)?;
        let count = standing.count();
        Ok(Option::zip(old, standing.budget).map(|(old, budget)| ToTell { old, budget, count }))
    }

    /// What the answer of that machine means.
    pub fn old_main_said(&self, told: &ToTell, hello: &Hello) -> Result<Heard, Problem> {
        let mut store = held(&self.store);
        // Only a higher count is written to `kanz.db`. What else it says is heard without a budget too.
        let there = self.is_in_place(&mut store);
        let machine = held(&self.machine);
        let is_asked = machine.old_main().map_err(problem)?.as_ref() == Some(&told.old);
        let now = machine.standing().map_err(problem)?;
        if !is_asked || now.budget.as_ref() != Some(&told.budget) {
            // Somebody connected since.
            return Ok(Heard::Knows);
        }
        let forget = || machine.forget_the_old_main(&told.old).map_err(problem);
        if hello.budget != told.budget {
            forget()?;
            return Ok(Heard::Elsewhere);
        }
        if !hello.current {
            forget()?;
            return Ok(Heard::Knows);
        }
        let count = now.count();
        if hello.replaced < count || !is_possible(hello.replaced, now.replaced) {
            return Ok(Heard::NotYet);
        }
        // Whoever made it the main server knew of this one when it had heard of the count here.
        let knew = hello.heard.map(|heard| heard >= count);
        if hello.replaced > count && knew == Some(true) {
            machine.heard_of(hello.replaced).map_err(problem)?;
            forget()?;
            self.read_role(&machine)?;
            return Ok(Heard::Stopped);
        }
        if self.role() != Role::Main {
            return Ok(Heard::NotYet);
        }
        // The address may belong to another machine by now, such as a second copy that was promoted.
        if knew != Some(false) || told.old.name.as_ref() != Some(&hello.name) {
            return Ok(Heard::Two);
        }
        there?;
        let at = self.clock().now().at;
        let did = "Stayed the main server: a backup was restored on the old one";
        let raised = machine.raise(&mut store, hello.replaced, at, did);
        raised.map_err(problem)?;
        Ok(Heard::Raised)
    }

    /// A person said that this one stays where [`Heard::Two`] are. The count goes above both, so that the
    /// other one stops once it hears of it. False when there is nothing to go above.
    pub fn stays_the_main_server(&self, other: &Hello) -> Result<bool, Problem> {
        let mut store = self.opened()?;
        let machine = held(&self.machine);
        let now = machine.standing().map_err(problem)?;
        let is_its_budget = now.budget.as_ref() == Some(&other.budget);
        if self.role() != Role::Main || !is_its_budget || !is_possible(other.replaced, now.replaced)
        {
            return Ok(false);
        }
        let at = self.clock().now().at;
        let did = "Stayed the main server: a person chose it, where another one was one too";
        let raised = machine.raise(&mut store, other.replaced, at, did);
        raised.map_err(problem)?;
        Ok(true)
    }
}
