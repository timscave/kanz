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
    /// It is not the main server of this budget any more, or this machine has nothing to do with it. It is
    /// told nothing more.
    Knows,
    /// It had the same count, so the one here is higher now. It has to hear that.
    Raised,
    /// It has a higher count: this machine is the one that stops.
    Stopped,
    /// Another machine is a main server of the same budget with the same count. Only a person can say which
    /// one it is to be.
    Two,
    /// It says that it is the main server all the same. It is told again.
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
        let mut store = held(&self.store);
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
        Ok(
            Option::zip(old, standing.budget).map(|(old, budget)| ToTell {
                old,
                budget,
                count: standing.replaced.max(standing.seen),
            }),
        )
    }

    /// What the answer of that machine means.
    pub fn old_main_said(&self, told: &ToTell, hello: &Hello) -> Result<Heard, Problem> {
        let mut store = held(&self.store);
        let machine = held(&self.machine);
        let is_asked = machine.old_main().map_err(problem)?.as_ref() == Some(&told.old);
        let now = machine.standing().map_err(problem)?;
        if !is_asked || now.budget.as_ref() != Some(&told.budget) {
            // Somebody connected since.
            return Ok(Heard::Knows);
        }
        let forget = || machine.forget_the_old_main(&told.old).map_err(problem);
        if hello.budget != told.budget || !hello.current {
            forget()?;
            return Ok(Heard::Knows);
        }
        let count = now.replaced.max(now.seen);
        if hello.replaced > count && is_possible(hello.replaced, now.replaced) {
            machine.heard_of(hello.replaced).map_err(problem)?;
            forget()?;
            self.read_role(&machine)?;
            return Ok(Heard::Stopped);
        }
        if hello.replaced != count || self.role() != Role::Main {
            return Ok(Heard::NotYet);
        }
        // The address may belong to another machine by now, such as a second copy that was promoted.
        if told.old.name.as_ref() != Some(&hello.name) {
            return Ok(Heard::Two);
        }
        let at = self.clock().now().at;
        let did = "Stayed the main server: the old one came back as new as this one";
        machine.raise(&mut store, at, did).map_err(problem)?;
        Ok(Heard::Raised)
    }
}
