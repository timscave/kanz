//! A copy of the budget a day, beside it. Each copy is opened and checked as it is made: that is
//! also the daily check of the books, and it holds up no write.

use std::fs;
use std::path::{Path, PathBuf};

use kanz_core::Date;
use kanz_ops::Problem;
use kanz_store::{Store, copy_file};

use crate::admin::{Backup, Backups};
use crate::commands::held;
use crate::{Commands, problem};

const KEPT: usize = 30;

pub(crate) fn folder(commands: &Commands) -> PathBuf {
    commands.path().with_file_name("backups")
}

fn fault(error: std::io::Error) -> Problem {
    problem(error.into())
}

/// The day of a copy, from its name: `kanz-2026-12-15.db`.
fn day_of(name: &str) -> Option<Date> {
    name.strip_prefix("kanz-")?
        .strip_suffix(".db")?
        .parse()
        .ok()
}

/// The copies of a folder, the newest first.
pub fn copies(folder: &Path) -> Vec<Backup> {
    let mut copies: Vec<_> = fs::read_dir(folder)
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
    copies.sort_by_key(|copy| std::cmp::Reverse(copy.date));
    copies
}

pub(crate) fn list(commands: &Commands) -> Result<Backups, Problem> {
    let folder = folder(commands);
    Ok(Backups {
        copies: copies(&folder),
        folder: folder.display().to_string(),
        kept: u32::try_from(KEPT).unwrap_or(u32::MAX),
    })
}

/// Makes the copy of the day, checks it, and removes the oldest past the ones kept. `again` makes it
/// also when there is one.
pub(crate) fn make(commands: &Commands, again: bool) -> Result<(), Problem> {
    let _alone = held(&commands.copying);
    let folder = folder(commands);
    let copy = folder.join(format!("kanz-{}.db", commands.clock().now().today));
    if copy.exists() && !again {
        return Ok(());
    }
    fs::create_dir_all(&folder).map_err(fault)?;
    // Under another name until it is whole and checked.
    let making = copy.with_extension("db.making");
    let _ = fs::remove_file(&making);
    copy_file(commands.path(), &making).map_err(problem)?;
    let problems = Store::open(&making)
        .and_then(|store| store.check())
        .map_err(problem)?
        .problems;
    commands.note_check(problems)?;
    fs::rename(&making, &copy).map_err(fault)?;
    for old in copies(&folder).into_iter().skip(KEPT) {
        fs::remove_file(folder.join(old.name)).map_err(fault)?;
    }
    Ok(())
}

impl Commands {
    /// What is due once a day: the interest, then the copy. A budget that was not started has none.
    pub fn daily(&self) -> Result<(), Problem> {
        self.new_day()?;
        if self.budget().settings().is_none() {
            return Ok(());
        }
        make(self, false)
    }
}
