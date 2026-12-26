//! The budget file that is served, and how another one takes its place.
//!
//! A request takes the file once, and has that one from the check of its token to its answer. A
//! write takes a turn with it.
//!
//! - **A swap** is for a file that can be open beside the old one. It waits for the turns that were
//!   taken, and the writes that come meanwhile wait for the swap. Reads never wait: the ones that began
//!   on the old file end there.
//! - **A replacement** is for a file that takes the very name of the old one (R4 in
//!   `docs/architecture/sync.md`). Nothing is served meanwhile, so reads wait too.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use kanz_commands::{Again, Commands, Unopened, new_token};
use kanz_ops::{Code, Problem};
use kanz_sync::Around;
use tokio::sync::{OwnedRwLockReadGuard, watch};

use crate::events::Hub;
use crate::places::Place;

pub(crate) fn stopped() -> Problem {
    Problem::new(Code::Internal, "Kanz stopped in the middle of it.")
}

/// Runs what may touch a file away from the threads that answer.
async fn away<T: Send + 'static>(
    around: &dyn Around,
    work: impl FnOnce() -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    kanz_sync::away(around, work)
        .await
        .unwrap_or_else(|| Err(stopped()))
}

/// A budget file while it is served.
pub(crate) struct File {
    pub(crate) commands: Arc<Commands>,
    /// `<history>-<random>`, another text each time a file is served (R50). Two files can both have a
    /// version 813, so a client says with this which one its version is of.
    pub(crate) opened: String,
    /// Its own, so that no event of one file reaches a client of another.
    pub(crate) events: Hub,
    pub(crate) around: Arc<dyn Around>,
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
        away(&*self.around, move || work(&taken.commands)).await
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

/// What there is to serve.
enum Slot {
    File(Arc<File>),
    /// Another file takes the place of the one that was here. It takes a moment, and whoever comes
    /// waits for it. It has the history that was served last.
    Nothing(String),
    /// The budget could not be opened again. It is tried once more now and then.
    Unopened(Problem, Again, String),
}

impl Slot {
    /// The history that is served, or was served last.
    fn history(&self) -> &str {
        match self {
            Self::File(file) => file.commands.history(),
            Self::Nothing(history) | Self::Unopened(_, _, history) => history,
        }
    }
}

/// What is told of each file before it is served.
type Tell = Box<dyn Fn(&Commands) + Send + Sync>;

/// The file that is served now.
pub(crate) struct Served {
    slot: watch::Sender<Slot>,
    /// Shared by the writes, and had alone by what changes the file. Whoever asked first goes first, so
    /// a swap waits for the writes before it and for no other.
    turns: Arc<tokio::sync::RwLock<()>>,
    tell: Tell,
    around: Arc<dyn Around>,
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

/// Ends a pause however it ends: nobody may wait for a file that never comes.
struct Pause<'a>(&'a Served, Again);

impl Drop for Pause<'_> {
    fn drop(&mut self) {
        self.0.slot.send_if_modified(|slot| {
            let Slot::Nothing(history) = slot else {
                return false;
            };
            *slot = Slot::Unopened(stopped(), self.1.clone(), std::mem::take(history));
            true
        });
    }
}

impl Served {
    /// `tell` gets each file before anybody else does.
    pub(crate) fn new(
        commands: Arc<Commands>,
        tell: impl Fn(&Commands) + Send + Sync + 'static,
        around: Arc<dyn Around>,
    ) -> Self {
        let served = Self {
            slot: watch::Sender::new(Slot::Nothing(String::new())),
            turns: Arc::default(),
            tell: Box::new(tell),
            around,
        };
        served.serve(commands);
        served
    }

    fn file(&self, commands: Arc<Commands>) -> Arc<File> {
        let events = Hub::new();
        events.follow(&commands);
        (self.tell)(&commands);
        Arc::new(File {
            opened: format!("{}-{}", commands.history(), new_token()),
            commands,
            events,
            around: Arc::clone(&self.around),
        })
    }

    fn serve(&self, commands: Arc<Commands>) {
        let file = self.file(commands);
        self.slot.send_replace(Slot::File(file));
    }

    /// The file, when there is one just now.
    pub(crate) fn now(&self) -> Option<Arc<File>> {
        match &*self.slot.borrow() {
            Slot::File(file) => Some(Arc::clone(file)),
            Slot::Nothing(_) | Slot::Unopened(..) => None,
        }
    }

    /// The history that is served just now. While another file takes the place of the one before, it
    /// is that of the one before: what a request says goes by what its client had seen.
    pub(crate) fn history(&self) -> String {
        self.slot.borrow().history().to_owned()
    }

    /// The file. Waits while another one takes its place.
    async fn current(&self) -> Result<Arc<File>, Problem> {
        let mut slot = self.slot.subscribe();
        let there = slot.wait_for(|slot| !matches!(slot, Slot::Nothing(_)));
        match &*there.await.map_err(|_| stopped())? {
            Slot::File(file) => Ok(Arc::clone(file)),
            Slot::Unopened(problem, ..) => Err(problem.clone()),
            Slot::Nothing(_) => Err(stopped()),
        }
    }

    /// The file, for what does not hold up a swap.
    pub(crate) async fn to_read(&self) -> Result<Taken, Problem> {
        self.current().await.map(Taken::of)
    }

    /// The file, for a write. Waits for a swap that has begun.
    pub(crate) async fn to_write(&self) -> Result<Taken, Problem> {
        let turn = Arc::clone(&self.turns).read_owned().await;
        Ok(Taken {
            file: self.current().await?,
            _turn: Some(Arc::new(turn)),
            place: None,
        })
    }

    /// See [`crate::Api::swap`].
    pub(crate) async fn swap(&self, next: Arc<Commands>) -> Result<(), Problem> {
        // All that can fail comes first, while the old file is served as before. Two that have one
        // file open would each miss what the other writes, so that is asked before anything is
        // written.
        let (current, made_ready) = (self.current().await?, Arc::clone(&next));
        away(&*self.around, move || {
            another(&made_ready, &current)?;
            made_ready.ready()
        })
        .await?;
        let old = {
            let _alone = self.turns.write().await;
            // Until now somebody could be let in while the old file was served.
            let made_ready = Arc::clone(&next);
            away(&*self.around, move || made_ready.read_machine()).await?;
            // Another swap may have come first.
            another(&next, &*self.current().await?)?;
            // Nothing is waited for from here on, so that it happens whole or not at all, also when
            // whoever asked for the swap gives it up.
            let next = self.file(next);
            self.slot.send_replace(Slot::File(next))
        };
        let Slot::File(old) = old else {
            return Ok(());
        };
        // The clients come back for the snapshot, and the new file is there by now.
        let gone = old.events.replace();
        let commands = Arc::clone(&old.commands);
        drop(old);
        gone.await;
        // SQLite moves its log into the file as it closes.
        away(&*self.around, move || {
            drop(commands);
            Ok(())
        })
        .await
    }

    /// See [`crate::Api::replace`].
    pub(crate) async fn replace<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(Commands) -> (T, Result<Commands, Box<Unopened>>) + Send + 'static,
    ) -> Result<T, Problem> {
        let served = Arc::clone(self);
        // Apart, so that it goes on when whoever asked for it gives up.
        tokio::spawn(async move { served.pause(work).await })
            .await
            .unwrap_or_else(|_| Err(stopped()))
    }

    async fn pause<T: Send + 'static>(
        &self,
        work: impl FnOnce(Commands) -> (T, Result<Commands, Box<Unopened>>) + Send + 'static,
    ) -> Result<T, Problem> {
        let _alone = self.turns.write().await;
        let old = self.current().await?;
        let _pause = Pause(self, old.commands.to_open_again());
        let history = old.commands.history().to_owned();
        self.slot.send_replace(Slot::Nothing(history));
        let gone = old.events.replace();
        let commands = Arc::clone(&old.commands);
        drop(old);
        gone.await;
        let commands = match Arc::try_unwrap(commands) {
            Ok(commands) => commands,
            Err(kept) => {
                self.serve(kept);
                return Err(Problem::new(
                    Code::Internal,
                    "Something else in Kanz has the budget open, so it was not replaced.",
                ));
            }
        };
        let (answer, next) = away(&*self.around, move || Ok(work(commands))).await?;
        self.put(next);
        Ok(answer)
    }

    fn put(&self, next: Result<Commands, Box<Unopened>>) {
        match next {
            Ok(next) => self.serve(Arc::new(next)),
            Err(failed) => {
                let Unopened { problem, again } = *failed;
                self.slot.send_modify(|slot| {
                    let history = slot.history().to_owned();
                    *slot = Slot::Unopened(problem, again, history);
                });
            }
        }
    }

    /// Opens the budget once more, when it could not be opened after another file took its place.
    pub(crate) async fn try_again(&self) {
        if !matches!(&*self.slot.borrow(), Slot::Unopened(..)) {
            return;
        }
        let _alone = self.turns.write().await;
        let again = match &*self.slot.borrow() {
            Slot::Unopened(_, again, _) => again.clone(),
            _ => return,
        };
        if let Ok(next) = away(&*self.around, move || Ok(again.open())).await {
            self.put(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use jiff::tz::TimeZone;
    use kanz_commands::{Clock, Limits};
    use tokio::time::{sleep, timeout};

    use super::*;

    fn served() -> (tempfile::TempDir, Arc<Served>) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kanz.db");
        let clock = Clock::fixed(TimeZone::UTC, 1_797_325_920);
        let commands = Commands::open(&path, clock, Limits::default()).unwrap();
        (
            folder,
            Arc::new(Served::new(
                Arc::new(commands),
                |_| {},
                kanz_sync::computer(),
            )),
        )
    }

    /// Whether something has to wait.
    async fn waits<T>(what: impl Future<Output = T>) -> bool {
        timeout(Duration::from_millis(100), what).await.is_err()
    }

    async fn is_well(served: &Served) -> bool {
        let read = served.to_read().await.unwrap();
        read.run(|commands| commands.holds()).await.is_ok()
    }

    /// It begins once everyone has let go of the file, whether they read or write, and nobody is
    /// refused.
    #[tokio::test]
    async fn a_pause_waits_for_what_goes_on_and_what_comes_waits_for_the_pause() {
        let (_folder, served) = served();
        let opened = served.now().unwrap().opened.clone();
        let (read, write) = (served.to_read().await, served.to_write().await);
        let (go, may_go) = std::sync::mpsc::channel::<()>();
        let has_begun = Arc::new(AtomicBool::new(false));
        let begins = Arc::clone(&has_begun);
        let replaced = tokio::spawn({
            let served = Arc::clone(&served);
            async move {
                let work = move |commands: Commands| {
                    begins.store(true, Ordering::Relaxed);
                    may_go.recv().unwrap();
                    ("done", commands.close().open())
                };
                served.replace(work).await
            }
        });
        sleep(Duration::from_millis(50)).await;
        assert!(served.now().is_some(), "a write has its turn first");
        drop(write);
        sleep(Duration::from_millis(50)).await;
        assert!(served.now().is_none());
        assert!(!has_begun.load(Ordering::Relaxed), "somebody still reads");
        assert!(waits(served.to_read()).await && waits(served.to_write()).await);
        drop(read);
        sleep(Duration::from_millis(50)).await;
        assert!(has_begun.load(Ordering::Relaxed));
        assert!(waits(served.to_read()).await && waits(served.to_write()).await);
        go.send(()).unwrap();
        assert!(is_well(&served).await);
        assert_eq!(replaced.await.unwrap().unwrap(), "done");
        assert_ne!(
            served.now().unwrap().opened,
            opened,
            "clients load it again"
        );
        assert!(served.to_write().await.is_ok());
    }

    #[tokio::test]
    async fn a_pause_that_is_given_up_goes_on_to_its_end() {
        let (_folder, served) = served();
        let opened = served.now().unwrap().opened.clone();
        let read = served.to_read().await;
        assert!(waits(served.replace(|commands| ((), commands.close().open()))).await);
        drop(read);
        assert!(is_well(&served).await);
        assert_ne!(served.now().unwrap().opened, opened);
    }

    #[tokio::test]
    async fn a_budget_that_somebody_else_has_is_not_replaced() {
        let (_folder, served) = served();
        let kept = Arc::clone(&served.now().unwrap().commands);
        let failed = served.replace(|_| -> ((), _) { panic!("it runs") }).await;
        assert_eq!(failed.unwrap_err().code, Code::Internal);
        assert!(is_well(&served).await);
        drop(kept);
        let work = |commands: Commands| ((), commands.close().open());
        assert!(served.replace(work).await.is_ok());
    }

    /// Nobody waits for ever: they get the reason, and it is tried again.
    #[tokio::test]
    async fn a_budget_that_does_not_open_is_told_to_everyone_and_tried_again() {
        let (folder, served) = served();
        let (path, away) = (folder.path().join("kanz.db"), folder.path().join("away"));
        let hidden = (path.clone(), away.clone());
        let work = move |commands: Commands| {
            let closed = commands.close();
            std::fs::rename(&hidden.0, &hidden.1).unwrap();
            std::fs::write(&hidden.0, "This is no budget.").unwrap();
            ((), closed.open())
        };
        served.replace(work).await.unwrap();
        assert!(served.to_read().await.is_err() && served.to_write().await.is_err());
        served.try_again().await;
        assert!(served.to_read().await.is_err());
        let again = served.replace(|commands| ((), Ok(commands))).await;
        assert!(again.is_err(), "there is nothing to replace");
        std::fs::rename(&away, &path).unwrap();
        served.try_again().await;
        assert!(is_well(&served).await && served.to_write().await.is_ok());
    }

    #[tokio::test]
    async fn work_that_stops_in_the_middle_leaves_nobody_waiting() {
        let (_folder, served) = served();
        let work = |commands: Commands| -> ((), _) {
            drop(commands);
            panic!("on purpose")
        };
        assert!(served.replace(work).await.is_err());
        assert!(served.to_read().await.is_err());
        served.try_again().await;
        assert!(is_well(&served).await);
    }
}
