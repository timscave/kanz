//! A copy of the budget that follows the main server: the connection, the first download, the log, and
//! coming back after a cut. The design is in `docs/architecture/sync.md`.
//!
//! [`states`] decides, with no input and no output. One task does what it says, and [`Following`] is
//! how everyone else asks for something.

use std::future::{Future, pending};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use kanz_commands::conflicts::{Chosen, SettleConflictInput};
use kanz_commands::queue::{Asked, Found, is_of_the_machine};
use kanz_commands::sync::{Ask, ConnectMainInput, Connected, DisconnectMainInput, SyncView};
use kanz_commands::{Clock, Commands, Unopened, Who};
use kanz_core::Id;
use kanz_ops::{Code, Problem, read_input};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;

mod address;
mod around;
mod client;
mod device;
mod download;
mod events;
mod follower;
mod join;
mod old;
pub mod promote;
mod sending;
pub mod states;
mod view;

pub use address::{Address, is_private};
pub use around::{Around, Connects, Stream, away, computer};
pub use sending::Wrote;

use follower::{Did, Follower, Order, Seen, of_here};
use sending::Writer;

/// The server whose budget follows another one. A clone is of the same.
pub trait Server: Clone + Send + Sync + 'static {
    /// Runs something on the budget as the main server has it, `kanz.db`, whichever file is served. The
    /// budget is let go of when that is over, whether or not anybody waits for this: [`Self::replace`]
    /// waits until nobody has it.
    fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Commands) -> Result<T, Problem> + Send + 'static,
    ) -> impl Future<Output = Result<T, Problem>> + Send;

    /// The same on the file that is served: the budget as it is shown here. No other file takes its place
    /// meanwhile. The name of that file comes with it, since another one may be served right after (R50).
    fn run_as_served<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Commands) -> Result<T, Problem> + Send + 'static,
    ) -> impl Future<Output = Result<(T, String), Problem>> + Send;

    /// Has another file take the place of the budget while nothing is served (R4). `work` gives back
    /// what is served from then on.
    fn replace<T: Send + 'static>(
        &self,
        work: impl FnOnce(Commands) -> (T, Result<Commands, Box<Unopened>>) + Send + 'static,
    ) -> impl Future<Output = Result<T, Problem>> + Send;

    /// Serves an `offline.db` from now on: the budget with all that is in the queue made on it (R2, R46).
    /// Nothing is done where one is served that has it all. Answers whether one was made.
    fn go_offline(&self) -> impl Future<Output = Result<bool, Problem>> + Send;

    /// The same when something waits that the file does not have which is served, as when there was no
    /// room for it.
    fn show_what_waits(&self) -> impl Future<Output = Result<bool, Problem>> + Send;

    /// Serves the budget as the main server has it again, unless something waits (R48).
    fn come_back(&self) -> impl Future<Output = Result<(), Problem>> + Send;

    /// Whether an `offline.db` is served.
    fn is_offline(&self) -> bool;

    /// Whether the file with this name is served now. Each one gets a name of its own as it is served (R50).
    fn serves(&self, opened: &str) -> bool;

    /// The clock of the budget, also while none is served.
    fn clock(&self) -> &Clock;

    /// The network it is on, and the threads for its files.
    fn around(&self) -> Arc<dyn Around>;

    /// Tells those who follow this server that the state is another one.
    fn tell(&self, view: &SyncView);

    /// This machine is a copy from now on, or none any more.
    fn changed_its_role(&self);
}

/// How long `sync_now` waits for the try that it starts, `connect_main` for the first changes, and
/// `settle_conflict` for the main server.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long `get_sync` waits for the first try after the start. Nobody knows how it is before.
const FIRST: Duration = Duration::from_secs(4);
/// How long the end of the task is waited for.
const ENDS: Duration = Duration::from_secs(3);

/// Whoever asks for one of [`kanz_commands::sync::SYNC`].
#[derive(Clone, Debug)]
pub struct Asker {
    pub who: Who,
    /// The history of the budget that they have in front of them (R49).
    pub history: String,
}

/// The task that has to do with the main server, for those who ask something of it.
pub struct Following<S> {
    server: S,
    orders: mpsc::Sender<Order>,
    seen: watch::Receiver<Seen>,
    stays: bool,
    task: Mutex<Option<JoinHandle<()>>>,
}

fn stopped() -> Problem {
    Problem::new(Code::Internal, "Kanz stopped in the middle of it.")
        .next("kanz sync status says how it is.")
}

fn to_value(answer: &impl serde::Serialize) -> Result<Value, Problem> {
    serde_json::to_value(answer).map_err(|error| Problem::new(Code::Internal, error.to_string()))
}

impl<S: Server> Following<S> {
    /// Starts it. It ends once `stopped` is true. `stays` is false for a server that lives as long as one
    /// command: it has no other time to send a change than that of its first try.
    pub fn start(server: S, stays: bool, stopped: watch::Receiver<bool>) -> Self {
        let (orders, received) = mpsc::channel(8);
        let first = Seen {
            is_trying: true,
            is_first: true,
            ..Seen::default()
        };
        let (see, seen) = watch::channel(first);
        let follower = Follower::new(server.clone(), stays, see, stopped.clone());
        // Weak, so that the follower ends when nobody can ask it anything any more. Both end with it.
        let tells = old::tells(server.clone(), orders.downgrade(), stopped);
        let task = async move {
            tokio::select! {
                biased;
                () = follower.run(received) => {}
                () = async {
                    if stays {
                        tells.await;
                    }
                    pending().await
                } => {}
            }
        };
        Self {
            server,
            orders,
            seen,
            stays,
            task: Mutex::new(Some(tokio::spawn(task))),
        }
    }

    /// Returns once it has ended, after it was told to.
    pub async fn ended(&self) {
        let task = (self.task.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(task) = task {
            let _ = timeout(ENDS, task).await;
        }
    }

    /// Something about this machine has changed that the task did not do.
    pub fn look(&self) {
        // One that is not taken now has as many before it that say the same.
        let _ = self.orders.try_send(Order::Look);
    }

    /// A change was made on the `offline.db`, and waits for the main server.
    pub fn made(&self) {
        let _ = self.orders.try_send(Order::Made);
    }

    /// A change is in the queue, and the `offline.db` that is served does not have it.
    pub fn lacks(&self) {
        let _ = self.orders.try_send(Order::Lacks);
    }

    /// Something could not be read or written while the `offline.db` with this name was served. A person has to
    /// hear of it, unless it was that file, which is made again.
    pub fn failed(&self, problem: &Problem, opened: &str) {
        if is_of_the_machine(problem) {
            let failed = Order::Failed(of_here(problem), opened.to_owned());
            let _ = self.orders.try_send(failed);
        }
    }

    /// Runs one of [`kanz_commands::sync::SYNC`]. Never have the budget while you wait for it: it may be
    /// replaced.
    ///
    /// The name is that of the file that the answer was read from. Nothing where it is about the machine.
    pub async fn call(
        &self,
        ask: Ask,
        input: Value,
        by: Asker,
    ) -> Result<(Value, Option<String>), Problem> {
        let of_the_machine = match ask {
            Ask::GetSync => {
                let mut seen = self.seen.clone();
                let _ = timeout(FIRST, seen.wait_for(|seen| !seen.is_first)).await;
                to_value(&self.view().await?)
            }
            Ask::SyncNow => {
                let (answer, answered) = oneshot::channel();
                self.order(Order::Now(answer)).await?;
                let _ = timeout(PATIENCE, answered).await;
                to_value(&self.view().await?)
            }
            Ask::ListConflicts => {
                self.has_tried().await;
                let (list, opened) = self.server.run_as_served(Commands::list_conflicts).await?;
                return Ok((to_value(&list)?, Some(opened)));
            }
            Ask::SettleConflict => {
                let (settled, opened) = self.settle(read_input(input)?, by).await?;
                return Ok((settled, Some(opened)));
            }
            Ask::ConnectMain => {
                let input: ConnectMainInput = read_input(input)?;
                let (answer, answered) = oneshot::channel();
                self.order(Order::Connect(input, answer)).await?;
                let did = answered.await.map_err(|_| stopped())??;
                self.is_over(PATIENCE).await;
                self.done(did).await
            }
            Ask::DisconnectMain => {
                let input: DisconnectMainInput = read_input(input)?;
                let (answer, answered) = oneshot::channel();
                self.order(Order::Disconnect(input, answer)).await?;
                self.done(answered.await.map_err(|_| stopped())??).await
            }
        };
        Ok((of_the_machine?, None))
    }

    /// A server that lives as long as one command hears of the main server only now.
    async fn has_tried(&self) {
        if !self.stays {
            self.is_over(PATIENCE).await;
        }
    }

    /// Settles a conflict, and says what came of it once that is known, or after 10 seconds. Never have the
    /// budget while you wait for it (R46).
    async fn settle(
        &self,
        input: SettleConflictInput,
        by: Asker,
    ) -> Result<(Value, String), Problem> {
        self.has_tried().await;
        let settle = move |commands: &Commands| commands.settle(&by.history, &input, by.who);
        let kept = match self.server.run_as_served(settle).await {
            Ok((Chosen::Kept(kept), _)) => kept,
            Ok((Chosen::LeftOut(settled), opened)) => {
                self.order(Order::LeftOut).await?;
                return Ok((to_value(&settled)?, opened));
            }
            Err(refused) => {
                // One that was left out before is in the list again.
                self.look();
                return Err(refused);
            }
        };
        let (answer, answered) = oneshot::channel();
        // It is kept, whatever is said about it.
        if self.order(Order::Kept(answer)).await.is_ok() {
            let _ = timeout(PATIENCE, answered).await;
        }
        let settled = self
            .server
            .run_as_served(move |commands| commands.settled(&kept));
        let (settled, opened) = settled.await?;
        Ok((to_value(&settled)?, opened))
    }

    /// Whether a change waits for the first try after the start, also when an `offline.db` is served. It does
    /// only where the server ends with it: nothing would ever be sent there otherwise.
    pub fn waits_for_the_first_try(&self) -> bool {
        !self.stays && self.seen.borrow().is_first
    }

    /// Hands a write of a copy to the main server, and says what came of it. `found` is its row, when it
    /// was sent before. Never have the budget while you wait for it (R46).
    ///
    /// Whoever is refused may have asked while the first try with its key had no row yet, so it is looked
    /// for once more. Nobody is told that nothing was changed when the change is in the queue (R13).
    pub async fn write(&self, asked: Asked, found: Option<Id>) -> Result<Wrote, Problem> {
        let again = asked.clone();
        let refused = match self.hand_over(asked, found).await {
            Ok(wrote) => return Ok(wrote),
            Err(refused) => refused,
        };
        match self.server.run(move |commands| commands.find(&again)).await {
            Ok(Some(Found::Queued(id))) => Ok(Wrote::Queued(id)),
            Ok(Some(Found::Answered(_))) => Ok(Wrote::Again),
            // Nobody knows, and so nobody says that nothing was done. When it is refused for want of a
            // budget it is not in the queue, and it was looked for in the `offline.db` before it came here.
            Err(problem) if is_of_the_machine(&problem) && refused.code != Code::NoBudget => {
                Err(problem)
            }
            Ok(None) | Err(_) => Err(refused),
        }
    }

    async fn hand_over(&self, asked: Asked, found: Option<Id>) -> Result<Wrote, Problem> {
        let (answer, answered) = oneshot::channel();
        let writer = Writer {
            asked,
            found,
            answer,
        };
        self.order(Order::Write(Box::new(writer))).await?;
        answered.await.map_err(|_| stopped())?
    }

    async fn done(&self, did: Did) -> Result<Value, Problem> {
        to_value(&Connected {
            did: did.did,
            kept: did.kept.budget.map(|kept| kept.display().to_string()),
            kept_queue: did.kept.queue.map(|kept| kept.display().to_string()),
            only_here: did.kept.only_here,
            sync: self.view().await?,
        })
    }

    async fn order(&self, order: Order) -> Result<(), Problem> {
        self.orders.send(order).await.map_err(|_| stopped())
    }

    /// Waits until the try that is under way is over.
    async fn is_over(&self, patience: Duration) {
        let mut seen = self.seen.clone();
        let _ = timeout(patience, seen.wait_for(|seen| !seen.is_trying)).await;
    }

    async fn view(&self) -> Result<SyncView, Problem> {
        let shown = self.seen.borrow().shown.clone();
        let is_offline = self.server.is_offline();
        self.server
            .run(move |commands| view::view(commands, &shown, is_offline))
            .await
    }
}
