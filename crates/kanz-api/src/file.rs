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
//!
//! **While something waits for a main server, an `offline.db` is served.** It is made of the budget and the
//! queue whenever a file is about to be served (R2), and at the first change that is made here (R46).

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
    Unopened(Box<Unopened>, String),
}

impl Slot {
    /// The history that is served, or was served last.
    fn history(&self) -> &str {
        match self {
            Self::File(file) => file.commands.history(),
            Self::Nothing(history) | Self::Unopened(_, history) => history,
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
    /// Had from the beginning of a change of the file until the old one is closed: every `offline.db` has
    /// the same name.
    changes: tokio::sync::Mutex<()>,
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

/// What is served of a budget: an `offline.db` once something waits (R2). Where none can be made, as on a
/// full disk, it is the budget as the main server has it, and what waits is only in the queue.
fn to_show(commands: Arc<Commands>) -> Arc<Commands> {
    if commands.is_offline() {
        return commands;
    }
    if commands.has_what_waits().is_ok_and(|waits| waits)
        && let Ok(offline) = commands.go_offline()
    {
        return Arc::new(offline);
    }
    // There may be one from before, which was left for as long as nobody knew what comes.
    commands.forget_offline();
    commands
}

/// Closes a file that is not served any more. An `offline.db` is removed with that, and the budget it was
/// made from stays open.
fn leave(commands: Arc<Commands>) {
    if let Some(commands) = Arc::into_inner(commands) {
        commands.leave_offline();
    }
}

/// Ends a pause however it ends: nobody may wait for a file that never comes.
struct Pause<'a>(&'a Served, Again);

impl Drop for Pause<'_> {
    fn drop(&mut self) {
        self.0.slot.send_if_modified(|slot| {
            let Slot::Nothing(history) = slot else {
                return false;
            };
            let failed = Unopened {
                problem: stopped(),
                again: self.1.clone(),
            };
            *slot = Slot::Unopened(Box::new(failed), std::mem::take(history));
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
            changes: tokio::sync::Mutex::default(),
            tell: Box::new(tell),
            around,
        };
        served.serve(to_show(commands));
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
            Slot::Unopened(failed, _) => Err(failed.problem.clone()),
            Slot::Nothing(_) => Err(stopped()),
        }
    }

    /// The file, for what does not hold up a swap.
    pub(crate) async fn to_read(&self) -> Result<Taken, Problem> {
        self.current().await.map(Taken::of)
    }

    /// Runs what needs no budget, and may touch a file.
    pub(crate) async fn without_it<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, Problem> + Send + 'static,
    ) -> Result<T, Problem> {
        away(&*self.around, work).await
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

    /// See [`crate::Api::swap`]. The file that is served stays when `make` gives none. Answers whether it
    /// gave one.
    pub(crate) async fn swap(
        &self,
        make: impl FnOnce(&Arc<Commands>) -> Result<Option<Arc<Commands>>, Problem> + Send + 'static,
    ) -> Result<bool, Problem> {
        let _one = self.changes.lock().await;
        let old = {
            let _alone = self.turns.write().await;
            let current = self.current().await?;
            // All that can fail comes first, while the old file is served as before.
            let next = away(&*self.around, move || {
                let Some(next) = make(&current.commands)? else {
                    return Ok(None);
                };
                // Two that have one file open would each miss what the other writes.
                another(&next, &current)?;
                // Until now somebody could be let in while the old file was served.
                next.read_machine()?;
                next.ready()?;
                Ok(Some(next))
            });
            let Some(next) = next.await? else {
                return Ok(false);
            };
            // Nothing is waited for from here on, so that it happens whole or not at all, also when
            // whoever asked for the swap gives it up.
            let next = self.file(next);
            self.slot.send_replace(Slot::File(next))
        };
        let Slot::File(old) = old else {
            return Ok(true);
        };
        // The clients come back for the snapshot, and the new file is there by now.
        let gone = old.events.replace();
        let commands = Arc::clone(&old.commands);
        drop(old);
        gone.await;
        // SQLite moves its log into the file as it closes.
        away(&*self.around, move || {
            leave(commands);
            Ok(true)
        })
        .await
    }

    /// Whether an `offline.db` is served.
    pub(crate) fn is_offline(&self) -> bool {
        (self.now()).is_some_and(|file| file.commands.is_offline())
    }

    /// Serves an `offline.db` from now on, with all that is in the queue by then (R46). Nothing is done
    /// where one is served that has it all. Answers whether one was made.
    pub(crate) async fn go_offline(self: &Arc<Self>) -> Result<bool, Problem> {
        let is_behind = (self.now()).is_some_and(|file| file.commands.is_behind());
        if is_behind {
            // It is the last whole budget when `kanz.db` is lost, and is served for as long as that is so.
            let file = self.to_read().await?;
            file.run(Commands::may_be_made_again).await?;
            drop(file);
            // It has the name of the next one, which is made of what waits once this is gone.
            self.replace(|commands| ((), Ok(commands))).await?;
        }
        let swap = self.swap_to_the_end(|current| match current.is_offline() {
            true => Ok(None),
            false => Ok(Some(Arc::new(current.go_offline()?))),
        });
        Ok(swap.await? || is_behind)
    }

    /// The same when something waits that the file does not have which is served. There was no room for it.
    pub(crate) async fn show_what_waits(self: &Arc<Self>) -> Result<bool, Problem> {
        let file = self.to_read().await?;
        let has_all = file.run(|commands| match commands.is_offline() {
            true => Ok(!commands.has_to_be_made_again()?),
            false => Ok(!commands.has_what_waits()?),
        });
        let has_all = has_all.await?;
        drop(file);
        match has_all {
            true => Ok(false),
            false => self.go_offline().await,
        }
    }

    /// Serves the budget as the main server has it again, unless something waits: no write runs while that
    /// is looked at (R48). The `offline.db` is removed.
    pub(crate) async fn come_back(self: &Arc<Self>) -> Result<(), Problem> {
        self.swap_to_the_end(|current| {
            let is_over = current.is_offline() && !current.has_what_waits()?;
            Ok(is_over.then(|| current.to_confirmed()))
        })
        .await?;
        Ok(())
    }

    /// A swap that goes on when whoever asked for it gives up, so that no `offline.db` is made or removed
    /// beside another one.
    async fn swap_to_the_end(
        self: &Arc<Self>,
        make: impl FnOnce(&Arc<Commands>) -> Result<Option<Arc<Commands>>, Problem> + Send + 'static,
    ) -> Result<bool, Problem> {
        let served = Arc::clone(self);
        tokio::spawn(async move { served.swap(make).await })
            .await
            .unwrap_or_else(|_| Err(stopped()))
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
        let _one = self.changes.lock().await;
        let _alone = self.turns.write().await;
        let old = self.current().await?;
        let _pause = Pause(self, old.commands.to_open_again());
        let history = old.commands.history().to_owned();
        self.slot.send_replace(Slot::Nothing(history));
        let gone = old.events.replace();
        let commands = Arc::clone(&old.commands);
        drop(old);
        gone.await;
        // An `offline.db` that is served goes first, and is made again of what comes. Until then its file stays.
        let commands =
            away(&*self.around, move || {
                Ok(Arc::try_unwrap(commands)
                    .and_then(|served| Arc::try_unwrap(served.close_offline())))
            });
        let commands = match commands.await? {
            Ok(commands) => commands,
            Err(kept) => {
                self.serve(away(&*self.around, move || Ok(to_show(kept))).await?);
                return Err(Problem::new(
                    Code::Internal,
                    "Something else in Kanz has the budget open, so it was not replaced.",
                ));
            }
        };
        let (answer, next) = away(&*self.around, move || Ok(work(commands))).await?;
        self.put(next).await?;
        Ok(answer)
    }

    async fn put(&self, next: Result<Commands, Box<Unopened>>) -> Result<(), Problem> {
        match next {
            Ok(next) => self.serve(away(&*self.around, move || Ok(to_show(Arc::new(next)))).await?),
            Err(failed) => self.slot.send_modify(|slot| {
                let history = slot.history().to_owned();
                *slot = Slot::Unopened(failed, history);
            }),
        }
        Ok(())
    }

    /// Opens the budget once more, when it could not be opened after another file took its place.
    pub(crate) async fn try_again(&self) {
        if !matches!(&*self.slot.borrow(), Slot::Unopened(..)) {
            return;
        }
        let _one = self.changes.lock().await;
        let _alone = self.turns.write().await;
        let again = match &*self.slot.borrow() {
            Slot::Unopened(failed, _) => failed.again.clone(),
            _ => return,
        };
        if let Ok(next) = away(&*self.around, move || Ok(again.open())).await {
            // What stops in the middle is tried again.
            let _ = self.put(next).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use jiff::tz::TimeZone;
    use kanz_commands::queue::Asked;
    use kanz_commands::{Caller, Clock, Limits, operation, sample};
    use kanz_store::{Follows, MainServer};
    use serde_json::{Value, json};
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

    /// A copy of the sample budget, whose main server is not there.
    fn a_copy() -> (tempfile::TempDir, Arc<Served>) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kanz.db");
        drop(sample::seed(&path, TimeZone::UTC).unwrap());
        let clock = Clock::fixed(TimeZone::UTC, 1_797_325_920);
        let commands = Commands::open(&path, clock, Limits::default()).unwrap();
        let follows = Follows {
            main: MainServer {
                address: "http://127.0.0.1:1".to_owned(),
                token: "of the device".to_owned(),
            },
            last: commands.holds().unwrap().last,
        };
        assert!(commands.follow_main(&follows, 0, "Connected").unwrap());
        let served = Served::new(Arc::new(commands), |_| {}, kanz_sync::computer());
        (folder, Arc::new(served))
    }

    fn seven() -> Value {
        json!({"category": "Groceries", "add": 7})
    }

    /// What is assigned to Groceries in the file that is served.
    async fn assigned(served: &Served) -> i64 {
        let read = served.to_read().await.unwrap();
        let ask = |commands: &Commands| {
            commands.call(
                "get_category",
                json!({"category": "Groceries"}),
                Caller::OWNER,
            )
        };
        let found = read.run(ask).await.unwrap();
        found["category"]["assigned"]["milli"].as_i64().unwrap() / 1000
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

    /// R46: a write that has the file when the connection goes may still add to the queue. The swap waits for
    /// it, and what it has added is in the new file.
    #[tokio::test]
    async fn what_is_queued_before_the_writes_stop_is_in_the_new_file() {
        let (_folder, served) = a_copy();
        let before = assigned(&served).await;
        let write = served.to_write().await.unwrap();
        // Given up by whoever asked for it, and it goes on.
        assert!(waits(served.go_offline()).await);
        assert!(!served.is_offline(), "a write has its turn first");
        let queue = |commands: &Commands| {
            let asked = Asked {
                history: commands.history().to_owned(),
                operation: operation("assign").unwrap(),
                input: seven(),
                caller: Caller::OWNER,
            };
            commands.queue(&asked, None)
        };
        assert!(write.run(queue).await.unwrap().is_some());
        assert!(!served.is_offline());
        drop(write);
        assert!(served.to_write().await.unwrap().commands.is_offline());
        assert_eq!(assigned(&served).await, before + 7);
    }

    /// R48: the last change was sent, and the next one has the file by then. It is queued, so the file stays
    /// until that one was sent too.
    #[tokio::test]
    async fn a_change_that_comes_as_the_queue_is_empty_keeps_its_file() {
        let (folder, served) = a_copy();
        served.go_offline().await.unwrap();
        let before = assigned(&served).await;
        let opened = served.now().unwrap().opened.clone();
        let write = served.to_write().await.unwrap();
        assert!(waits(served.come_back()).await);
        let made = write.run(|commands| commands.call("assign", seven(), Caller::OWNER));
        assert_eq!(made.await.unwrap()["queued"], true);
        drop(write);
        drop(served.to_write().await.unwrap());
        assert_eq!(served.now().unwrap().opened, opened);
        assert_eq!(assigned(&served).await, before + 7);

        let over = |commands: &Commands| {
            let refused = Problem::refused("The main server does not want it.");
            let row = commands.waiting()?[0];
            commands.confirmed().was_refused(row, &refused, true)
        };
        assert!(served.to_read().await.unwrap().run(over).await.unwrap());
        served.come_back().await.unwrap();
        assert!(!served.is_offline() && !folder.path().join("offline.db").exists());
        assert_eq!(assigned(&served).await, before);
    }

    /// R12, R47: a change that is in the queue could not be made on the file, as on a disk that was full. The
    /// file is made again, under the same name, before anything else is made.
    #[tokio::test]
    async fn a_file_that_lacks_a_change_is_made_again() {
        let (_folder, served) = a_copy();
        served.go_offline().await.unwrap();
        let before = assigned(&served).await;
        let change = |commands: &Commands| {
            let full = "CREATE TEMP TRIGGER full BEFORE INSERT ON changes
                 BEGIN SELECT RAISE(ABORT, 'the disk is full'); END";
            commands.store().connection().execute_batch(full).unwrap();
            commands.call("assign", seven(), Caller::OWNER)
        };
        let made = served.to_write().await.unwrap().run(change).await.unwrap();
        assert_eq!(
            (&made["queued"], &made["change"]),
            (&json!(true), &Value::Null)
        );
        assert_eq!(assigned(&served).await, before);
        for _ in 0..2 {
            served.show_what_waits().await.unwrap();
            let file = served.now().unwrap();
            assert!(file.commands.is_offline() && !file.commands.is_behind());
            assert_eq!(assigned(&served).await, before + 7);
        }
    }

    /// R2: whatever is served first has what waits. A budget that nothing waits for is served as it is.
    #[tokio::test]
    async fn what_waits_is_in_the_file_that_is_served_first() {
        let (_folder, served) = a_copy();
        served.replace(|commands| ((), Ok(commands))).await.unwrap();
        assert!(!served.is_offline());
        served.go_offline().await.unwrap();
        let made = served.to_write().await.unwrap();
        let make = |commands: &Commands| commands.call("assign", seven(), Caller::OWNER);
        made.run(make).await.unwrap();
        drop(made);
        let after = assigned(&served).await;
        let opened = served.now().unwrap().opened.clone();
        served
            .replace(|commands| {
                assert!(!commands.is_offline(), "it is the budget that is replaced");
                ((), commands.close().open())
            })
            .await
            .unwrap();
        assert!(served.is_offline());
        assert_ne!(served.now().unwrap().opened, opened);
        assert_eq!(assigned(&served).await, after);
    }
}
