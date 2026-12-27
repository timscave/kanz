//! `offline.db`: the budget that a copy works on while its main server is away (R2 in
//! `docs/architecture/sync.md`). It is `kanz.db` with the changes that wait made on it. Nothing is only in
//! it, so nobody waits until it is on the disk, and it goes when it is not needed any more.
//!
//! **That is so only while `kanz.db` can be read.** When that one is lost, this is the last whole budget on the
//! computer. So one is removed only once all of `kanz.db` could be read, and is kept otherwise.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::machine::{beside, is_free, remove_whole};
use crate::numbers::Kept;
use crate::readable::has_whole_pages;
use crate::room::has_room;
use crate::schema::{self, copy_unsaved, in_one_file, on_the_disk, open_reader};
use crate::sending::SPARE;
use crate::step::step;
use crate::{Numbers, Place, Result, Store, StoreError, can_be_read};

/// Its name, beside `kanz.db`.
pub const OFFLINE_FILE: &str = "offline.db";

/// What the name of one begins with that is kept: `offline-2026-12-15-1797325920.db`. It lies beside `kanz.db`
/// and not in `backups/`: it has temporary numbers, so it is no backup, and nobody may take it for one.
const KEPT: &str = "offline-";

/// Where it is, for the budget at `path`.
pub fn offline_file(path: &Path) -> PathBuf {
    path.with_file_name(OFFLINE_FILE)
}

/// Decides about an `offline.db` that is left and that nobody has open. It goes once all of the budget at
/// `path` can be read. Otherwise it is kept, and when that fails, as on a full disk, it stays where it is.
///
/// `is_here` is whether there is a budget at `path`, as far as is known. Answers whether it is so, which is
/// only looked at when something depends on it.
pub fn leave_offline(path: &Path, when: &str, is_here: bool) -> Result<bool> {
    let left = offline_file(path);
    if !left.exists() {
        // SQLite would take what there still is of it for a part of the next one.
        remove_whole(&left)?;
        return Ok(is_here);
    }
    let can_be_read = match is_here && path.exists() {
        true => can_be_read(path),
        false => Ok(false),
    };
    match can_be_read {
        Ok(true) => remove_whole(&left)?,
        Ok(false) => drop(keep_offline(path, when)),
        // The disk did not answer, and that says nothing of what is in the file. Both stay.
        Err(_) => return Ok(is_here),
    }
    Ok(can_be_read.unwrap_or(is_here))
}

/// Gives the `offline.db` beside the budget at `path` a name that nothing here looks for. Whenever this is
/// cut, it is whole under one of its two names.
pub(crate) fn keep_offline(path: &Path, when: &str) -> Result<()> {
    let left = offline_file(path);
    if !left.exists() {
        return Ok(());
    }
    if !has_whole_pages(&left)? {
        // It is as damaged as the other one, and nobody trusts it (R2).
        return remove_whole(&left);
    }
    // A name can change at once, and two cannot.
    in_one_file(&left)?;
    step("offline.db is one file");
    let name = |number| match number {
        1 => format!("{KEPT}{when}.db"),
        _ => format!("{KEPT}{when}-{number}.db"),
    };
    let mut places = (1..).map(|number| path.with_file_name(name(number)));
    let place = places.find(|place| is_free(place));
    let place = place.ok_or_else(|| std::io::Error::other("there is no name left"))?;
    fs::rename(&left, &place)?;
    on_the_disk(&place)?;
    step("the whole budget is kept");
    Ok(())
}

/// Where the last whole budget of a copy is, for a person whose `kanz.db` at `path` is lost: the `offline.db`
/// that is served or left, or the newest that was kept. `identity` is the budget it has to be.
pub fn last_whole(path: &Path, identity: &str) -> Option<PathBuf> {
    let is_of_it = |one: &PathBuf| {
        let whose = "SELECT identity FROM budget";
        let whose = open_reader(one).and_then(|sql| {
            let whose = sql.query_row(whose, [], |row| row.get::<_, String>(0));
            Ok(whose?)
        });
        whose.is_ok_and(|whose| whose == identity)
    };
    let all = fs::read_dir(path.parent()?).into_iter().flatten().flatten();
    let is_kept = |one: &fs::DirEntry| {
        let name = one.file_name().into_string().unwrap_or_default();
        name.starts_with(KEPT) && name.ends_with(".db")
    };
    let mut kept: Vec<_> = all.filter(is_kept).map(|one| one.path()).collect();
    // The day and the second are in the name.
    kept.sort_unstable();
    kept.extend(Some(offline_file(path)).filter(|one| one.exists()));
    kept.into_iter().rev().find(is_of_it)
}

impl Store {
    /// Copies the budget here to `offline.db` and opens that one. What is made in it gets the numbers from
    /// `first` on (R20). Nobody may write to the budget here meanwhile, and nobody may have an older
    /// `offline.db` open. That one stays when the budget here cannot be read.
    pub fn go_offline(&self, first: Numbers) -> Result<Self> {
        let path = offline_file(&self.path);
        if path.exists() && !can_be_read(&self.path)? {
            return Err(StoreError::Unreadable("pages that cannot be read".into()));
        }
        // Before the copy, since there may be no room for two.
        remove_whole(&path)?;
        let made = self.copy_to(&path).and_then(|()| {
            step("offline.db is copied");
            self.open_offline(&path, first)
        });
        if made.is_err() {
            // What there is of it only takes room. The next one removes it otherwise.
            let _ = remove_whole(&path);
        }
        made
    }

    fn copy_to(&self, path: &Path) -> Result<()> {
        let size = |path: &Path| fs::metadata(path).map_or(0, |file| file.len());
        let bytes = size(&self.path) + size(&beside(&self.path, "-wal"));
        // The queue needs room too, and it is the one that counts.
        if !has_room(path.parent().unwrap_or(Path::new(".")), bytes + SPARE)? {
            return Err(StoreError::Io(ErrorKind::StorageFull.into()));
        }
        copy_unsaved(&open_reader(&self.path)?, path)
    }

    fn open_offline(&self, path: &Path, first: Numbers) -> Result<Self> {
        let mut connection = schema::open_unsaved(path)?;
        let place = Arc::new(Place::of(path));
        // What somebody else does to the file is noticed as with the budget itself. It is made again then.
        place.has_its_log();
        place.watches(&mut connection)?;
        let mut store = Self {
            connection,
            path: path.to_owned(),
            place,
            identity: self.identity.clone(),
            replaced: self.replaced,
            budget: Arc::clone(&self.budget),
            next_id: self.next_id,
            next_change: None,
            kept: Kept::default(),
        };
        store.number_from(first);
        Ok(store)
    }

    /// Closes an `offline.db`, and leaves the file as it is. See [`leave_offline`] for what becomes of it.
    pub fn close_offline(self) {
        drop(self);
    }
}
