//! The HTTP API: the only way to the budget. The routes are made from the registry, and each hands
//! its input to [`Commands`] and its answer back.

use std::collections::HashSet;
use std::future::Future;
use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use axum::Router;
use kanz_commands::{Commands, Unopened};
use kanz_core::Id;
use kanz_ops::Problem;
use kanz_sync::{Around, Following, Stream};
use tokio::net::TcpListener;
use tokio::sync::watch;

mod admin;
mod auth;
pub mod client;
mod connections;
mod copy;
mod events;
mod file;
mod idle;
mod input;
mod network;
mod openapi;
mod operations;
mod page;
mod places;
mod refusal;
mod routes;
mod sync;
mod tries;

pub use input::Fields;
pub use kanz_sync::is_private;
pub use openapi::document;
pub use routes::routes;

/// What every request works with.
#[derive(Clone)]
pub(crate) struct State(Arc<Shared>);

pub(crate) struct Shared {
    host: sync::Host,
    /// Whom this machine follows. It is started when `serve` begins, or when somebody asks about it: a
    /// server that lives as long as one command has nothing to do with the main server unless that is
    /// about it, or changes something.
    following: OnceLock<Following<sync::Host>>,
    token: String,
    /// Turns true when the server stops.
    stopped: watch::Receiver<bool>,
    idle: idle::Idle,
    /// Who was revoked since the server started. A number is never given to another one.
    revoked: watch::Sender<HashSet<Id>>,
}

impl Shared {
    fn following(&self) -> &Following<sync::Host> {
        self.follows(false)
    }

    /// `stays` is whether this server goes on after what it was asked. The first who asks decides it.
    fn follows(&self, stays: bool) -> &Following<sync::Host> {
        self.following
            .get_or_init(|| Following::start(self.host.clone(), stays, self.stopped.clone()))
    }
}

/// Ends what somebody has open as soon as they are revoked in a budget: the connections of a device,
/// and the event streams of anybody.
fn ends_the_revoked(
    network: &Arc<network::Network>,
    revoked: &watch::Sender<HashSet<Id>>,
) -> impl Fn(&Commands) + Send + Sync + use<> {
    let (network, revoked) = (Arc::clone(network), revoked.clone());
    move |commands| {
        let (network, revoked) = (Arc::clone(&network), revoked.clone());
        commands.when_revoked(move |one| {
            revoked.send_modify(|all| {
                all.insert(one);
            });
            network.cut(one);
        });
    }
}

impl std::ops::Deref for State {
    type Target = Shared;

    fn deref(&self) -> &Shared {
        &self.0
    }
}

/// The API on a budget, and the end of its event streams. A clone is of the same server: keep one to
/// change the file while the other serves.
#[derive(Clone)]
pub struct Api {
    state: State,
    stop: watch::Sender<bool>,
}

impl Api {
    /// `token` is the owner's.
    pub fn new(commands: Arc<Commands>, token: String) -> Self {
        Self::within(commands, token, kanz_sync::computer())
    }

    /// The same, for a machine that has something else around it than a computer: see
    /// [`kanz_sync::Around`].
    pub fn within(commands: Arc<Commands>, token: String, around: Arc<dyn Around>) -> Self {
        let (stop, stopped) = watch::channel(false);
        let (network, revoked) = (Arc::default(), watch::Sender::default());
        let tell = ends_the_revoked(&network, &revoked);
        let state = State(Arc::new(Shared {
            host: sync::Host {
                clock: commands.to_open_again().clock,
                file: Arc::new(file::Served::new(commands, tell, Arc::clone(&around))),
                network,
                told: watch::Sender::default(),
                around,
            },
            following: OnceLock::new(),
            token,
            stopped,
            idle: idle::Idle::new(),
            revoked,
        }));
        Self { state, stop }
    }

    /// Ends when nobody asked anything for this long, no page followed the events and no other
    /// machine followed the log. **For a server that stops because nobody needs it.**
    pub fn unused_by_anyone_for(&self, long: Duration) -> impl Future<Output = ()> + Send + use<> {
        self.unused(long, |events| events.followers() + events.copies())
    }

    /// The same, but a machine that only follows the log does not count. **For a server that starts
    /// again and is back in a moment:** a copy follows all day, and connects again by itself.
    pub fn unused_except_by_copies_for(
        &self,
        long: Duration,
    ) -> impl Future<Output = ()> + Send + use<> {
        self.unused(long, events::Hub::followers)
    }

    fn unused(
        &self,
        long: Duration,
        following: fn(&events::Hub) -> usize,
    ) -> impl Future<Output = ()> + Send + use<> {
        let state = self.state.clone();
        async move {
            // Each of these keeps its own, since they do not count the same.
            let mut followed = Instant::now();
            while state.idle.since().min(followed.elapsed()) < long {
                tokio::time::sleep(long / 10).await;
                // Those who followed come back once another file has taken its place.
                if (state.host.file.now()).is_none_or(|file| following(&file.events) > 0) {
                    followed = Instant::now();
                }
            }
        }
    }

    /// Serves another budget file from now on, while clients go on asking. A copy does it by itself when
    /// its main server is away, and when it is back.
    ///
    /// - The writes that run end on the old file. Then `make` gets that one and gives the next, which
    ///   must be another file. So it may be made of what those writes left.
    /// - The writes that come meanwhile wait and go to the new file. There a write is refused with
    ///   `stale` when that is of another history than it was made for. A read goes on with the file it
    ///   began with.
    /// - Every client that follows is told to load the budget again, and gets nothing of the old
    ///   file after that.
    /// - It returns when nobody uses the old file any more and it is closed, unless the caller kept
    ///   its `Commands`. The same file can then be opened again and be the next.
    /// - When it fails, the old file is served as before and nobody was told anything. The same is
    ///   true when it is given up before the change. Given up after, the change stays.
    ///
    /// Never wait for it inside a request: it waits for the requests on the old file to end.
    pub async fn swap(
        &self,
        make: impl FnOnce(&Arc<Commands>) -> Result<Arc<Commands>, Problem> + Send + 'static,
    ) -> Result<(), Problem> {
        let file = &self.state.host.file;
        file.swap(|current| make(current).map(Some)).await?;
        Ok(())
    }

    /// Has another file take the very place of the budget here, while clients go on asking (R4 in
    /// `docs/architecture/sync.md`). `work` gets the budget to close it, replaces the file, and gives
    /// back what is served from then on. What it answers beside that comes back.
    ///
    /// - Prepare the new file first. While `work` runs nobody is answered: the requests that have the
    ///   file have ended by then, and all that come wait, reads too.
    /// - Compare in `work` what has to be so of the old budget. No write can come after that.
    /// - `work` gives back an open budget whatever happens, the old one when nothing was changed. When
    ///   none can be opened every request gets the reason, and `serve` tries again now and then.
    /// - Every client that follows is told to load the budget again.
    /// - It goes on to its end when whoever asked for it gives up.
    /// - It is an error, and `work` never runs, when somebody else has the `Commands` too.
    ///
    /// Never wait for it inside a request: it waits for the requests to end.
    pub async fn replace<T: Send + 'static>(
        &self,
        work: impl FnOnce(Commands) -> (T, Result<Commands, Box<Unopened>>) + Send + 'static,
    ) -> Result<T, Problem> {
        self.state.host.file.replace(work).await
    }

    pub fn router(&self) -> Router {
        routes::here(&self.state)
    }

    /// Answers until `until` is over, then ends the event streams and finishes what was asked. Does
    /// what is due once a day too, and follows the main server when this machine has a copy.
    pub async fn serve(
        self,
        listener: TcpListener,
        until: impl Future<Output = ()> + Send + 'static,
    ) -> std::io::Result<()> {
        self.state.follows(true);
        let days = tokio::spawn(events::days(self.state.clone()));
        let heard = tokio::spawn(sync::hears_of_another(self.state.clone()));
        let looks = tokio::spawn(events::looks_at_the_file(self.state.clone()));
        let state = self.state.clone();
        let served = self.answer(listener, until).await;
        days.abort();
        heard.abort();
        looks.abort();
        events::looks_once(&state).await;
        served
    }

    /// Only answers, for a command that needs the budget for a moment.
    pub async fn answer(
        self,
        listener: TcpListener,
        until: impl Future<Output = ()> + Send + 'static,
    ) -> std::io::Result<()> {
        let (router, state) = (self.router(), self.state.clone());
        let served = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                until.await;
                let _ = self.stop.send(true);
            })
            .await;
        if let Some(following) = state.following.get() {
            following.ended().await;
        }
        served
    }

    /// Answers the owner's devices at an address of a private network, beside `serve`. It ends when
    /// `serve` was asked to, and what the devices had asked is finished.
    pub async fn serve_devices(self, listener: TcpListener) {
        let router = routes::on_the_network(&self.state);
        network::serve(self.state, router, listener).await;
    }

    /// What answers the owner's devices when their connections do not come by a listener.
    pub fn for_devices(&self) -> ForDevices {
        ForDevices {
            state: self.state.clone(),
            router: routes::on_the_network(&self.state),
        }
    }

    /// Ends when the server is asked to stop.
    pub fn stopped(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut stopped = self.state.stopped.clone();
        async move {
            let _ = stopped.wait_for(|stopped| *stopped).await;
        }
    }
}

/// Answers one connection of a device at a time, as `Api::serve_devices` does.
#[derive(Clone)]
pub struct ForDevices {
    state: State,
    router: Router,
}

impl ForDevices {
    /// `from` is the address that the device is at.
    pub async fn answer(self, stream: impl Stream, from: IpAddr) {
        network::answer_one(self.state, self.router, stream, from).await;
    }
}
