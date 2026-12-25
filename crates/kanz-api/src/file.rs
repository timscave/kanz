//! The budget file that is served, and how another one takes its place.
//!
//! A request takes the file once, and has that one from the check of its token to its answer. A
//! write takes a turn with it. A swap waits for the turns that were taken, and the writes that come
//! meanwhile wait for the swap. Reads never wait: the ones that began on the old file end there.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock, Weak};

use kanz_commands::{Commands, new_token};
use kanz_ops::{Code, Problem};
use tokio::sync::OwnedRwLockReadGuard;

use crate::events::Hub;
use crate::places::Place;

/// Runs what may touch a file away from the threads that answer.
async fn away<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| {
        Err(Problem::new(
            Code::Internal,
            "Kanz stopped in the middle of it.",
        ))
    })
}

/// A budget file while it is served.
pub(crate) struct File {
    pub(crate) commands: Arc<Commands>,
    /// `<history>-<random>`, another text each time a file is served (R50). Two files can both have a
    /// version 813, so a client says with this which one its version is of.
    pub(crate) opened: String,
    /// Its own, so that no event of one file reaches a client of another.
    pub(crate) events: Hub,
}

impl File {
    fn new(commands: Arc<Commands>) -> Arc<Self> {
        let events = Hub::new();
        events.follow(&commands);
        Arc::new(Self {
            opened: format!("{}-{}", commands.history(), new_token()),
            commands,
            events,
        })
    }
}

/// The file as one request has it.
#[derive(Clone)]
pub(crate) struct Taken {
    file: Arc<File>,
    /// Goes with the work, which goes on when the client that asked is gone.
    _turn: Option<Arc<OwnedRwLockReadGuard<()>>>,
    /// One of the places that the network has for work, for a request that came from there. It goes
    /// with the work too, so that leaving makes no room for more.
    place: Option<Arc<Place>>,
}

impl std::ops::Deref for Taken {
    type Target = File;

    fn deref(&self) -> &File {
        &self.file
    }
}

impl Taken {
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Commands) -> Result<T, Problem> + Send + 'static,
    ) -> Result<T, Problem> {
        let taken = self.clone();
        away(move || work(&taken.commands)).await
    }

    /// For what let go of the file and comes back to it.
    pub(crate) fn of(file: Arc<File>) -> Self {
        Self {
            file,
            _turn: None,
            place: None,
        }
    }

    /// Its place for work, for what goes on without the file.
    pub(crate) fn place(&self) -> Option<Arc<Place>> {
        self.place.clone()
    }

    /// The same, with a place for work until the last of it ends.
    pub(crate) fn at(self, place: Place) -> Self {
        Self {
            place: Some(Arc::new(place)),
            ..self
        }
    }

    pub(crate) fn has_a_place(&self) -> bool {
        self.place.is_some()
    }

    /// Which file it is, without keeping it open.
    pub(crate) fn which(&self) -> Weak<File> {
        Arc::downgrade(&self.file)
    }

    pub(crate) fn is(&self, which: &Weak<File>) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.file), which.as_ptr())
    }
}

/// The file that is served now.
pub(crate) struct Served {
    /// Held for a moment, never while anything is waited for.
    current: RwLock<Arc<File>>,
    /// Shared by the writes, and had alone by a swap. Whoever asked first goes first, so a swap
    /// waits for the writes before it and for no other.
    turns: Arc<tokio::sync::RwLock<()>>,
}

fn real(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok()
}

fn another(next: &Commands, current: &File) -> Result<(), Problem> {
    let next = real(next.path()).ok_or_else(|| {
        Problem::refused(format!("{} is not there.", next.path().display()))
            .next("The budget is still the one before.")
    })?;
    if real(current.commands.path()).is_some_and(|current| current == next) {
        return Err(Problem::refused(format!(
            "{} is the budget already.",
            next.display()
        )));
    }
    Ok(())
}

impl Served {
    pub(crate) fn new(commands: Arc<Commands>) -> Self {
        Self {
            current: RwLock::new(File::new(commands)),
            turns: Arc::default(),
        }
    }

    pub(crate) fn current(&self) -> Arc<File> {
        Arc::clone(&self.current.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// The file, for what does not hold up a swap.
    pub(crate) fn to_read(&self) -> Taken {
        Taken::of(self.current())
    }

    /// The file, for a write. Waits for a swap that has begun.
    pub(crate) async fn to_write(&self) -> Taken {
        let turn = Arc::clone(&self.turns).read_owned().await;
        Taken {
            file: self.current(),
            _turn: Some(Arc::new(turn)),
            place: None,
        }
    }

    /// See [`crate::Api::swap`].
    pub(crate) async fn swap(&self, next: Arc<Commands>) -> Result<(), Problem> {
        // All that can fail comes first, while the old file is served as before. Two that have one
        // file open would each miss what the other writes, so that is asked before anything is
        // written.
        let (current, made_ready) = (self.current(), Arc::clone(&next));
        away(move || {
            another(&made_ready, &current)?;
            made_ready.ready()
        })
        .await?;
        let old = {
            let _alone = self.turns.write().await;
            // Until now somebody could be let in while the old file was served.
            let made_ready = Arc::clone(&next);
            away(move || made_ready.read_devices()).await?;
            // Nothing is waited for from here to the end of the block, so that it happens whole or
            // not at all, also when whoever asked for the swap gives it up.
            let mut current = self.current.write().unwrap_or_else(PoisonError::into_inner);
            // Another swap may have come first.
            another(&next, &current)?;
            std::mem::replace(&mut *current, File::new(next))
        };
        // The clients come back for the snapshot, and the new file is there by now.
        let gone = old.events.replace();
        let commands = Arc::clone(&old.commands);
        drop(old);
        gone.await;
        // SQLite moves its log into the file as it closes.
        away(move || {
            drop(commands);
            Ok(())
        })
        .await
    }
}
