//! What a copy asks of a main server: the three routes that are for it alone, and the one of each
//! change. Each request has a connection of its own, to the
//! very address that was checked. Nothing here follows a redirect or knows a proxy, and there is a limit
//! on all that is read and on how long it is waited for.

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http1;
use hyper::header::{ACCEPT_ENCODING, AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE, HOST};
use hyper::{HeaderMap, Request, StatusCode};
use hyper_util::rt::TokioIo;
use kanz_commands::queue::ToSend;
use kanz_commands::{DATA_FORMAT, Hello, TOGETHER, too_large};
use kanz_ops::{Code, OPENED, Problem};
use kanz_store::Last;
use serde_json::{Map, Value};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout, timeout_at};

use crate::address::Address;
use crate::around::Around;
use crate::events::{Events, Heard};

/// A main server that says nothing for this long is silent. It sends a beat every second.
pub(crate) const SILENCE: Duration = Duration::from_secs(3);
/// It makes the file before its first byte.
const MAKING: Duration = Duration::from_secs(30);
/// How long the next part of the file may take.
const NEXT_PART: Duration = Duration::from_secs(10);
/// The most that is read of an answer that is neither the file nor the log.
const SMALL: usize = 64 * 1024;
/// The most that is read of a refusal of a change.
const REFUSAL: usize = 1 << 20;
/// How many bytes of a change get a second more to be sent and to be made. An import can be large, and
/// the way to the main server slow.
const EACH_SECOND: usize = 16 * 1024;
/// The most that is kept of the head of an answer.
const HEAD: usize = 32 * 1024;
/// The largest file that is taken, as it is sent.
const LARGEST: u64 = 1 << 30;

/// Why there is no answer to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// It does not take the token.
    Unauthorized,
    /// Its disk is full.
    Full,
    /// The log or the file is refused, since it is another history or no main server. Hello says what it is.
    Replaced,
    /// Nothing that Kanz would say, or nothing at all.
    Silent,
}

/// What the main server said to a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    /// It has the change, and the log brings it. What it answered is not looked at (R15).
    Saved,
    /// Its version is another one than the change was compared at (R26).
    Stale,
    Refused(Box<Problem>),
    /// Something in it failed. It may do the next time.
    Fault(Box<Problem>),
}

/// What a copy says of itself with each request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Says {
    /// The identity of its budget and the replacement count it knows. Nothing where there is none.
    pub(crate) budget: Option<(String, i64)>,
    /// The name of this machine, for a main server that it follows.
    pub(crate) name: Option<String>,
    /// Whether it is a main server that a person makes a copy of the other one.
    pub(crate) joins: bool,
}

/// A main server, and the token for it.
#[derive(Clone)]
pub(crate) struct Client {
    around: Arc<dyn Around>,
    address: Address,
    token: String,
}

/// The token is in no message.
impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Client({})", self.address)
    }
}

/// Ends the connection with the answer that came by it.
struct Connection(JoinHandle<()>);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Answer {
    head: HeaderMap,
    body: Incoming,
    connection: Connection,
}

/// Waits for something of the network that long.
async fn within<T, E>(
    long: Duration,
    what: impl Future<Output = Result<T, E>>,
) -> Result<T, Trouble> {
    match timeout(long, what).await {
        Ok(Ok(done)) => Ok(done),
        _ => Err(Trouble::Silent),
    }
}

/// The versions that a machine had, for a query: `last` of its budget, and `known`, the last one that it ever had,
/// when that is later (R10). A main server has to know both (R42).
fn query(version: &str, last: Option<&Last>, known: Option<&Last>) -> String {
    let known = known.filter(|known| last.is_none_or(|last| known.version > last.version));
    let all = [
        last.map(|last| named(version, "stamp", last)),
        known.map(|known| named("known", "known_stamp", known)),
    ];
    let all: Vec<_> = all.into_iter().flatten().collect();
    all.join("&")
}

/// A stamp is made of digits and letters, and one that is not is left out: it could be no part of an address.
fn named(version: &str, stamp_is: &str, last: &Last) -> String {
    let fine = |one: u8| one.is_ascii_alphanumeric() || one == b'-';
    let stamp = Some(&last.stamp).filter(|stamp| stamp.bytes().all(fine));
    let stamp = stamp.map_or("", |stamp| stamp);
    format!("{version}={}&{stamp_is}={stamp}", last.version)
}

/// What a refusal is. It counts only in the words of Kanz: anything else on the way could say 401.
fn trouble(status: StatusCode, body: &[u8]) -> Trouble {
    let code = serde_json::from_slice(body).map(|problem: Problem| problem.code);
    match (status, code) {
        (StatusCode::UNAUTHORIZED, Ok(Code::Unauthorized)) => Trouble::Unauthorized,
        (StatusCode::INSUFFICIENT_STORAGE, Ok(Code::DiskFull)) => Trouble::Full,
        (StatusCode::CONFLICT, Ok(Code::Replaced)) => Trouble::Replaced,
        _ => Trouble::Silent,
    }
}

/// What a refusal of a change is (R17). What has to do with the connection, such as another budget or a
/// machine that is busy, is no refusal, and hello says what it is. The change is sent again with its key: a
/// main server whose budget went may have made it.
fn reply(status: StatusCode, body: &[u8]) -> Result<Reply, Trouble> {
    if status == StatusCode::PAYLOAD_TOO_LARGE {
        // Whoever says so says it every time, and it would hold up every other change.
        return Ok(Reply::Refused(Box::new(too_large())));
    }
    let problem: Problem = serde_json::from_slice(body).map_err(|_| Trouble::Silent)?;
    match problem.code {
        Code::Unauthorized | Code::DiskFull => match trouble(status, body) {
            // It is known there, and may not do this.
            Trouble::Silent if status == StatusCode::FORBIDDEN => {
                Ok(Reply::Refused(Box::new(problem)))
            }
            trouble => Err(trouble),
        },
        Code::Busy | Code::NoBudget | Code::Replaced | Code::OtherBudget | Code::OtherFormat => {
            Err(Trouble::Silent)
        }
        // Its own key: the main server has the change, in the words of another version of Kanz.
        Code::KeyReused => Ok(Reply::Saved),
        Code::Stale => Ok(Reply::Stale),
        Code::Internal => Ok(Reply::Fault(Box::new(problem))),
        Code::InvalidInput
        | Code::NotFound
        | Code::Ambiguous
        | Code::Refused
        | Code::NothingToDo
        | Code::Differs
        | Code::NeedsChoice
        | Code::OverLimit
        | Code::NotSetUp => Ok(Reply::Refused(Box::new(problem))),
    }
}

/// The rest of a body that has to be small.
async fn small(mut body: Incoming, most: usize) -> Result<Vec<u8>, Trouble> {
    let mut whole = Vec::new();
    while let Some(frame) = body.frame().await {
        if let Ok(part) = frame.map_err(|_| Trouble::Silent)?.into_data() {
            if whole.len() + part.len() > most {
                return Err(Trouble::Silent);
            }
            whole.extend_from_slice(&part);
        }
    }
    Ok(whole)
}

impl Client {
    pub(crate) fn new(around: Arc<dyn Around>, address: Address, token: String) -> Self {
        Self {
            around,
            address,
            token,
        }
    }

    pub(crate) fn around(&self) -> Arc<dyn Around> {
        Arc::clone(&self.around)
    }

    /// Sends a request and gives the answer once its head is there.
    async fn send(
        &self,
        request: hyper::http::request::Builder,
        body: Vec<u8>,
        says: &Says,
        patience: Duration,
    ) -> Result<(StatusCode, Answer), Trouble> {
        let request = request
            .header(HOST, self.address.host())
            .header(AUTHORIZATION, format!("Bearer {}", self.token))
            .header("kanz-format", DATA_FORMAT);
        let request = match &says.budget {
            Some((budget, replaced)) => request
                .header("kanz-budget", budget)
                .header("kanz-replaced", *replaced),
            None => request,
        };
        let request = match &says.name {
            Some(name) => request.header("kanz-name", name),
            None => request,
        };
        let request = match says.joins {
            true => request.header("kanz-joins", 1),
            false => request,
        };
        let request = request
            .body(Full::new(Bytes::from(body)))
            .map_err(|_| Trouble::Silent)?;
        let stream = within(SILENCE, self.around.connect(&self.address)).await?;
        let made = http1::Builder::new()
            .max_buf_size(HEAD)
            .handshake(TokioIo::new(stream));
        let (mut sender, connection) = within(SILENCE, made).await?;
        let connection = Connection(tokio::spawn(async {
            let _ = connection.await;
        }));
        let (head, body) = within(patience, sender.send_request(request))
            .await?
            .into_parts();
        let answer = Answer {
            head: head.headers,
            body,
            connection,
        };
        Ok((head.status, answer))
    }

    /// Asks one of the routes of a copy. A refusal is read and told.
    async fn ask(&self, path: &str, says: &Says, patience: Duration) -> Result<Answer, Trouble> {
        self.asks(path, says, patience, &mut false).await
    }

    /// The same. `answers` says whether anything was answered, also when it is of no use.
    async fn asks(
        &self,
        path: &str,
        says: &Says,
        patience: Duration,
        answers: &mut bool,
    ) -> Result<Answer, Trouble> {
        let request = Request::get(path).header(ACCEPT_ENCODING, "gzip");
        let (status, answer) = self.send(request, Vec::new(), says, patience).await?;
        *answers = true;
        if status == StatusCode::OK {
            return Ok(answer);
        }
        let body = timeout(SILENCE, small(answer.body, SMALL)).await;
        Err(trouble(status, &body.map_err(|_| Trouble::Silent)??))
    }

    /// Sends a change to the route of its operation.
    pub(crate) async fn change(&self, says: &Says, change: ToSend) -> Result<Reply, Trouble> {
        let ToSend {
            operation,
            body,
            door,
            ..
        } = change;
        let definition = &operation.definition;
        let mut body = match body {
            Value::Object(body) => body,
            _ => Map::new(),
        };
        // What has no place to go is refused like by the main server.
        let path = match definition.filled(&mut body) {
            Ok(path) => path,
            Err(problem) => return Ok(Reply::Refused(Box::new(problem))),
        };
        let body = Value::Object(body).to_string().into_bytes();
        let more = Duration::from_secs((body.len() / EACH_SECOND) as u64);
        let request = Request::builder()
            .method(definition.method.word())
            .uri(path)
            .header(CONTENT_TYPE, "application/json")
            .header("kanz-door", door);
        let (status, answer) = self.send(request, body, says, SILENCE + more).await?;
        if status == StatusCode::OK {
            // Kanz says with each answer which file it is of. Something else on the way does not.
            return match answer.head.contains_key(OPENED) {
                true => Ok(Reply::Saved),
                false => Err(Trouble::Silent),
            };
        }
        let body = timeout(SILENCE, small(answer.body, REFUSAL)).await;
        reply(status, &body.map_err(|_| Trouble::Silent)??)
    }

    /// Who the main server is, and whether its history has the version `last`, and `known`, the last one that this
    /// machine had.
    pub(crate) async fn hello(
        &self,
        says: &Says,
        last: Option<&Last>,
        known: Option<&Last>,
    ) -> Result<Hello, Trouble> {
        self.hello_of_anything(says, last, known).await.0
    }

    /// The same, with whether there was an answer at all: of Kanz or of anything else.
    pub(crate) async fn hello_of_anything(
        &self,
        says: &Says,
        last: Option<&Last>,
        known: Option<&Last>,
    ) -> (Result<Hello, Trouble>, bool) {
        let had = match query("version", last, known) {
            none if none.is_empty() => none,
            had => format!("?{had}"),
        };
        let path = format!("/v1/copy/hello{had}");
        let mut answers = false;
        let hello = self.says_hello(&path, says, &mut answers).await;
        (hello, answers)
    }

    async fn says_hello(
        &self,
        path: &str,
        says: &Says,
        answers: &mut bool,
    ) -> Result<Hello, Trouble> {
        let whole = async {
            let answer = self.asks(path, says, SILENCE, answers).await?;
            let body = small(answer.body, SMALL).await?;
            serde_json::from_slice(&body).map_err(|_| Trouble::Silent)
        };
        // All of it has to be there by then, however slowly it comes.
        timeout(SILENCE, whole).await.map_err(|_| Trouble::Silent)?
    }

    /// Opens the log after the version `last`. `known` is said here too: the main server may have another history
    /// by now, since it said hello.
    pub(crate) async fn log(
        &self,
        says: &Says,
        last: Option<&Last>,
        known: Option<&Last>,
    ) -> Result<Log, Trouble> {
        let had = query("after", last, known);
        let had = match last {
            Some(_) => had,
            None if had.is_empty() => "after=0".to_owned(),
            None => format!("after=0&{had}"),
        };
        let path = format!("/v1/copy/log?{had}");
        let answer = self.ask(&path, says, SILENCE).await?;
        let (read, parts) = mpsc::channel(TOGETHER);
        let unread = Arc::default();
        // It ends with the connection.
        tokio::spawn(read_on(answer.body, read, Arc::clone(&unread)));
        Ok(Log {
            parts,
            unread,
            events: Events::default(),
            is_none: false,
            heard: Instant::now(),
            _connection: answer.connection,
        })
    }

    /// Asks for the whole budget.
    pub(crate) async fn file(&self, says: &Says) -> Result<Parts, Trouble> {
        let answer = self.ask("/v1/copy/file", says, MAKING).await?;
        let is_packed = answer
            .head
            .get(CONTENT_ENCODING)
            .is_some_and(|one| one == "gzip");
        if !is_packed {
            return Err(Trouble::Silent);
        }
        Ok(Parts {
            body: answer.body,
            left: LARGEST,
            _connection: answer.connection,
        })
    }
}

/// Reads what the log says while the budget is written, so that what came meanwhile is there together.
async fn read_on(mut body: Incoming, parts: mpsc::Sender<Bytes>, unread: Arc<AtomicUsize>) {
    while let Some(Ok(frame)) = body.frame().await {
        let part = frame.into_data().unwrap_or_default();
        unread.fetch_add(1, Ordering::Relaxed);
        if parts.send(part).await.is_err() {
            return;
        }
    }
}

/// The log of a main server, open.
pub(crate) struct Log {
    parts: mpsc::Receiver<Bytes>,
    /// How many parts came and were not looked at, with the one that has no room in `parts` yet.
    unread: Arc<AtomicUsize>,
    events: Events,
    /// Whether something came that is no log of Kanz.
    is_none: bool,
    /// When anything came last.
    heard: Instant,
    _connection: Connection,
}

impl Log {
    /// What it said next, with all that is there by then: a change is not held back to see whether more
    /// come. Waiting for it can be given up at any time, and nothing is lost: the silence is counted from
    /// what was heard last.
    pub(crate) async fn next(&mut self) -> Result<Heard, Trouble> {
        if self.is_none {
            return Err(Trouble::Silent);
        }
        let part = timeout_at(self.heard + SILENCE, self.parts.recv()).await;
        self.heard = Instant::now();
        // It ended, as it does when the main server stops.
        let Ok(Some(part)) = part else {
            return Err(Trouble::Silent);
        };
        self.unread.fetch_sub(1, Ordering::Relaxed);
        let mut heard = self.events.read(&part).map_err(|_| Trouble::Silent)?;
        while heard.said.len() < TOGETHER
            && let Ok(part) = self.parts.try_recv()
        {
            self.unread.fetch_sub(1, Ordering::Relaxed);
            match self.events.read(&part) {
                Ok(more) => heard.add(more),
                // What came before it counts.
                Err(_) => {
                    self.is_none = true;
                    break;
                }
            }
        }
        Ok(heard)
    }

    /// Whether it said something that was not read yet.
    pub(crate) fn has_more(&self) -> bool {
        self.unread.load(Ordering::Relaxed) > 0
    }
}

/// The file of a main server as it comes in, packed.
pub(crate) struct Parts {
    body: Incoming,
    /// How much more is read of it.
    left: u64,
    _connection: Connection,
}

impl Parts {
    /// Nothing after the last one. A file that was cut is an error.
    pub(crate) async fn next(&mut self) -> Result<Option<Bytes>, Trouble> {
        loop {
            let frame = within(NEXT_PART, async { self.body.frame().await.transpose() }).await?;
            let Some(frame) = frame else { return Ok(None) };
            let Ok(part) = frame.into_data() else {
                continue;
            };
            self.left = (self.left)
                .checked_sub(part.len() as u64)
                .ok_or(Trouble::Silent)?;
            return Ok(Some(part));
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    const TOKEN: &str = "kanz_device_of_a_test";

    /// Something that gives one answer to whoever comes, and says what it was asked.
    async fn answers(answer: String) -> (Client, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut asked = vec![0; 4096];
            let bytes = stream.read(&mut asked).await.unwrap();
            let _ = stream.write_all(answer.as_bytes()).await;
            asked.truncate(bytes);
            // It stays open until the copy has had enough.
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest).await;
            String::from_utf8(asked).unwrap()
        });
        let address = Address::read(&address).unwrap();
        let client = Client::new(crate::computer(), address, TOKEN.to_owned());
        (client, asked)
    }

    fn answer(status: &str, more: &str, body: &str) -> String {
        let length = body.len();
        format!("HTTP/1.1 {status}\r\ncontent-length: {length}\r\n{more}\r\n{body}")
    }

    fn problem(code: Code) -> String {
        serde_json::to_string(&Problem::new(code, "No.")).unwrap()
    }

    /// A status counts only with a body as Kanz writes it.
    #[tokio::test]
    async fn only_the_words_of_kanz_are_a_refusal() {
        let html = "<html>Sign in to this network</html>".to_owned();
        let long = format!(
            "{{\"code\": \"unauthorized\", \"message\": \"{}\"}}",
            "a".repeat(SMALL)
        );
        for (status, body, expected) in [
            ("401 No", problem(Code::Unauthorized), Trouble::Unauthorized),
            ("507 Full", problem(Code::DiskFull), Trouble::Full),
            ("401 No", html.clone(), Trouble::Silent),
            ("401 No", String::new(), Trouble::Silent),
            ("401 No", problem(Code::DiskFull), Trouble::Silent),
            ("401 No", long, Trouble::Silent),
            ("507 Full", html.clone(), Trouble::Silent),
            ("409 No", problem(Code::Replaced), Trouble::Replaced),
            ("409 No", problem(Code::OtherBudget), Trouble::Silent),
            ("503 No", problem(Code::Replaced), Trouble::Silent),
            ("503 No", problem(Code::Busy), Trouble::Silent),
            ("500 No", problem(Code::Internal), Trouble::Silent),
            ("200 OK", html, Trouble::Silent),
        ] {
            let (client, asked) = answers(answer(status, "", &body)).await;
            let said = client.hello(&Says::default(), None, None).await;
            assert_eq!(said, Err(expected), "{status} {body:.60}");
            drop(asked);
        }
    }

    fn change() -> ToSend {
        ToSend {
            operation: kanz_commands::operation("edit_transaction").unwrap(),
            body: serde_json::json!({"transaction": 7, "amount": 48, "idempotency_key": "m/one"}),
            key: "m/one".to_owned(),
            door: "mcp".to_owned(),
            based_on: 849,
        }
    }

    /// R17: what is said to a change is a refusal only when the change was looked at.
    #[tokio::test]
    async fn each_answer_to_a_change_has_its_meaning() {
        let refused = |code| Ok(Reply::Refused(Box::new(Problem::new(code, "No."))));
        let fault = Reply::Fault(Box::new(Problem::new(Code::Internal, "No.")));
        for (status, code, expected) in [
            ("409 No", Code::KeyReused, Ok(Reply::Saved)),
            ("409 No", Code::Stale, Ok(Reply::Stale)),
            ("409 No", Code::NothingToDo, refused(Code::NothingToDo)),
            ("409 No", Code::Refused, refused(Code::Refused)),
            ("404 No", Code::NotFound, refused(Code::NotFound)),
            ("400 No", Code::InvalidInput, refused(Code::InvalidInput)),
            ("403 No", Code::Unauthorized, refused(Code::Unauthorized)),
            ("500 No", Code::Internal, Ok(fault)),
            ("401 No", Code::Unauthorized, Err(Trouble::Unauthorized)),
            ("507 Full", Code::DiskFull, Err(Trouble::Full)),
            // Nothing was done with it, and hello says why.
            ("503 No", Code::Busy, Err(Trouble::Silent)),
            ("503 No", Code::NoBudget, Err(Trouble::Silent)),
            ("409 No", Code::Replaced, Err(Trouble::Silent)),
            ("409 No", Code::OtherBudget, Err(Trouble::Silent)),
            ("409 No", Code::OtherFormat, Err(Trouble::Silent)),
        ] {
            let (client, _asked) = answers(answer(status, "", &problem(code))).await;
            let said = client.change(&Says::default(), change()).await;
            assert_eq!(said, expected, "{status} {code:?}");
        }
        // Also in the words of something else on the way.
        let (client, _asked) = answers(answer("413 No", "", "length limit exceeded")).await;
        let said = client.change(&Says::default(), change()).await;
        assert_eq!(said, Ok(Reply::Refused(Box::new(too_large()))));
        // Something on the way says yes to everything.
        let opened = "kanz-opened: h-1\r\n";
        for (more, body, expected) in [
            (opened, "{}", Ok(Reply::Saved)),
            ("", "{}", Err(Trouble::Silent)),
            (
                "",
                "<html>Sign in to this network</html>",
                Err(Trouble::Silent),
            ),
        ] {
            let (client, _asked) = answers(answer("200 OK", more, body)).await;
            let said = client.change(&Says::default(), change()).await;
            assert_eq!(said, expected, "{more} {body}");
        }
    }

    #[tokio::test]
    async fn a_change_goes_to_the_route_of_its_operation() {
        let (client, asked) = answers(answer("200 OK", "", "")).await;
        let _ = client.change(&Says::default(), change()).await;
        let asked = asked.await.unwrap();
        assert!(
            asked.starts_with("PATCH /v1/transactions/7 HTTP/1.1\r\n"),
            "{asked}"
        );
        assert!(asked.contains("\r\nkanz-door: mcp\r\n"), "{asked}");
        let body = asked.split_once("\r\n\r\n").unwrap().1;
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"amount": 48, "idempotency_key": "m/one"})
        );
    }

    /// The token goes to the address that was checked and to no other.
    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let to = format!(
            "location: http://{}/v1/copy/hello\r\n",
            elsewhere.local_addr().unwrap()
        );
        for status in ["301 There", "302 There", "307 There", "308 There"] {
            let (client, _asked) = answers(answer(status, &to, "")).await;
            let said = client.hello(&Says::default(), None, None).await;
            assert_eq!(said, Err(Trouble::Silent), "{status}");
        }
        let came = timeout(Duration::from_millis(200), elsewhere.accept()).await;
        assert!(came.is_err(), "it went there");
    }

    #[tokio::test]
    async fn a_request_says_who_asks() {
        let last = Last {
            version: 849,
            stamp: "9d41".into(),
        };
        let says = Says {
            budget: Some(("b7f0c3".into(), 2)),
            name: Some("c41d".into()),
            joins: false,
        };
        let (client, asked) = answers(answer("200 OK", "", "")).await;
        assert!(!format!("{client:?}").contains(TOKEN));
        let had = |version| Last {
            version,
            stamp: "77b0".into(),
        };
        for (known, says_too) in [
            (had(851), "&known=851&known_stamp=77b0"),
            (had(848), ""),
            (last.clone(), ""),
        ] {
            let (client, asked) = answers(answer("200 OK", "", "")).await;
            let _ = client.log(&says, Some(&last), Some(&known)).await;
            let line = format!("GET /v1/copy/log?after=849&stamp=9d41{says_too} HTTP/1.1\r\n");
            assert!(asked.await.unwrap().starts_with(&line), "{line}");
            let (client, asked) = answers(answer("200 OK", "", "")).await;
            let _ = client.hello(&says, Some(&last), Some(&known)).await;
            let line = format!("GET /v1/copy/hello?version=849&stamp=9d41{says_too} HTTP/1.1\r\n");
            assert!(asked.await.unwrap().starts_with(&line), "{line}");
        }
        let _ = client.hello(&says, Some(&last), None).await;
        let asked = asked.await.unwrap();
        assert!(asked.starts_with("GET /v1/copy/hello?version=849&stamp=9d41 HTTP/1.1\r\n"));
        let authorization = format!("authorization: Bearer {TOKEN}");
        for line in [
            "kanz-budget: b7f0c3",
            "kanz-name: c41d",
            "kanz-replaced: 2",
            &format!("kanz-format: {DATA_FORMAT}"),
            &authorization,
        ] {
            assert!(
                asked.lines().any(|one| one == line),
                "{line} is not in {asked}"
            );
        }

        // A machine without a budget says the format alone.
        let (client, asked) = answers(answer("200 OK", "", "")).await;
        let _ = client.hello(&Says::default(), None, None).await;
        let asked = asked.await.unwrap();
        assert!(asked.starts_with("GET /v1/copy/hello HTTP/1.1\r\n"));
        assert!(!asked.contains("kanz-budget") && !asked.contains("kanz-replaced"));
    }

    /// The stamp is one that came from another machine.
    #[test]
    fn no_stamp_gets_out_of_its_place() {
        let last = Last {
            version: 1,
            stamp: "a&after=9 HTTP/1.1\r\nx: y".into(),
        };
        assert_eq!(query("version", Some(&last), None), "version=1&stamp=");
    }

    #[tokio::test]
    async fn one_that_answers_slowly_is_silent() {
        let begun = std::time::Instant::now();
        let (client, _asked) =
            answers("HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\n{".into()).await;
        let said = client.hello(&Says::default(), None, None).await;
        assert_eq!(said, Err(Trouble::Silent));
        let took = begun.elapsed();
        assert!(took >= SILENCE && took < SILENCE * 2, "{took:?}");
    }

    /// Each part of the log in a chunk of its own, as a main server sends them.
    async fn log_of(parts: impl Iterator<Item = &str>) -> (Log, JoinHandle<String>) {
        let chunks: String = parts
            .map(|part| format!("{:x}\r\n{part}\r\n", part.len()))
            .collect();
        let head = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";
        let (client, asked) = answers(format!("{head}{chunks}")).await;
        let log = client.log(&Says::default(), None, None).await.unwrap();
        // All of it comes while the copy does something else.
        tokio::time::sleep(Duration::from_millis(200)).await;
        (log, asked)
    }

    /// R10: what came while the budget was written is there together, up to what is written together.
    #[tokio::test]
    async fn a_log_says_all_that_is_there_by_then() {
        const ONE: &str = "event: damaged\ndata: {}\n\n";
        let many = TOGETHER + 9;
        let (mut log, _asked) = log_of(std::iter::repeat_n(ONE, many)).await;
        assert!(log.has_more());
        assert_eq!(log.next().await.unwrap().said.len(), TOGETHER);
        assert!(log.has_more());
        assert_eq!(log.next().await.unwrap().said.len(), 9);
        assert!(!log.has_more());
        let more = timeout(Duration::from_millis(100), log.next()).await;
        assert!(more.is_err(), "it waits for what comes next");

        // The half of one counts for nothing, and the rest of it may be in the next part.
        let (first, second) = ONE.split_at(9);
        let (mut log, _asked) = log_of([ONE, first, second, first].into_iter()).await;
        let heard = log.next().await.unwrap();
        assert_eq!((heard.said.len(), heard.is_whole), (2, true));
    }

    /// Something on the way breaks into it. What came before that is not lost.
    #[tokio::test]
    async fn what_is_no_log_ends_it_after_what_came_before() {
        const ONE: &str = "event: damaged\ndata: {}\n\n";
        let html = "<html>Sign in to this network</html>\n";
        let (mut log, _asked) = log_of([ONE, ONE, html, ONE].into_iter()).await;
        assert_eq!(log.next().await.unwrap().said.len(), 2);
        for _ in 0..2 {
            assert_eq!(log.next().await.err(), Some(Trouble::Silent));
        }
    }

    /// Whoever waits for the log does other things meanwhile, and begins to wait again.
    #[tokio::test]
    async fn a_log_is_silent_after_three_seconds_however_it_is_waited_for() {
        let head = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";
        let (client, _asked) = answers(format!("{head}7\r\n: beat\n\r\n")).await;
        let mut log = client.log(&Says::default(), None, None).await.unwrap();
        let beat = log.next().await.unwrap();
        assert!(beat.is_whole && beat.said.is_empty());
        let begun = std::time::Instant::now();
        let mut said = None;
        while said.is_none() {
            said = timeout(Duration::from_millis(700), log.next()).await.ok();
        }
        assert_eq!(said.unwrap().err(), Some(Trouble::Silent));
        let took = begun.elapsed();
        assert!(took < SILENCE + Duration::from_secs(1), "{took:?}");
    }
}
