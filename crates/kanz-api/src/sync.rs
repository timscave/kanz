//! What is asked about the main server of this machine, and how `kanz-sync` gets to the budget that is
//! served.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Extension, RawPathParams, RawQuery, State as Extract};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, post, put};
use kanz_commands::sync::{Role, SyncView, Syncing};
use kanz_commands::{Caller, Clock, Commands, Unopened};
use kanz_ops::{Code, Method, OPENED, Problem};
use kanz_sync::{Around, Asker};
use tokio::sync::watch;

use crate::State;
use crate::auth::MadeFor;
use crate::file::Served;
use crate::input::Fields;
use crate::network::Network;
use crate::operations::{json, read};
use crate::refusal::Refusal;

/// The last `event: sync`, for the streams that are open and for those that begin.
#[derive(Clone, Default)]
pub(crate) struct Told {
    /// Written once, however many follow.
    pub(crate) view: Option<Arc<str>>,
    /// Whether a stream begins with it. A main server has nothing to say, unless another one took its place
    /// or a person has to choose about something from when it was a copy.
    pub(crate) is_first: bool,
}

/// The budget that is served, as the task has it that follows the main server.
#[derive(Clone)]
pub(crate) struct Host {
    pub(crate) file: Arc<Served>,
    pub(crate) network: Arc<Network>,
    pub(crate) told: watch::Sender<Told>,
    pub(crate) clock: Arc<Clock>,
    pub(crate) around: Arc<dyn Around>,
}

impl kanz_sync::Server for Host {
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Commands) -> Result<T, Problem> + Send + 'static,
    ) -> Result<T, Problem> {
        // Apart, so that the file is let go of also when nobody waits for this any more, or not now: a
        // replacement would wait for it for ever.
        let file = Arc::clone(&self.file);
        let run = async move {
            // A budget that was put in its place and could not be opened is opened as soon as it can be.
            file.try_again().await;
            let file = file.to_read().await?;
            // An `offline.db` is made of the budget here, and has nothing to do with the main server.
            file.run(move |commands| work(commands.confirmed())).await
        };
        tokio::spawn(run)
            .await
            .unwrap_or_else(|_| Err(crate::file::stopped()))
    }

    async fn run_as_served<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Commands) -> Result<T, Problem> + Send + 'static,
    ) -> Result<T, Problem> {
        let file = Arc::clone(&self.file);
        let run = async move {
            file.try_again().await;
            file.to_write().await?.run(work).await
        };
        tokio::spawn(run)
            .await
            .unwrap_or_else(|_| Err(crate::file::stopped()))
    }

    async fn replace<T: Send + 'static>(
        &self,
        work: impl FnOnce(Commands) -> (T, Result<Commands, Box<Unopened>>) + Send + 'static,
    ) -> Result<T, Problem> {
        self.file.replace(work).await
    }

    async fn go_offline(&self) -> Result<bool, Problem> {
        self.file.go_offline().await
    }

    async fn show_what_waits(&self) -> Result<bool, Problem> {
        self.file.show_what_waits().await
    }

    async fn come_back(&self) -> Result<(), Problem> {
        self.file.come_back().await
    }

    fn is_offline(&self) -> bool {
        self.file.is_offline()
    }

    fn serves(&self, opened: &str) -> bool {
        (self.file.now()).is_some_and(|file| file.opened == opened)
    }

    fn clock(&self) -> &Clock {
        &self.clock
    }

    fn around(&self) -> Arc<dyn Around> {
        Arc::clone(&self.around)
    }

    fn tell(&self, view: &SyncView) {
        let is_first = view.role == Role::Copy || view.reason.is_some() || view.conflicts > 0;
        let view = serde_json::to_string(view).unwrap_or_default().into();
        self.told.send_if_modified(|told| {
            // Nothing was ever said, and there is nothing to say.
            let is_new = is_first || told.view.is_some();
            if is_new {
                *told = Told {
                    view: Some(view),
                    is_first,
                };
            }
            is_new
        });
    }

    fn changed_its_role(&self) {
        // Those who follow this machine ask again whom they have to do with.
        self.network.is_replaced();
    }
}

/// Says it on this computer too when a device tells a main server that another machine took its place.
pub(crate) async fn hears_of_another(state: State) {
    let mut replaced = state.host.network.replaced();
    while replaced.changed().await.is_ok() {
        state.following().look();
    }
}

/// `auth::check` has made sure who asks. The budget is let go of before anything here is waited for,
/// since it may be replaced (R46).
pub(crate) fn route(one: &'static Syncing) -> MethodRouter<State> {
    let fields = Fields::of(&one.input_schema());
    let answer = async move |Extract(state): Extract<State>,
                             Extension(caller): Extension<Caller>,
                             Extension(MadeFor(history)): Extension<MadeFor>,
                             path: RawPathParams,
                             RawQuery(query): RawQuery,
                             body: Bytes|
                -> Result<Response, Refusal> {
        if !one.is_for(caller.who) {
            let problem = Problem::new(Code::Unauthorized, "A connected app cannot do this.")
                .next("Do it in the app, or with kanz on this computer.");
            return Ok((StatusCode::FORBIDDEN, Json(problem)).into_response());
        }
        let input = read(&fields, &path, query.as_deref(), &body)?;
        // It may have been revoked since it was let in.
        let file = state.host.file.to_read().await?;
        file.run(move |commands| commands.is_let_in(caller.who))
            .await?;
        drop(file);
        let by = Asker {
            who: caller.who,
            history,
        };
        let mut answer = json(&state.following().call(one.ask, input, by).await?)?;
        // Of the file that is served now, which may be another one than when this was asked.
        let opened = state.host.file.now();
        if let Some(opened) = opened.and_then(|file| HeaderValue::try_from(&file.opened).ok()) {
            answer.headers_mut().insert(OPENED, opened);
        }
        Ok(answer)
    };
    match one.definition.method {
        Method::Get => get(answer),
        Method::Post => post(answer),
        Method::Put | Method::Patch => put(answer),
        Method::Delete => delete(answer),
    }
}
