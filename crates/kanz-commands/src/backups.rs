//! A backup of the budget a day, beside it. Each one is opened and checked as it is made: that is
//! also the daily check of the books, and it holds up no write.

use std::fs;
use std::path::{Path, PathBuf};

use kanz_core::Date;
use kanz_ops::Problem;
use kanz_store::{
    Here, Replacement, Standing, Store, WITH_IDENTITY, copy_file, file_version, first_stamp,
    new_file, open_reader, open_to_replace, remove_whole, take_the_place,
};

use crate::admin::{Backup, Backups};
use crate::commands::held;
use crate::{Commands, Now, TheInputs, Who, problem};

const KEPT: usize = 30;

pub(crate) fn folder(commands: &Commands) -> PathBuf {
    commands.path().with_file_name("backups")
}

/// The backup of the day.
pub(crate) fn of_today(commands: &Commands) -> PathBuf {
    folder(commands).join(format!("kanz-{}.db", commands.clock().now().today))
}

fn fault(error: std::io::Error) -> Problem {
    problem(error.into())
}

/// The day of a backup, from its name: `kanz-2026-12-15.db`.
fn day_of(name: &str) -> Option<Date> {
    name.strip_prefix("kanz-")?
        .strip_suffix(".db")?
        .parse()
        .ok()
}

/// The backups of a folder, the newest first.
pub fn backups_in(folder: &Path) -> Vec<Backup> {
    let mut backups: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            Some(Backup {
                date: day_of(&name)?,
                bytes: file.metadata().ok()?.len(),
                name,
            })
        })
        .collect();
    backups.sort_by_key(|backup| std::cmp::Reverse(backup.date));
    backups
}

pub(crate) fn list(commands: &Commands) -> Result<Backups, Problem> {
    let folder = folder(commands);
    Ok(Backups {
        files: backups_in(&folder),
        folder: folder.display().to_string(),
        kept: u32::try_from(KEPT).unwrap_or(u32::MAX),
    })
}

/// Makes the backup of the day, checks it, and removes the oldest past the ones kept. `again` makes
/// it also when there is one.
///
/// It is always of `kanz.db`. A backup has only its day for a name, so one of an `offline.db` would take the
/// place of the one of the budget (R5).
pub(crate) fn make(commands: &Commands, who: Who, again: bool) -> Result<(), Problem> {
    let commands = commands.confirmed();
    commands.needs_a_budget()?;
    let _alone = held(&commands.backing_up);
    let folder = folder(commands);
    let backup = of_today(commands);
    if backup.exists() && !again {
        return Ok(());
    }
    fs::create_dir_all(&folder).map_err(fault)?;
    // Under another name until it is whole and checked.
    let making = backup.with_extension("db.making");
    let begins_again = || {
        let _ = fs::remove_file(&making);
    };
    // Another file is no backup of this budget.
    let problems = commands.read_in_place(|| {
        begins_again();
        copy_file(commands.path(), &making).map_err(problem)?;
        let store = Store::open(&making).map_err(problem)?;
        Ok(store.check().map_err(problem)?.problems)
    });
    // And one that the log does not have is none.
    let is_noted = problems.and_then(|problems| commands.note_check(who, problems));
    is_noted.inspect_err(|_| begins_again())?;
    take_the_place(&making, &backup).map_err(problem)?;
    for old in backups_in(&folder).into_iter().skip(KEPT) {
        fs::remove_file(folder.join(old.name)).map_err(fault)?;
    }
    Ok(())
}

/// What restoring a backup did.
#[derive(Clone, Debug)]
pub struct Restored {
    /// Where the budget that was there went.
    pub kept: Option<PathBuf>,
}

/// The count of a budget that is restored, whose file has `count`: one above all that this machine
/// knows of it. Both counts in `queue.db` are of the budget that it names there, and say nothing about
/// another one. Refuses it where another machine is the main server of that budget.
fn next_count(here: &Standing, identity: &str, count: i64) -> Result<i64, Problem> {
    let mut highest = count;
    if here.budget.as_deref() == Some(identity) {
        if here.was_replaced() {
            return Err(
                Problem::refused("Another machine is the main server of this budget now.")
                    .next("Restore the backup there."),
            );
        }
        highest = highest.max(here.replaced);
    }
    Ok(highest.saturating_add(1))
}

fn of_another() -> Problem {
    Problem::refused("The backup is of another budget than the one here.")
        .next("Restore it in a data directory of its own, with --data-dir.")
}

/// Which budget the one here is, for a backup to be compared with.
struct Own {
    identity: String,
    /// The stamp of its first version. Nothing when the file is gone or cannot be read.
    first: Option<String>,
}

/// Copies a backup to `to`, brings it to this version, and checks it.
fn bring_in(backup: &Path, to: &Path, own: Option<&Own>) -> Result<Store, Problem> {
    let no_budget = || {
        Problem::refused(format!("{} is no budget of Kanz.", backup.display()))
            .next("kanz backups list has the backups. Nothing was changed.")
    };
    // SQLite takes an empty file for a database, and it would become an empty budget.
    let looks_like_one =
        open_reader(backup).and_then(|sql| Ok((file_version(&sql)?, first_stamp(&sql)?)));
    let (version, first) = match looks_like_one {
        Ok(found) if found.0 > 0 => found,
        Err(error) if !error.is_damage() => return Err(problem(error)),
        _ => return Err(no_budget()),
    };
    // One from before identities would take that of the budget here, whose ever it is (R45).
    let differs = |own: &Own| own.first.is_some() && own.first != first;
    if version < WITH_IDENTITY && own.is_some_and(differs) {
        return Err(of_another());
    }
    copy_file(backup, to).map_err(problem)?;
    let identity = own.map(|own| own.identity.as_str());
    let store = Store::open_copy(to, identity).map_err(problem)?;
    let report = store.check().map_err(problem)?;
    if let Some(wrong) = report.problems.first() {
        return Err(
            Problem::refused(format!("The backup does not add up: {wrong}"))
                .next("Take another one. Nothing was changed."),
        );
    }
    if store.has_temporary_numbers().map_err(problem)? {
        return Err(Problem::refused(
            "This is no backup: it has changes that were made while the main server was away.",
        )
        .next("Take another one. Nothing was changed."));
    }
    Ok(store)
}

/// Puts a backup in the place of the budget at `path`, which nothing may have open. The backup
/// stays, and so does the budget it replaces, whatever state that one is in. The connected apps
/// belong to the machine, so they are as they were.
pub fn restore(path: &Path, backup: &Path, now: Now) -> Result<Restored, Problem> {
    let when = now.name();
    let (machine, here) = open_to_replace(path, &when).map_err(|error| {
        let problem = problem(error);
        if problem.next.is_some() {
            return problem;
        }
        problem.next(
            "Try again. When the disk cannot read kanz.db any more, move it out of the data \
             directory first.",
        )
    })?;
    let standing = machine.standing().map_err(problem)?;
    if standing.is_copy {
        return Err(
            Problem::refused("This machine has a copy of the budget of a main server.")
                .next("Restore the backup on the main server."),
        );
    }
    // A budget that was not started counts as none. One that is lost or damaged is still the one
    // that `queue.db` names.
    let there = match &here {
        Here::Budget(store) => store.budget().settings().is_some(),
        Here::Damaged => true,
        Here::Nothing => false,
    };
    let first = match &here {
        Here::Budget(store) => first_stamp(store.connection()).map_err(problem)?,
        // Perhaps that much of it can be read.
        Here::Damaged => open_reader(path)
            .and_then(|sql| first_stamp(&sql))
            .ok()
            .flatten(),
        Here::Nothing => None,
    };
    let lost = matches!(here, Here::Nothing) && standing.budget.is_some();
    // Closed, so that its log is in it.
    drop(here);
    let own = standing.budget.clone().filter(|_| there || lost);
    let own = own.map(|identity| Own { identity, first });

    let new = new_file(path);
    let made = bring_in(backup, &new, own.as_ref()).and_then(|mut store| {
        let same = own
            .as_ref()
            .is_some_and(|own| own.identity == store.identity());
        if there && !same && own.is_some() {
            return Err(of_another());
        }
        if !same {
            store.forget_connections().map_err(problem)?;
        }
        let replaced = next_count(&standing, store.identity(), store.replaced())?;
        store.set_replaced(replaced).map_err(problem)?;
        let identity = store.identity().to_owned();
        store.close().map_err(problem)?;
        Ok((identity, replaced))
    });
    let (identity, replaced) = made.inspect_err(|_| {
        // It is removed at the next start too.
        let _ = remove_whole(&new);
    })?;
    let name = backup.file_name().unwrap_or_default().to_string_lossy();
    let by = Replacement {
        identity: &identity,
        replaced,
        apart: Some(&TheInputs),
        here: None,
        follows: None,
        queue: None,
        at: now.at,
        did: &format!("Restored the backup {name}"),
    };
    let kept = machine.replace(path, &by, &when).map_err(problem)?;
    Ok(Restored { kept })
}

impl Commands {
    /// What is due once a day: the interest, then the backup. A budget that was not started has
    /// none, and neither has a copy: the main server does both, and the log brings the interest (R5).
    pub fn daily(&self) -> Result<(), Problem> {
        if self.is_copy() {
            return Ok(());
        }
        self.new_day()?;
        if self.budget().settings().is_none() {
            return Ok(());
        }
        make(self, Who::Owner, false)
    }
}
