//! `offline.db`: the budget that a copy works on while its main server is away (R2 in
//! `docs/architecture/sync.md`). It is `kanz.db` with the changes that wait made on it. Nothing is only in
//! it, so nobody waits until it is on the disk, and it goes when it is not needed any more.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::machine::{beside, remove_whole};
use crate::numbers::Kept;
use crate::room::has_room;
use crate::schema::{self, copy_unsaved, open_reader};
use crate::sending::SPARE;
use crate::step::step;
use crate::{Numbers, Place, Result, Store, StoreError};

/// Its name, beside `kanz.db`.
pub const OFFLINE_FILE: &str = "offline.db";

/// Where it is, for the budget at `path`.
pub fn offline_file(path: &Path) -> PathBuf {
    path.with_file_name(OFFLINE_FILE)
}

impl Store {
    /// Copies the budget here to `offline.db` and opens that one. What is made in it gets the numbers from
    /// `first` on (R20). Nobody may write to the budget here meanwhile, and nobody may have an older
    /// `offline.db` open.
    pub fn go_offline(&self, first: Numbers) -> Result<Self> {
        let path = offline_file(&self.path);
        remove_whole(&path)?;
        let made = self.copy_to(&path, first);
        if made.is_err() {
            // What there is of it only takes room. The next one removes it otherwise.
            let _ = remove_whole(&path);
        }
        made
    }

    fn copy_to(&self, path: &Path, first: Numbers) -> Result<Self> {
        let size = |path: &Path| fs::metadata(path).map_or(0, |file| file.len());
        let bytes = size(&self.path) + size(&beside(&self.path, "-wal"));
        // The queue needs room too, and it is the one that counts.
        if !has_room(path.parent().unwrap_or(Path::new(".")), bytes + SPARE)? {
            return Err(StoreError::Io(ErrorKind::StorageFull.into()));
        }
        copy_unsaved(&open_reader(&self.path)?, path)?;
        step("offline.db is copied");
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

    /// Closes the file and removes it.
    pub fn discard(self) -> Result<()> {
        let path = self.path.clone();
        drop(self);
        remove_whole(&path)
    }
}
