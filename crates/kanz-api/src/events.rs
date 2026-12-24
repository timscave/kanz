//! What a client that holds the budget needs: the snapshot to start from, then every change once,
//! in the order of the versions.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{RawQuery, State as Extract};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use kanz_commands::{Commands, Published};
use kanz_core::Date;
use kanz_ops::Problem;
use tokio::sync::{broadcast, watch};

use crate::State;
use crate::operations::json;
use crate::refusal::Refusal;

/// A client that falls further behind than this starts again.
const KEPT: usize = 1024;
const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// How often the day is looked at. A timer for midnight would miss it when the computer slept.
const LOOK: Duration = Duration::from_secs(20);

#[derive(Clone)]
enum Sent {
    /// Written once, however many follow.
    Change {
        version: u64,
        data: Arc<str>,
    },
    Day(Date),
}

pub(crate) struct Hub {
    sender: broadcast::Sender<Sent>,
    stopped: watch::Receiver<bool>,
}

fn change(published: &Published) -> Sent {
    Sent::Change {
        version: published.version,
        data: serde_json::to_string(published).unwrap_or_default().into(),
    }
}

impl Hub {
    pub(crate) fn new(stopped: watch::Receiver<bool>) -> Self {
        Self {
            sender: broadcast::Sender::new(KEPT),
            stopped,
        }
    }

    pub(crate) fn followers(&self) -> usize {
        self.sender.receiver_count()
    }

    pub(crate) fn follow(&self, commands: &Commands) {
        let sender = self.sender.clone();
        commands.follow(move |published| {
            if sender.receiver_count() > 0 {
                let _ = sender.send(change(&published));
            }
        });
    }
}

pub(crate) async fn snapshot(Extract(state): Extract<State>) -> Result<Response, Refusal> {
    Ok(state.run(|commands| json(&commands.start()?)).await?)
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

fn restart() -> Event {
    Event::default().event("restart").data("{}")
}

/// The version a client has: what it got last, or what it says when it comes for the first time.
fn from(headers: &HeaderMap, query: Option<&str>) -> Result<Option<u64>, Problem> {
    let last = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty());
    let after = query
        .unwrap_or_default()
        .split('&')
        .find_map(|pair| pair.strip_prefix("after="));
    last.or(after)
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
    stopped: watch::Receiver<bool>,
    /// The last version that was sent, or was there at the start.
    version: u64,
    over: bool,
}

impl Stream {
    async fn next(mut self) -> Option<(Result<Event, Infallible>, Self)> {
        loop {
            if let Some(event) = self.waiting.pop_front() {
                return Some((Ok(event), self));
            }
            if self.over {
                return None;
            }
            let sent = tokio::select! {
                sent = self.receiver.recv() => sent,
                _ = self.stopped.wait_for(|stopped| *stopped) => return None,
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
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    self.waiting.push_back(restart());
                    self.over = true;
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

pub(crate) async fn stream(
    Extract(state): Extract<State>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Result<Response, Refusal> {
    let from = from(&headers, query.as_deref())?;
    // Before the file is read, so that nothing falls between the two.
    let receiver = state.events.sender.subscribe();
    let missed = state
        .run(move |commands| match from {
            Some(from) => commands.missed(from).map(|missed| (from, missed)),
            None => Ok((commands.budget().version, Some(Vec::new()))),
        })
        .await?;
    let mut stream = Stream {
        waiting: VecDeque::new(),
        receiver,
        stopped: state.events.stopped.clone(),
        version: missed.0,
        over: false,
    };
    match missed.1 {
        Some(missed) => {
            for published in &missed {
                stream.version = published.version;
                stream.waiting.push_back(event(change(published)));
            }
        }
        None => {
            stream.waiting.push_back(restart());
            stream.over = true;
        }
    }
    let events = futures_util::stream::unfold(stream, Stream::next);
    Ok(Sse::new(events)
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
        .into_response())
}

/// Does what is due once a day, and tells the clients when it is another one.
pub(crate) async fn days(state: State) {
    let mut told = state.commands.clock().now().today;
    let mut done = None;
    loop {
        let now = state.commands.clock().now().today;
        // Until it has worked: a disk that is full may be emptied.
        if done != Some(now) && state.run(Commands::daily).await.is_ok() {
            done = Some(now);
        }
        if now != told {
            told = now;
            let _ = state.events.sender.send(Sent::Day(now));
        }
        tokio::time::sleep(LOOK).await;
    }
}
