//! A backup of the budget a day, beside it. Each one is opened and checked as it is made: that is
//! also the daily check of the books, and it holds up no write.

use std::fs;
use std::path::{Path, PathBuf};

use kanz_core::Date;
use kanz_ops::Problem;
use kanz_store::{Store, connections, copy_file};

use crate::admin::{Backup, Backups};
use crate::commands::held;
use crate::{Commands, Now, problem};

const KEPT: usize = 30;

pub(crate) fn folder(commands: &Commands) -> PathBuf {
    commands.path().with_file_name("backups")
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
pub(crate) fn make(commands: &Commands, again: bool) -> Result<(), Problem> {
    let _alone = held(&commands.backing_up);
    let folder = folder(commands);
    let backup = folder.join(format!("kanz-{}.db", commands.clock().now().today));
    if backup.exists() && !again {
        return Ok(());
    }
    fs::create_dir_all(&folder).map_err(fault)?;
    // Under another name until it is whole and checked.
    let making = backup.with_extension("db.making");
    let _ = fs::remove_file(&making);
    copy_file(commands.path(), &making).map_err(problem)?;
    let problems = Store::open(&making)
        .and_then(|store| store.check())
        .map_err(problem)?
        .problems;
    commands.note_check(problems)?;
    fs::rename(&making, &backup).map_err(fault)?;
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
    /// The connected apps that have to be connected again.
    pub cut: Vec<String>,
}

/// The file of a budget and the ones SQLite has beside it.
fn with_its_log(path: &Path) -> [PathBuf; 3] {
    ["", "-wal", "-shm"].map(|ending| {
        let mut name = path.as_os_str().to_owned();
        name.push(ending);
        name.into()
    })
}

/// Puts a backup in the place of the budget at `path`, which nothing may have open. The backup
/// stays, and so does the budget it replaces, whatever state that one is in.
pub fn restore(path: &Path, backup: &Path, now: Now) -> Result<Restored, Problem> {
    let making = path.with_extension("db.making");
    for file in with_its_log(&making) {
        let _ = fs::remove_file(file);
    }
    copy_file(backup, &making).map_err(problem)?;
    let mut cut = Vec::new();
    {
        let store = Store::open(&making).map_err(problem)?;
        let report = store.check().map_err(problem)?;
        if let Some(wrong) = report.problems.first() {
            return Err(
                Problem::refused(format!("The backup does not add up: {wrong}"))
                    .next("Take another one. Nothing was changed."),
            );
        }
        // An app that was revoked since the backup was made stays out.
        let allowed: Vec<_> = kanz_store::open_reader(path)
            .and_then(|reader| connections(&reader))
            .unwrap_or_default()
            .into_iter()
            .filter(|one| one.revoked.is_none())
            .map(|one| (one.id, one.created))
            .collect();
        for one in connections(store.connection()).map_err(problem)? {
            if one.revoked.is_none() && !allowed.contains(&(one.id, one.created)) {
                store.revoke_connection(one.id, now.at).map_err(problem)?;
                cut.push(one.name);
            }
        }
        let name = backup.file_name().unwrap_or_default().to_string_lossy();
        store
            .log_admin(now.at, &format!("Restored the backup {name}"))
            .map_err(problem)?;
    }
    let mut kept = None;
    if path.exists() {
        let folder = path.with_file_name("backups");
        fs::create_dir_all(&folder).map_err(fault)?;
        let place = folder.join(format!("replaced-{}-{}.db", now.today, now.at));
        for (from, to) in with_its_log(path).iter().zip(with_its_log(&place)) {
            if from.exists() {
                fs::rename(from, to).map_err(fault)?;
            }
        }
        kept = Some(place);
    }
    fs::rename(&making, path).map_err(fault)?;
    Ok(Restored { kept, cut })
}

impl Commands {
    /// What is due once a day: the interest, then the backup. A budget that was not started has
    /// none.
    pub fn daily(&self) -> Result<(), Problem> {
        self.new_day()?;
        if self.budget().settings().is_none() {
            return Ok(());
        }
        make(self, false)
    }
}
