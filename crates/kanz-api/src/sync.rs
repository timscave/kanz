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
    ) -> Result<(T, String), Problem> {
        let file = Arc::clone(&self.file);
        let run = async move {
            file.try_again().await;
            let file = file.to_write().await?;
            Ok((file.run(work).await?, file.opened.clone()))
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
        let (answer, read_from) = state.following().call(one.ask, input, by).await?;
        // What was read from a budget is of that file, also when another one is served by now: whoever chooses
        // sends its version with this name (R49). The rest says which file there is now, which may be another one
        // than when this was asked.
        let opened = read_from.or_else(|| Some(state.host.file.now()?.opened.clone()));
        let mut answer = json(&answer)?;
        if let Some(opened) = opened.and_then(|opened| HeaderValue::try_from(opened).ok()) {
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use axum::http::header::AUTHORIZATION;
    use hyper::service::Service;
    use hyper_util::service::TowerToHyperService;
    use jiff::tz::TimeZone;
    use kanz_commands::conflicts::ConflictList;
    use kanz_commands::{Limits, sample};
    use kanz_sync::{Address, Connects};
    use serde_json::json;

    use super::*;
    use crate::Api;

    const TOKEN: &str = "the-token-of-this-launch";

    type Comes = Box<dyn FnOnce() + Send>;

    /// Everything that touches a file is done at once, and once something else comes right before it.
    #[derive(Default)]
    struct AtOnce {
        /// What comes, and how many go before it.
        next: Mutex<Option<(usize, Comes)>>,
    }

    impl Around for AtOnce {
        fn connect(&self, _: &Address) -> Connects {
            unreachable!("nobody follows anybody here")
        }

        fn works(&self, work: Box<dyn FnOnce() + Send>) {
            let mut next = self.next.lock().unwrap();
            match next.take() {
                Some((0, comes)) => comes(),
                Some((left, comes)) => *next = Some((left - 1, comes)),
                None => {}
            }
            drop(next);
            work();
        }
    }

    /// The file that the list of conflicts says it is of, and its version.
    async fn conflicts(router: Router) -> (String, u64) {
        let request = Request::get("/v1/sync/conflicts")
            .header(AUTHORIZATION, format!("Bearer {TOKEN}"))
            .body(Body::empty());
        let router = TowerToHyperService::new(router);
        let answer = router.call(request.unwrap()).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        let opened = answer.headers()[OPENED].to_str().unwrap().to_owned();
        let list = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
        let list: ConflictList = serde_json::from_slice(&list).unwrap();
        (opened, list.version)
    }

    /// R24, R49: another budget takes the place of the one that is served, right after the list was read from
    /// that one. Whoever chooses from it sends its version with the name of its file, so the two have to belong
    /// together. It is tried before each thing that is done with a file, and one of them reads the list.
    #[tokio::test]
    async fn a_list_of_conflicts_is_of_the_file_that_it_was_read_from() {
        let made = tempfile::tempdir().unwrap();
        let made = made.path().join("kanz.db");
        drop(sample::seed(&made, TimeZone::UTC).unwrap());
        let mut came_between = 0;
        for before in 0..6 {
            let folder = tempfile::tempdir().unwrap();
            let budget = |name: &str| {
                let path = folder.path().join(name).join("kanz.db");
                std::fs::create_dir(path.parent().unwrap()).unwrap();
                std::fs::copy(&made, &path).unwrap();
                let clock = Clock::fixed(TimeZone::UTC, 1_797_325_920);
                Arc::new(Commands::open(&path, clock, Limits::default()).unwrap())
            };
            let (one, other) = (budget("one"), budget("other"));
            let assign = json!({"category": "Groceries", "add": 1});
            other.call("assign", assign, Caller::OWNER).unwrap();
            let versions = [one.budget().version, other.budget().version];
            assert_ne!(versions[0], versions[1]);

            let around = Arc::new(AtOnce::default());
            let api = Api::within(one, TOKEN.to_owned(), Arc::clone(&around) as _);
            let served = || api.state.host.file.now().unwrap().opened.clone();
            let first = served();
            let swaps = api.clone();
            let comes: Comes = Box::new(move || {
                tokio::spawn(async move { swaps.swap(|_| Ok(other)).await.unwrap() });
            });
            *around.next.lock().unwrap() = Some((before, comes));
            let (opened, version) = conflicts(api.router()).await;
            let second = served();
            let of = [&first, &second].map(|name| *name == opened);
            let read_from = versions.map(|one| one == version);
            assert!(
                of == read_from || first == second,
                "{before}: {of:?} {read_from:?}"
            );
            came_between += usize::from(read_from[0] && first != second);
        }
        assert!(came_between > 0);
    }
}
