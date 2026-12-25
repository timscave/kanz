//! The HTTP API: the only way to the budget. The routes are made from the registry, and each hands
//! its input to [`Commands`] and its answer back.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use kanz_commands::admin::ADMIN;
use kanz_commands::{ALL, Commands};
use kanz_ops::Problem;
use tokio::net::TcpListener;
use tokio::sync::watch;

mod admin;
mod auth;
pub mod client;
mod events;
mod file;
mod idle;
mod input;
mod openapi;
mod operations;
mod page;
mod refusal;

pub use input::Fields;
pub use openapi::document;

/// What every request works with.
#[derive(Clone)]
pub(crate) struct State(Arc<Shared>);

pub(crate) struct Shared {
    file: file::Served,
    token: String,
    /// Turns true when the server stops.
    stopped: watch::Receiver<bool>,
    idle: idle::Idle,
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
        let (stop, stopped) = watch::channel(false);
        Self {
            state: State(Arc::new(Shared {
                file: file::Served::new(commands),
                token,
                stopped,
                idle: idle::Idle::new(),
            })),
            stop,
        }
    }

    /// Ends when nobody asked anything and nobody followed the events for this long.
    pub fn unused_for(&self, long: Duration) -> impl Future<Output = ()> + Send + use<> {
        let state = self.state.clone();
        async move {
            while state.idle.since() < long {
                tokio::time::sleep(long / 10).await;
                if state.file.current().events.followers() > 0 {
                    state.idle.asked();
                }
            }
        }
    }

    /// Serves another budget file from now on, while clients go on asking.
    ///
    /// - Open `next` first. It must be another file than the one that is served.
    /// - The writes that run end on the old file, and those that come meanwhile wait and go to
    ///   `next`. None is refused for it. A read goes on with the file it began with.
    /// - Every client that follows is told to load the budget again, and gets nothing of the old
    ///   file after that.
    /// - It returns when nobody uses the old file any more and it is closed, unless the caller kept
    ///   its `Commands`. The same file can then be opened again and be the next.
    /// - When it fails, the old file is served as before and nobody was told anything. The same is
    ///   true when it is given up before the change. Given up after, the change stays.
    ///
    /// Never wait for it inside a request: it waits for the requests on the old file to end.
    pub async fn swap(&self, next: Arc<Commands>) -> Result<(), Problem> {
        self.state.file.swap(next).await
    }

    pub fn router(&self) -> Router {
        let mut router = Router::new()
            .route("/v1/snapshot", axum::routing::get(events::snapshot))
            .route("/v1/events", axum::routing::get(events::stream))
            .route("/v1/openapi.json", axum::routing::get(openapi::serve));
        for operation in ALL.iter() {
            let path = format!("/v1{}", operation.definition.path);
            router = router.route(&path, operations::route(operation));
        }
        for operation in ADMIN.iter() {
            let path = format!("/v1{}", operation.definition.path);
            router = router.route(&path, operations::admin_route(operation));
        }
        router
            .route("/v1/admin/export", axum::routing::get(admin::export))
            .fallback(page::serve)
            .layer(axum::middleware::from_fn_with_state(
                self.state.clone(),
                auth::check,
            ))
            // The only thing that is told to anyone.
            .route("/health", axum::routing::get(page::health))
            .with_state(self.state.clone())
    }

    /// Answers until `until` is over, then ends the event streams and finishes what was asked. Does
    /// what is due once a day too.
    pub async fn serve(
        self,
        listener: TcpListener,
        until: impl Future<Output = ()> + Send + 'static,
    ) -> std::io::Result<()> {
        let days = tokio::spawn(events::days(self.state.clone()));
        let served = self.answer(listener, until).await;
        days.abort();
        served
    }

    /// Only answers, for a command that needs the budget for a moment.
    pub async fn answer(
        self,
        listener: TcpListener,
        until: impl Future<Output = ()> + Send + 'static,
    ) -> std::io::Result<()> {
        let router = self.router();
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                until.await;
                let _ = self.stop.send(true);
            })
            .await
    }
}
