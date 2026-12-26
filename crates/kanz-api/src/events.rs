//! What a client that holds the budget needs: the snapshot to start from, then every change once,
//! in the order of the versions.

use std::collections::{HashSet, VecDeque};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Extension, RawQuery, State as Extract};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use kanz_commands::{Caller, Commands, Published, Who};
use kanz_core::{Date, Id};
use kanz_ops::Problem;
use tokio::sync::{broadcast, watch};

use crate::State;
use crate::file::Taken;
use crate::operations::json;
use crate::refusal::Refusal;
use crate::sync::Told;

/// A client that falls further behind than this starts again.
const KEPT: usize = 1024;
const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// How often the day is looked at. A timer for midnight would miss it when the computer slept.
const LOOK: Duration = Duration::from_secs(20);
/// How often it is looked whether the file is still there. A request does it too.
const LOOK_AT_THE_FILE: Duration = Duration::from_secs(2);

#[derive(Clone)]
enum Sent {
    /// Written once, however many follow.
    Change {
        version: u64,
        data: Arc<str>,
    },
    Day(Date),
}

/// The clients that follow one budget file.
pub(crate) struct Hub {
    sender: broadcast::Sender<Sent>,
    /// Turns true when another file takes its place, also when it was not Kanz that put it there.
    replaced: Arc<watch::Sender<bool>>,
    /// The last version that was saved, for a copy: it reads the rest in the log.
    version: watch::Sender<u64>,
}

fn change(published: &Published) -> Sent {
    Sent::Change {
        version: published.version,
        data: serde_json::to_string(published).unwrap_or_default().into(),
    }
}

impl Hub {
    pub(crate) fn new() -> Self {
        Self {
            sender: broadcast::Sender::new(KEPT),
            replaced: Arc::new(watch::Sender::new(false)),
            version: watch::Sender::new(0),
        }
    }

    pub(crate) fn followers(&self) -> usize {
        self.sender.receiver_count()
    }

    /// How many follow the log or get the file, for a copy.
    pub(crate) fn copies(&self) -> usize {
        self.version.receiver_count()
    }

    pub(crate) fn follow(&self, commands: &Commands) {
        let (sender, version) = (self.sender.clone(), self.version.clone());
        commands.follow(move |published| {
            version.send_replace(published.version);
            if sender.receiver_count() > 0 {
                let _ = sender.send(change(&published));
            }
        });
        // The hub ends before the budget does: see [`Self::replace`].
        let replaced = Arc::downgrade(&self.replaced);
        commands.when_gone(move || {
            if let Some(replaced) = replaced.upgrade() {
                replaced.send_replace(true);
            }
        });
    }

    /// Changes each time something was saved. It ends with the file.
    pub(crate) fn versions(&self) -> watch::Receiver<u64> {
        self.version.subscribe()
    }

    /// Turns true when another file takes the place of this one.
    pub(crate) fn ends(&self) -> watch::Receiver<bool> {
        self.replaced.subscribe()
    }

    /// Sends every client back to the snapshot. What it gives ends when nobody has the file any
    /// more.
    pub(crate) fn replace(&self) -> impl Future<Output = ()> + use<> {
        self.replaced.send_replace(true);
        let mut replaced = self.replaced.subscribe();
        async move {
            // It never changes again, so this ends when the hub is gone, and the file with it.
            while replaced.changed().await.is_ok() {}
        }
    }
}

pub(crate) async fn snapshot(Extension(file): Extension<Taken>) -> Result<Response, Refusal> {
    Ok(file.run(|commands| json(&commands.start()?)).await?)
}

fn event(sent: Sent) -> Event {
    match sent {
        Sent::Change { version, data } => Event::default()
            .event("change")
            .id(version.to_string())
            .data(&*data),
        Sent::Day(today) => Event::default()
            .event("day")
            .data(format!("{{\"today\":\"{today}\"}}")),
    }
}

pub(crate) fn field<'a>(query: Option<&'a str>, name: &str) -> Option<&'a str> {
    query
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(one, value)| (one == name).then_some(value))
}

/// The version a client has: what it got last, or what it says when it comes for the first time.
fn from(headers: &HeaderMap, query: Option<&str>) -> Result<Option<u64>, Problem> {
    let last = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty());
    last.or(field(query, "after"))
        .map(|version| {
            version
                .parse()
                .map_err(|_| Problem::invalid(format!("{version} is not a version.")))
        })
        .transpose()
}

struct Stream {
    waiting: VecDeque<Event>,
    receiver: broadcast::Receiver<Sent>,
    replaced: watch::Receiver<bool>,
    stopped: watch::Receiver<bool>,
    /// The connection whose token opened it. The owner has none.
    of: Option<Id>,
    revoked: watch::Receiver<HashSet<Id>>,
    /// How the copy is here. Nothing for a device, which has a server of its own to ask.
    told: Option<watch::Receiver<Told>>,
    /// The last version that was sent, or was there at the start.
    version: u64,
    over: bool,
}

impl Stream {
    /// The last thing it says.
    fn restart(&mut self) {
        self.waiting
            .push_back(Event::default().event("restart").data("{}"));
        self.over = true;
    }

    async fn next(mut self) -> Option<(Result<Event, Infallible>, Self)> {
        let of = self.of;
        let is_out = move |revoked: &HashSet<Id>| of.is_some_and(|id| revoked.contains(&id));
        loop {
            // It may have been revoked before the stream began, and gets nothing it missed then.
            if is_out(&self.revoked.borrow()) {
                return None;
            }
            if let Some(event) = self.waiting.pop_front() {
                return Some((Ok(event), self));
            }
            if self.over {
                return None;
            }
            let sent = tokio::select! {
                // In this order: once the file is closed, the receiver has ended too.
                biased;
                _ = self.revoked.wait_for(is_out) => return None,
                Ok(_) = self.replaced.wait_for(|replaced| *replaced) => None,
                _ = self.stopped.wait_for(|stopped| *stopped) => return None,
                Some(view) = is_told(self.told.as_mut()) => {
                    self.waiting.push_back(of_syncing(&view));
                    continue;
                }
                sent = self.receiver.recv() => Some(sent),
            };
            let Some(sent) = sent else {
                self.restart();
                continue;
            };
            match sent {
                // It was among the ones caught up on.
                Ok(Sent::Change { version, .. }) if version <= self.version => {}
                Ok(sent) => {
                    if let Sent::Change { version, .. } = sent {
                        self.version = version;
                    }
                    self.waiting.push_back(event(sent));
                }
                // The client loads the snapshot, and comes back with its version.
                Err(broadcast::error::RecvError::Lagged(_)) => self.restart(),
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

/// The next `event: sync`.
async fn is_told(told: Option<&mut watch::Receiver<Told>>) -> Option<Arc<str>> {
    let told = told?;
    told.changed().await.ok()?;
    told.borrow_and_update().view.clone()
}

fn of_syncing(view: &str) -> Event {
    Event::default().event("sync").data(view)
}

pub(crate) async fn stream(
    Extract(state): Extract<State>,
    Extension(file): Extension<Taken>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Result<Response, Refusal> {
    let from = from(&headers, query.as_deref())?;
    // Before the file is read, so that nothing falls between the two.
    let receiver = file.events.sender.subscribe();
    let replaced = file.events.ends();
    let of_another = field(query.as_deref(), "opened").is_some_and(|opened| opened != file.opened);
    let missed = file
        .run(move |commands| match from {
            Some(from) if of_another => Ok((from, None)),
            Some(from) => commands.missed(from).map(|missed| (from, missed)),
            None => Ok((commands.budget().version, Some(Vec::new()))),
        })
        .await?;
    let mut stream = Stream {
        waiting: VecDeque::new(),
        receiver,
        replaced,
        stopped: state.stopped.clone(),
        of: caller.who.connection(),
        revoked: state.revoked.subscribe(),
        told: (!matches!(caller.who, Who::Device(_))).then(|| state.host.told.subscribe()),
        version: missed.0,
        over: false,
    };
    if let Some(told) = &mut stream.told {
        let now = told.borrow_and_update().clone();
        if let Some(view) = now.view.filter(|_| now.is_first) {
            stream.waiting.push_back(of_syncing(&view));
        }
    }
    match missed.1 {
        Some(missed) => {
            for published in &missed {
                stream.version = published.version;
                stream.waiting.push_back(event(change(published)));
            }
        }
        None => stream.restart(),
    }
    let events = futures_util::stream::unfold(stream, Stream::next);
    Ok(Sse::new(events)
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
        .into_response())
}

/// Looks at the budget file for as long as nobody asks for anything. Those who only follow hear of it
/// too when it is gone, and what is open is kept before the computer is off.
pub(crate) async fn looks_at_the_file(state: State) {
    loop {
        looks_once(&state).await;
        tokio::time::sleep(LOOK_AT_THE_FILE).await;
    }
}

/// Also at the end, or what became of the file since would be noted nowhere.
pub(crate) async fn looks_once(state: &State) {
    // The file is let go again at once, or a swap would wait for it.
    let Some(file) = state.host.file.now() else {
        return;
    };
    let (opened, is_offline) = (file.opened.clone(), file.commands.is_offline());
    let looked = Taken::of(file).run(Commands::looks_after_the_file).await;
    if let (Err(problem), true) = (looked, is_offline) {
        // An `offline.db` that is not as it was left is made again.
        state.following().failed(&problem, &opened);
    }
}

/// Does what is due once a day, and tells the clients when it is another one.
pub(crate) async fn days(state: State) {
    let mut told = None;
    let mut done = None;
    loop {
        state.host.file.try_again().await;
        // The file is let go before the sleep, or a swap would wait for it.
        let now = match state.host.file.to_read().await {
            Ok(file) => {
                let now = file.commands.clock().now().today;
                // Until it has worked: a disk that is full may be emptied. A copy has nothing to do,
                // and has it once it is a main server (R5).
                let due = Some((file.opened.clone(), file.commands.is_copy(), now));
                if done != due && file.run(Commands::daily).await.is_ok() {
                    done = due;
                }
                Some(now)
            }
            Err(_) => told,
        };
        if let Some(now) = now.filter(|now| told.replace(*now).is_some_and(|told| told != *now))
            && let Some(file) = state.host.file.now()
        {
            let _ = file.events.sender.send(Sent::Day(now));
        }
        tokio::time::sleep(LOOK).await;
    }
}
