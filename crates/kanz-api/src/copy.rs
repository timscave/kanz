//! What a main server answers another machine of the owner's that keeps a copy of the budget: hello,
//! the whole file, and the log. And the headers such a machine sends with every request
//! (`docs/architecture/sync.md`). All of it is at the network address alone.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::fs;
use std::io::{self, Read};
use std::sync::{Arc, Weak};
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Extension, RawQuery, State as Extract};
use axum::http::header::{CONTENT_ENCODING, CONTENT_TYPE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use flate2::Compression;
use flate2::read::GzEncoder;
use kanz_commands::{Commands, CopySays, Last, LogPart};
use kanz_core::Id;
use kanz_ops::{Code, Problem};
use kanz_store::Logged;
use kanz_sync::Around;
use tokio::sync::watch;

use crate::State;
use crate::events::field;
use crate::file::{File, Taken};
use crate::network::Network;
use crate::operations::json;
use crate::places::Place;
use crate::refusal::Refusal;

const BUDGET: &str = "kanz-budget";
const FORMAT: &str = "kanz-format";
const REPLACED: &str = "kanz-replaced";
/// The version a file is at.
const VERSION: &str = "kanz-version";

/// Whether a person makes the main server that asks a copy of this one.
const JOINS: &str = "kanz-joins";

/// The name of the machine that follows the log.
const NAME: &str = "kanz-name";

/// The one route that no header closes: a copy finds out there what is wrong.
pub(crate) const HELLO: &str = "/v1/copy/hello";

/// A copy takes its main server for silent after three of these.
const BEAT: Duration = Duration::from_secs(1);

/// How much of a file is packed at a time.
const PART: usize = 64 * 1024;

/// A header that is there once. Two of them could be read as either.
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Problem> {
    let mut all = headers.get_all(name).iter();
    match (all.next().map(|one| one.to_str()), all.next()) {
        (None, _) => Ok(None),
        (Some(Ok(value)), None) => Ok(Some(value)),
        _ => Err(Problem::invalid(format!(
            "The header {name} cannot be read."
        ))),
    }
}

fn number(headers: &HeaderMap, name: &str) -> Result<Option<i64>, Problem> {
    let Some(value) = header(headers, name)? else {
        return Ok(None);
    };
    let digits = !value.is_empty() && value.bytes().all(|one| one.is_ascii_digit());
    let read = value.parse().ok().filter(|_| digits);
    let wrong = || Problem::invalid(format!("The header {name} is not a number."));
    read.map(Some).ok_or_else(wrong)
}

/// Whether a request says that it is of a copy.
pub(crate) fn is_of_a_copy(headers: &HeaderMap) -> bool {
    [BUDGET, FORMAT, REPLACED]
        .iter()
        .any(|name| headers.contains_key(*name))
}

/// What a copy says of itself with a request.
fn says(headers: &HeaderMap) -> Result<CopySays, Problem> {
    Ok(CopySays {
        budget: header(headers, BUDGET)?.map(str::to_owned),
        format: number(headers, FORMAT)?,
        replaced: number(headers, REPLACED)?,
        // Only hello is of one that joins.
        joins: false,
    })
}

/// The same for hello, which refuses none: what cannot be read says nothing, and the others count.
fn says_at_least(headers: &HeaderMap) -> CopySays {
    let number = |name| number(headers, name).ok().flatten();
    CopySays {
        budget: header(headers, BUDGET).ok().flatten().map(str::to_owned),
        format: number(FORMAT),
        replaced: number(REPLACED),
        joins: number(JOINS) == Some(1),
    }
}

/// Refuses a request of a copy that is not for this main server. Only for one of the network, with
/// the token of a device: anywhere else these headers mean nothing.
pub(crate) async fn check(
    network: &Arc<Network>,
    file: &Taken,
    headers: &HeaderMap,
    device: Id,
) -> Result<(), Problem> {
    let says = says(headers)?;
    // After a swap the request has its place already.
    let file = match file.has_a_place() {
        true => file.clone(),
        false => file.clone().at(network.places.take(device)?),
    };
    let network = Arc::clone(network);
    file.run(move |commands| commands.fits(&says, || network.is_replaced()))
        .await
}

/// The version a copy has and its stamp. Nothing for version 0, which every budget begins with.
fn last(version: Option<&str>, stamp: Option<&str>) -> Result<Option<Last>, Problem> {
    let Some(version) = version else {
        return match stamp {
            None => Ok(None),
            Some(_) => Err(Problem::invalid("A stamp is one of a version. Send both.")),
        };
    };
    let version = version
        .parse()
        .map_err(|_| Problem::invalid(format!("{version} is not a version.")))?;
    match stamp {
        _ if version == 0 => Ok(None),
        Some(stamp) => Ok(Some(Last {
            version,
            stamp: stamp.to_owned(),
        })),
        None => Err(Problem::invalid(
            "Send the stamp of the version too: two histories can have the same number.",
        )),
    }
}

/// `GET /v1/copy/hello?version=849&stamp=9d41…`, and `&known=851&known_stamp=77b0…` from a copy whose budget file
/// is older than what it had.
pub(crate) async fn hello(
    Extract(state): Extract<State>,
    Extension(file): Extension<Taken>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Result<Response, Refusal> {
    let query = query.as_deref();
    let known = last(field(query, "known"), field(query, "known_stamp"))?;
    let last = last(field(query, "version"), field(query, "stamp"))?;
    let says = says_at_least(&headers);
    let network = Arc::clone(&state.host.network);
    let hello = file
        .run(move |commands| {
            let had = last.as_ref().into_iter().chain(&known);
            commands.hello(&says, had, || network.is_replaced())
        })
        .await?;
    Ok(json(&hello)?)
}

/// What a request keeps until its file is sent: its place for work, and a sign that the server is of
/// use to somebody.
type Kept = (Option<Arc<Place>>, watch::Receiver<u64>);

/// A file while it is packed.
type Packing = (GzEncoder<fs::File>, Kept, Arc<dyn Around>);

/// The next part of a file. An error ends the connection, so the copy sees that it is not whole.
async fn pack((mut packed, kept, around): Packing) -> io::Result<Option<(Bytes, Packing)>> {
    let read = move || {
        let mut part = vec![0; PART];
        let bytes = packed.read(&mut part)?;
        part.truncate(bytes);
        Ok::<_, io::Error>((part, packed))
    };
    let stopped = || io::Error::other("Kanz stopped in the middle of it.");
    let (part, packed) = kanz_sync::away(&*around, read)
        .await
        .ok_or_else(stopped)??;
    Ok((!part.is_empty()).then(|| (part.into(), (packed, kept, around))))
}

/// `GET /v1/copy/file`
pub(crate) async fn file(Extension(taken): Extension<Taken>) -> Result<Response, Refusal> {
    let made = taken.run(Commands::file_to_send).await?;
    // The budget is let go of before the first byte, so nothing here waits for a slow network. The
    // place is kept until the last one.
    let kept = (taken.place(), taken.events.versions());
    let around = Arc::clone(&taken.around);
    drop(taken);
    let packed = GzEncoder::new(made.file, Compression::default());
    let parts = futures_util::stream::try_unfold((packed, kept, around), pack);
    let head = [
        (CONTENT_TYPE.as_str(), "application/vnd.sqlite3".to_owned()),
        (CONTENT_ENCODING.as_str(), "gzip".to_owned()),
        (VERSION, made.version.to_string()),
    ];
    Ok((head, Body::from_stream(parts)).into_response())
}

/// The log as one copy follows it. It has neither the file nor a place for work while it waits, so
/// it holds up nobody.
struct Follows {
    file: Weak<File>,
    network: Arc<Network>,
    /// The last version that was sent.
    version: u64,
    waiting: VecDeque<Event>,
    /// Nothing comes after what waits.
    is_over: bool,
    /// Another version each time something is saved.
    versions: watch::Receiver<u64>,
    ends: Ends,
}

/// What ends the log. The copy then says hello again.
struct Ends {
    /// Another file takes the place of this one.
    file: watch::Receiver<bool>,
    /// Another machine took the place of this one.
    machine: watch::Receiver<()>,
    server: watch::Receiver<bool>,
}

impl Ends {
    async fn come(&mut self) {
        tokio::select! {
            _ = self.file.wait_for(|ends| *ends) => {}
            _ = self.machine.changed() => {}
            _ = self.server.wait_for(|ends| *ends) => {}
        }
    }
}

fn event(logged: &Logged) -> Result<(u64, Event), Problem> {
    let data = serde_json::to_string(logged)
        .map_err(|error| Problem::new(Code::Internal, error.to_string()))?;
    let event = Event::default().event("change");
    let event = event.id(logged.version.to_string()).data(data);
    Ok((logged.version, event))
}

/// A part of the log as it is sent.
enum Page {
    Next(Vec<(u64, Event)>),
    /// What tells a copy that no more can come before the budget here is repaired.
    Damaged(Event),
}

/// The next of the log after a version. Nothing once the file is closed or could not be read this
/// time: the log ends then, and the copy comes again.
async fn page(file: &Weak<File>, network: &Arc<Network>, after: u64) -> Option<Page> {
    let place = network.place_for_a_log().await?;
    let taken = Taken::of(file.upgrade()?);
    let network = Arc::clone(network);
    let read = move |commands: &Commands| {
        // Goes with the work, which goes on when the copy is gone.
        let _place = place;
        // The owner looks at the log of the machine, and there is nobody else to tell.
        let tell = |version, problem: &Problem| {
            if network.is_news(version) {
                let did = format!("cannot send the history from version {version} on: {problem}");
                let _ = commands.log_network(&did);
            }
        };
        match commands.log_after(after) {
            Ok(LogPart::Next(all)) => all
                .iter()
                .map(event)
                .collect::<Result<_, _>>()
                .map(Page::Next),
            Ok(LogPart::Damaged(problem)) => {
                tell(after + 1, &problem);
                let event = Event::default().event("damaged");
                let data = serde_json::to_string(&problem);
                Ok(Page::Damaged(event.data(data.unwrap_or_default())))
            }
            Err(problem) => {
                tell(after + 1, &problem);
                Err(problem)
            }
        }
    };
    taken.run(read).await.ok()
}

impl Follows {
    async fn next(mut self) -> Option<(Result<Event, Infallible>, Self)> {
        loop {
            if let Some(event) = self.waiting.pop_front() {
                return Some((Ok(event), self));
            }
            if self.is_over {
                return None;
            }
            // Before the file is read, so that what is saved from here on wakes it again.
            self.versions.borrow_and_update();
            let page = tokio::select! {
                biased;
                () = self.ends.come() => return None,
                page = page(&self.file, &self.network, self.version) => page?,
            };
            let page = match page {
                Page::Next(page) => page,
                Page::Damaged(event) => {
                    self.is_over = true;
                    self.waiting.push_back(event);
                    continue;
                }
            };
            if page.is_empty() {
                tokio::select! {
                    biased;
                    () = self.ends.come() => return None,
                    saved = self.versions.changed() => saved.ok()?,
                }
            }
            for (version, event) in page {
                self.version = version;
                self.waiting.push_back(event);
            }
        }
    }
}

/// `GET /v1/copy/log?after=849&stamp=9d41…`, with `known` and `known_stamp` as for hello.
pub(crate) async fn log(
    Extract(state): Extract<State>,
    Extension(taken): Extension<Taken>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Result<Response, Refusal> {
    let name = header(&headers, NAME)?.map(str::to_owned);
    let query = query.as_deref();
    let after = field(query, "after")
        .ok_or_else(|| Problem::invalid("Say after which version, with after and stamp."))?;
    let known = last(field(query, "known"), field(query, "known_stamp"))?;
    let last = last(Some(after), field(query, "stamp"))?;
    let version = last.as_ref().map_or(0, |last| last.version);
    // Before anything is looked at, so that nothing falls between the two.
    let follows = Follows {
        file: taken.which(),
        network: Arc::clone(&state.host.network),
        version,
        waiting: VecDeque::new(),
        is_over: false,
        versions: taken.events.versions(),
        ends: Ends {
            file: taken.events.ends(),
            machine: state.host.network.replaced(),
            server: state.stopped.clone(),
        },
    };
    taken
        .run(move |commands| {
            let had = last.as_ref().into_iter().chain(&known);
            commands.may_follow(had, name.as_deref())
        })
        .await?;
    let events = futures_util::stream::unfold(follows, Follows::next);
    Ok(Sse::new(events)
        .keep_alive(KeepAlive::new().interval(BEAT).text("beat"))
        .into_response())
}

/// What anyone gets who asks for one of these on this computer.
pub(crate) async fn not_here() -> Response {
    let problem = Problem::new(
        Code::Unauthorized,
        "Only another machine of yours asks for this.",
    )
    .next("GET /v1/admin/export has everything in a file, and kanz backups make makes a backup.");
    (StatusCode::FORBIDDEN, Json(problem)).into_response()
}
