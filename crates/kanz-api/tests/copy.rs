//! What another machine of the owner's asks for its copy of the budget: hello, the whole file and the
//! log, and the headers it sends with everything. The rules are those of `docs/architecture/sync.md`.
//! Every listener here is at 127.0.0.1.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::over::SetsAtTheEnd;
use common::{Server, TOKEN, device, request};
use flate2::read::GzDecoder;
use jiff::tz::TimeZone;
use kanz_commands::admin::admin;
use kanz_commands::{
    Caller, Clock, Commands, DATA_FORMAT, Hello, Limits, LogPart, Who, restore, sample,
};
use kanz_core::Id;
use kanz_store::{FILE_VERSION, Logged, Store, open_reader, sending_file, whole_after};
use rusqlite::Connection;
use serde_json::{Value, json};

const SECOND: Duration = Duration::from_secs(1);
const OF_0_2_0: &str = include_str!("../../kanz-store/tests/files/budget-0.2.0.sql");

type Headers<'a> = &'a [(&'a str, &'a str)];
type Answer = ureq::http::Response<ureq::Body>;

/// Another machine, with the token of a device.
struct Copy {
    network: SocketAddr,
    id: Id,
    token: String,
    agent: ureq::Agent,
}

impl Copy {
    fn of(server: &Server, network: SocketAddr) -> Self {
        let (id, token) = device(&server.commands, "Laptop");
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_idle_connections(0);
        Self {
            network,
            id,
            token,
            agent: config.build().into(),
        }
    }

    fn send(&self, method: &str, path: &str, headers: Headers<'_>, body: &Value) -> Answer {
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("http://{}{path}", self.network))
            .header("authorization", format!("Bearer {}", self.token))
            .header("accept-encoding", "gzip");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        self.agent.run(request.body(body).unwrap()).unwrap()
    }

    fn get(&self, path: &str, headers: Headers<'_>) -> Answer {
        self.send("GET", path, headers, &Value::Null)
    }

    /// The status and the code of a refusal, or nothing for the code.
    fn told(&self, path: &str, headers: Headers<'_>) -> (u16, String) {
        told(self.get(path, headers))
    }

    fn hello_with(&self, query: &str, headers: Headers<'_>) -> Hello {
        let answer = self.get(&format!("/v1/copy/hello{query}"), headers);
        assert_eq!(answer.status(), 200);
        serde_json::from_reader(answer.into_body().into_reader()).unwrap()
    }

    fn hello(&self) -> Hello {
        self.hello_with("", &[])
    }

    /// Follows the log from what a copy has.
    fn follow(&self, version: u64, stamp: &str) -> Follows {
        let path = format!("/v1/copy/log?after={version}&stamp={stamp}");
        let answer = self.get(&path, &[]);
        assert_eq!(answer.status(), 200);
        assert_eq!(answer.headers()["content-type"], "text/event-stream");
        Follows::from(answer)
    }

    /// Downloads the file to a place. The version it is said to be at.
    fn download(&self, to: &Path) -> u64 {
        let answer = self.get("/v1/copy/file", &[]);
        assert_eq!(answer.status(), 200);
        let head = |name: &str| answer.headers()[name].to_str().unwrap().to_owned();
        assert_eq!(head("content-type"), "application/vnd.sqlite3");
        assert_eq!(head("content-encoding"), "gzip");
        let version = head("kanz-version").parse().unwrap();
        std::fs::write(to, unpacked(answer)).unwrap();
        version
    }
}

fn unpacked(answer: Answer) -> Vec<u8> {
    let mut content = Vec::new();
    let mut unpacked = GzDecoder::new(answer.into_body().into_reader());
    unpacked.read_to_end(&mut content).unwrap();
    content
}

/// The file it says it is of.
fn opened(answer: &Answer) -> Option<String> {
    let named = answer.headers().get("kanz-opened")?;
    Some(named.to_str().unwrap().to_owned())
}

fn told(answer: Answer) -> (u16, String) {
    let status = answer.status().as_u16();
    if status == 200 {
        return (status, String::new());
    }
    let refusal: Value = serde_json::from_reader(answer.into_body().into_reader()).unwrap();
    (status, refusal["code"].as_str().unwrap().to_owned())
}

/// The log as it comes.
struct Follows {
    lines: BufReader<Box<dyn Read + Send>>,
    /// How many beats came.
    beats: u32,
    /// All that was said.
    said: String,
}

impl From<Answer> for Follows {
    fn from(answer: Answer) -> Self {
        Self {
            lines: BufReader::new(Box::new(answer.into_body().into_reader())),
            beats: 0,
            said: String::new(),
        }
    }
}

impl Follows {
    /// The next line. Nothing once it has ended, however it did.
    fn line(&mut self) -> Option<String> {
        let mut line = String::new();
        let read = self.lines.read_line(&mut line).unwrap_or(0);
        self.said.push_str(&line);
        (read > 0).then_some(line)
    }

    /// Reads until a version came.
    fn until(&mut self, version: u64) -> Vec<Logged> {
        let mut all = Vec::new();
        while all.last().is_none_or(|one: &Logged| one.version < version) {
            all.push(self.next().expect("the log ends before"));
        }
        all
    }

    fn beats(&mut self, more: u32) {
        let enough = self.beats + more;
        while self.beats < enough {
            let line = self.line().expect("the log ends");
            assert!(!line.starts_with("data"), "{line}");
            self.beats += u32::from(line == ": beat\n");
        }
    }

    /// Reads until a version came. Not whether it did, once it is `over`: a beat comes every second, so
    /// that is seen while nothing else comes.
    fn comes_to(&mut self, version: u64, over: impl Fn() -> bool) -> bool {
        let id = format!("id: {version}\n");
        while !over() {
            if self.line().expect("the log ends before") == id {
                return true;
            }
        }
        false
    }

    /// How long it takes until it has ended.
    fn ends_in(mut self) -> Duration {
        let start = Instant::now();
        while self.line().is_some() {
            assert!(start.elapsed() < SECOND * 10, "it goes on");
        }
        start.elapsed()
    }
}

impl Iterator for Follows {
    type Item = Logged;

    fn next(&mut self) -> Option<Logged> {
        let mut id = None;
        loop {
            let line = self.line()?;
            match line.trim_end().split_once(": ") {
                Some(("event", name)) => assert_eq!(name, "change"),
                Some(("id", number)) => id = number.parse().ok(),
                Some(("data", data)) => {
                    let logged: Logged = serde_json::from_str(data).unwrap();
                    assert_eq!(id, Some(logged.version));
                    return Some(logged);
                }
                Some(("", "beat")) => self.beats += 1,
                _ => assert_eq!(line, "\n"),
            }
        }
    }
}

fn clock() -> Clock {
    let clock = Clock::fixed(TimeZone::UTC, 0);
    clock.set("2026-12-15".parse().unwrap(), 9, 0);
    clock
}

fn open(path: &Path) -> Arc<Commands> {
    Arc::new(Commands::open(path, clock(), Limits::default()).unwrap())
}

fn assign(reason: &str) -> Value {
    json!({"category": "Fuel", "add": 1, "reason": reason})
}

fn write(server: &Server, reason: &str) -> u64 {
    let answer = server.send("POST", "/v1/assign", &assign(reason));
    answer["version"].as_u64().unwrap()
}

/// The last version of a budget and its stamp.
fn last(commands: &Commands) -> (u64, String) {
    let store = commands.store();
    let sql = "SELECT version, stamp FROM applications ORDER BY version DESC LIMIT 1";
    let get = |row: &rusqlite::Row<'_>| Ok((row.get::<_, i64>(0)?, row.get(1)?));
    let (version, stamp) = store.connection().query_row(sql, [], get).unwrap();
    (version.try_into().unwrap(), stamp)
}

fn seen(server: &Server) -> i64 {
    server.commands.machine().standing().unwrap().seen
}

/// Everything in a budget file, as text.
fn whole(path: &Path) -> Vec<String> {
    let sql = open_reader(path).unwrap();
    let mut all = Vec::new();
    let names = "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name";
    let mut names = sql.prepare(names).unwrap();
    for name in names.query_map([], |row| row.get::<_, String>(0)).unwrap() {
        let name = name.unwrap();
        let mut select = sql.prepare(&format!("SELECT * FROM {name}")).unwrap();
        let columns = select.column_names().len();
        let rows = select.query_map([], |row| {
            let values = (0..columns).map(|at| row.get::<_, rusqlite::types::Value>(at));
            Ok(format!(
                "{name} {:?}",
                values.collect::<Result<Vec<_>, _>>()?
            ))
        });
        all.extend(rows.unwrap().map(Result::unwrap));
    }
    all.sort();
    all
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is() {
        assert!(start.elapsed() < SECOND * 20, "{what}");
        thread::sleep(SECOND / 100);
    }
}

fn with_the_network() -> (Server, Copy) {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let copy = Copy::of(&server, network);
    (server, copy)
}

#[test]
fn hello_says_who_this_is() {
    let (server, copy) = with_the_network();
    let (version, stamp) = last(&server.commands);
    let standing = server.commands.machine().standing().unwrap();
    let hello = copy.hello();
    let expected = Hello {
        budget: server.commands.store().identity().to_owned(),
        name: standing.name,
        replaced: 0,
        heard: Some(0),
        current: true,
        known: true,
        version,
        format: DATA_FORMAT,
        file: FILE_VERSION,
        kanz: env!("CARGO_PKG_VERSION").to_owned(),
        at: server.commands.clock().now().at,
        today: server.commands.clock().now().today,
    };
    assert_eq!(hello, expected);

    let known = |query: &str| copy.hello_with(query, &[]).known;
    assert!(known(&format!("?version={version}&stamp={stamp}")));
    assert!(known("?version=0"));
    assert!(!known(&format!("?version={version}&stamp=another")));
    assert!(!known(&format!("?version={}&stamp={stamp}", version - 1)));
    assert!(!known(&format!("?version={}&stamp={stamp}", version + 1)));
    // Of one whose budget file is older than what it had, both count.
    let early = server.commands.log_after(1).unwrap();
    let LogPart::Next(early) = early else {
        panic!("{early:?}")
    };
    let early = &early[0];
    let had = |stamp_there: &str, known_stamp: &str| {
        let version_there = early.version;
        known(&format!(
            "?version={version_there}&stamp={stamp_there}&known={version}&known_stamp={known_stamp}"
        ))
    };
    assert!(had(&early.stamp, &stamp));
    assert!(!had(&early.stamp, "another"));
    assert!(!had("another", &stamp));
    for odd in [
        "?version=5",
        "?stamp=x",
        "?version=x&stamp=x",
        "?version=-1&stamp=x",
    ] {
        let told = copy.told(&format!("/v1/copy/hello{odd}"), &[]);
        assert_eq!(told, (400, "invalid_input".to_owned()), "{odd}");
    }
    // Later the first one is known still.
    write(&server, "Later");
    let hello = copy.hello_with(&format!("?version={version}&stamp={stamp}"), &[]);
    assert_eq!((hello.version, hello.known), (version + 1, true));
}

/// A copy that has the file and goes on with the log, while the main server is written to.
#[test]
fn the_file_and_the_log_make_the_same_budget_whatever_is_written_meanwhile() {
    let (server, copy) = with_the_network();
    let app = server.commands.connect("Sheet", "token").unwrap().token;
    let over = AtomicBool::new(false);
    let mine = tempfile::tempdir().unwrap();
    let path = mine.path().join("kanz.db");
    thread::scope(|scope| {
        let writers: Vec<_> = [TOKEN, &app]
            .into_iter()
            .map(|token| {
                let (server, over) = (&server, &over);
                scope.spawn(move || {
                    let mut written = 0;
                    while !over.load(Ordering::Relaxed) && written < 100 {
                        let body = assign(&format!("Written {written}"));
                        let (status, answer) = server.ask(token, "POST", "/v1/assign", &body);
                        assert_eq!(status, 200, "{answer}");
                        if written % 3 == 0 {
                            let change = json!({"change": answer["change"]});
                            // The other one may have built on it.
                            server.ask(token, "POST", "/v1/undo", &change);
                        }
                        written += 1;
                    }
                    written
                })
            })
            .collect();
        until("something is written", || {
            server.commands.budget().version > last_of_the_sample(&server) + 3
        });
        let version = copy.download(&path);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.budget().version, version, "the header says it");
        let stamp = stamp_of(&store);
        let mut log = copy.follow(version, &stamp);
        // Each once and in order, or it would be refused.
        for one in log.by_ref().take(40) {
            store.accept(&one).unwrap();
        }
        // It comes back after a time away.
        drop(log);
        let (version, stamp) = (store.budget().version, stamp_of(&store));
        assert!(
            copy.hello_with(&format!("?version={version}&stamp={stamp}"), &[])
                .known
        );
        let mut log = copy.follow(version, &stamp);
        store.accept(&log.next().unwrap()).unwrap();
        over.store(true, Ordering::Relaxed);
        for writer in writers {
            assert!(writer.join().unwrap() > 0);
        }
        let end = write(&server, "The last one");
        while store.budget().version < end {
            store.accept(&log.next().unwrap()).unwrap();
        }
        assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    });
    let again = mine.path().join("again.db");
    copy.download(&again);
    assert_eq!(whole(&path), whole(&again));
    let sql = open_reader(&again).unwrap();
    let asked = "SELECT count(*) FROM applications WHERE connection_id IS NOT NULL";
    let asked: i64 = sql.query_row(asked, [], |row| row.get(0)).unwrap();
    assert_eq!(asked, 0);
    let of_app: i64 = (server.commands.store().connection())
        .query_row(
            "SELECT count(*) FROM applications WHERE connection_id IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(of_app > 0, "the app wrote something");
}

fn stamp_of(store: &Store) -> String {
    let sql = "SELECT stamp FROM applications ORDER BY version DESC LIMIT 1";
    store
        .connection()
        .query_row(sql, [], |row| row.get(0))
        .unwrap()
}

fn last_of_the_sample(server: &Server) -> u64 {
    static LAST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *LAST.get_or_init(|| server.commands.budget().version)
}

/// R11, over the network: more changes than an event stream keeps, from the first one on.
#[test]
fn the_log_alone_makes_the_budget_that_was_sent() {
    let (server, copy) = with_the_network();
    let end = server.commands.budget().version;
    assert!(end > 500, "{end}");
    let mine = tempfile::tempdir().unwrap();
    let (sent, built) = (mine.path().join("sent.db"), mine.path().join("built.db"));
    assert_eq!(copy.download(&sent), end);

    drop(Store::open(&built).unwrap());
    let sql = Connection::open(&built).unwrap();
    let hello = copy.hello();
    sql.execute("UPDATE budget SET identity = ?1", [&hello.budget])
        .unwrap();
    drop(sql);
    let mut store = Store::open(&built).unwrap();
    let answer = copy.get("/v1/copy/log?after=0", &[]);
    assert_eq!(answer.status(), 200);
    for one in Follows::from(answer).until(end) {
        store.accept(&one).unwrap();
    }
    drop(store);
    assert_eq!(whole(&sent), whole(&built));
}

#[test]
fn the_log_is_refused_to_another_history_and_beats_when_nothing_comes() {
    let (server, copy) = with_the_network();
    let (version, stamp) = last(&server.commands);
    let ask = |query: String| copy.told(&format!("/v1/copy/log{query}"), &[]);
    for odd in ["", "?stamp=x", "?after=5", "?after=x&stamp=x"] {
        assert_eq!(
            ask(odd.to_owned()),
            (400, "invalid_input".to_owned()),
            "{odd}"
        );
    }
    for (version, stamp) in [(version, "another"), (version + 1, &*stamp), (1, &*stamp)] {
        let told = ask(format!("?after={version}&stamp={stamp}"));
        assert_eq!(told, (409, "replaced".to_owned()), "{version} {stamp}");
    }
    // R10: the budget file of a copy can be older than what it had. That has to be in the history here too.
    let [first, second] = [1, 2].map(|version| {
        let sql = open_reader(server.commands.path()).unwrap();
        let says = "SELECT stamp FROM applications WHERE version = ?1";
        sql.query_row(says, [version], |row| row.get::<_, String>(0))
            .unwrap()
    });
    let known = |stamp: &str| {
        let asks = format!("?after=1&stamp={first}&known=2&known_stamp={stamp}");
        copy.get(&format!("/v1/copy/log{asks}"), &[])
            .status()
            .as_u16()
    };
    assert_eq!((known(&second), known("another")), (200, 409));
    assert_eq!(ask(format!("?after=1&stamp={first}&known=2")).0, 400);
    let mut log = copy.follow(version, &stamp);
    let start = Instant::now();
    log.beats(3);
    let took = start.elapsed();
    assert!((SECOND * 2..SECOND * 5).contains(&took), "{took:?}");
    write(&server, "After a beat");
    let one = log.next().unwrap();
    assert_eq!(one.version, version + 1);
    assert_eq!(one.change.reason.as_deref(), Some("After a beat"));
}

/// Every pair of headers that says something, and in which order they are looked at.
#[test]
fn a_copy_that_does_not_fit_is_refused_before_anything_is_read() {
    let (server, copy) = with_the_network();
    let budget = server.commands.store().identity().to_owned();
    let (b, f, r) = ("kanz-budget", "kanz-format", "kanz-replaced");
    let format = DATA_FORMAT.to_string();
    let format = format.as_str();
    let budget = budget.as_str();
    let cases: &[(Headers<'_>, u16, &str)] = &[
        (&[], 200, ""),
        (&[(b, budget), (f, format), (r, "0")], 200, ""),
        (&[(f, format)], 200, ""),
        (&[(b, budget)], 200, ""),
        (
            &[(b, "another"), (f, "9"), (r, "5000")],
            409,
            "other_budget",
        ),
        (&[(b, ""), (f, format), (r, "0")], 409, "other_budget"),
        (&[(b, budget), (f, "9"), (r, "5000")], 409, "other_format"),
        (&[(b, budget), (f, "0"), (r, "0")], 409, "other_format"),
        (&[(f, "9")], 409, "other_format"),
        (
            &[(b, budget), (f, format), (r, "1001")],
            400,
            "invalid_input",
        ),
        (
            &[(b, budget), (r, "9223372036854775807")],
            400,
            "invalid_input",
        ),
        (
            &[(b, budget), (r, "99999999999999999999")],
            400,
            "invalid_input",
        ),
        (&[(b, budget), (r, "-1")], 400, "invalid_input"),
        (&[(b, budget), (r, "+0")], 400, "invalid_input"),
        (&[(b, budget), (r, "")], 400, "invalid_input"),
        (&[(f, "one")], 400, "invalid_input"),
        (&[(r, "0")], 400, "invalid_input"),
        // Two of one could be read as either.
        (&[(b, budget), (b, "another")], 400, "invalid_input"),
        (&[(b, budget), (r, "0"), (r, "1")], 400, "invalid_input"),
    ];
    let version = server.commands.budget().version;
    let named = Some(server.snapshot().1);
    for (headers, status, code) in cases {
        let expected = (*status, (*code).to_owned());
        assert_eq!(copy.told("/v1/overview", headers), expected, "{headers:?}");
        if *status != 200 {
            assert_eq!(
                copy.told("/v1/copy/log?after=0", headers),
                expected,
                "{headers:?}"
            );
            assert_eq!(copy.told("/v1/copy/file", headers), expected, "{headers:?}");
            // Its body cannot be read, and that is not what it is told.
            let write = copy.send("POST", "/v1/assign", headers, &json!([1]));
            assert_eq!(told(write), expected, "{headers:?}");
            let write = copy.send("POST", "/v1/assign", headers, &assign("No"));
            assert_eq!(told(write), expected, "{headers:?}");
        }
        // Every one of them says which file it is of (R49).
        for path in ["/v1/overview", "/v1/copy/file", "/v1/copy/hello"] {
            assert_eq!(opened(&copy.get(path, headers)), named, "{headers:?}");
        }
        // A copy finds out here what is wrong.
        let hello = copy.hello_with("", headers);
        assert_eq!((hello.current, hello.replaced), (true, 0), "{headers:?}");
        assert_eq!(seen(&server), 0, "{headers:?}");
    }
    assert_eq!(server.commands.budget().version, version);
    let fits: Headers<'_> = &[(b, budget), (f, format), (r, "0")];
    let write = copy.send("POST", "/v1/assign", fits, &assign("Yes"));
    assert_eq!(write.status(), 200);
    assert_eq!(server.commands.budget().version, version + 1);
}

/// R41. The count of a main server that took the place of this one comes with any request of a
/// device, and with nothing else.
#[test]
fn only_a_device_of_this_budget_says_that_the_main_server_was_replaced() {
    let (server, copy) = with_the_network();
    let budget = server.commands.store().identity().to_owned();
    let script = server.commands.connect("Script", "token").unwrap().token;
    let assistant = server.commands.connect("Assistant", "mcp").unwrap().token;
    let ask_here = |token: &str, path: &str, count: &str| {
        let sent = request("GET", path, Some(&format!("Bearer {token}")), "").replacen(
            "\r\n",
            &format!("\r\nkanz-budget: {budget}\r\nkanz-format: 9\r\nkanz-replaced: {count}\r\n"),
            1,
        );
        let stream = server.connect(Ipv4Addr::LOCALHOST, server.here());
        common::last_answer(stream, &sent).0
    };
    let before = server.commands.machine().standing().unwrap();
    // On this computer they are left out, as if nobody had sent them.
    for token in [TOKEN, &script, &assistant] {
        assert_eq!(ask_here(token, "/v1/overview", "1"), 200);
        assert_eq!(ask_here(token, "/v1/overview", "x"), 200);
        for path in ["/v1/copy/hello", "/v1/copy/file", "/v1/copy/log?after=0"] {
            assert_eq!(ask_here(token, path, "1"), 403, "{path}");
        }
    }
    assert_eq!(ask_here(&copy.token, "/v1/overview", "1"), 401);
    // Somebody on the network without the token of a device.
    for token in [TOKEN, &script, "x"] {
        let stranger = Copy {
            token: token.to_owned(),
            agent: copy.agent.clone(),
            ..copy
        };
        let headers = [("kanz-budget", &*budget), ("kanz-replaced", "1")];
        for path in ["/v1/overview", "/v1/copy/hello"] {
            let answer = stranger.get(path, &headers);
            // R49: it would say that a budget is there.
            assert_eq!((answer.status().as_u16(), opened(&answer)), (401, None));
        }
    }
    // Of another budget, of none, and one that cannot be.
    for headers in [
        &[("kanz-budget", "another"), ("kanz-replaced", "1")] as Headers<'_>,
        &[("kanz-replaced", "1")],
        &[("kanz-budget", &budget), ("kanz-replaced", "1001")],
    ] {
        copy.told("/v1/overview", headers);
        assert!(copy.hello_with("", headers).current);
    }
    assert_eq!(server.commands.machine().standing().unwrap(), before);

    // The count itself, by any route.
    let (version, stamp) = last(&server.commands);
    let log = copy.follow(version, &stamp);
    let headers = |count| [("kanz-budget", &*budget), ("kanz-replaced", count)];
    let replaced = (409, "replaced".to_owned());
    assert_eq!(copy.told("/v1/overview", &headers("3")), replaced);
    assert_eq!(seen(&server), 3);
    assert!(log.ends_in() < SECOND, "the log of another copy ends");
    assert_eq!(copy.told("/v1/overview", &headers("2")), replaced);
    assert_eq!(copy.told("/v1/overview", &headers("0")), replaced);
    assert_eq!(seen(&server), 3, "it never goes down");
    let hello = copy.hello_with("", &headers("1000"));
    assert_eq!((hello.current, hello.replaced), (false, 0));
    assert_eq!(seen(&server), 1000);
    // It gives no copy any more, whatever the headers say.
    assert_eq!(copy.told("/v1/copy/file", &[]), replaced);
    assert_eq!(copy.told("/v1/copy/log?after=0", &[]), replaced);
    // An ordinary client of the network goes on.
    assert_eq!(copy.told("/v1/overview", &[]), (200, String::new()));

    // Once it is the main server again, a log goes on as before.
    let queue = Connection::open(server.commands.path().with_file_name("queue.db")).unwrap();
    queue
        .execute("UPDATE machine SET replaced = 1000", [])
        .unwrap();
    assert!(copy.hello().current);
    let mut log = copy.follow(version, &stamp);
    log.beats(2);
}

/// One header that cannot be read takes nothing from the others: hello is how a machine that was
/// replaced finds out.
#[test]
fn hello_reads_each_header_by_itself() {
    let (server, copy) = with_the_network();
    let budget = server.commands.store().identity().to_owned();
    let b = ("kanz-budget", &*budget);
    let (f, r) = ("kanz-format", "kanz-replaced");
    let cases: &[(Headers<'_>, i64)] = &[
        (&[b, (f, "1"), (r, "x")], 0),
        (&[b, b, (r, "9")], 0),
        (&[b, (f, "x"), (r, "3")], 3),
        (&[b, (f, "1"), (f, "1"), (r, "4")], 4),
    ];
    for (headers, count) in cases {
        copy.hello_with("", headers);
        assert_eq!(seen(&server), *count, "{headers:?}");
    }
}

/// A server that is only there for a few calls stays for a copy, and one that wants to start again
/// does not wait for it.
#[test]
fn a_copy_that_follows_is_of_use_and_keeps_no_update_waiting() {
    let (server, copy) = with_the_network();
    let (version, stamp) = last(&server.commands);
    let mut log = copy.follow(version, &stamp);
    let by_anyone = server
        .runtime
        .spawn(server.api.unused_by_anyone_for(SECOND));
    let but_copies = server
        .runtime
        .spawn(server.api.unused_except_by_copies_for(SECOND));
    log.beats(3);
    assert!(but_copies.is_finished() && !by_anyone.is_finished());
    drop(log);
    until("nobody follows", || by_anyone.is_finished());

    // A page counts for both, and each counts for itself.
    let page = server.follow(None);
    let by_anyone = server
        .runtime
        .spawn(server.api.unused_by_anyone_for(SECOND));
    let but_copies = server
        .runtime
        .spawn(server.api.unused_except_by_copies_for(SECOND));
    thread::sleep(SECOND * 3);
    assert!(!but_copies.is_finished() && !by_anyone.is_finished());
    drop(page);
    until("nobody follows", || {
        by_anyone.is_finished() && but_copies.is_finished()
    });
}

/// What a copy gets when the history here is damaged: all that comes before, then a word that it is
/// no use to come again.
#[test]
fn a_change_that_cannot_be_read_is_told_to_the_copy_and_the_owner() {
    let (server, copy) = with_the_network();
    let file = Connection::open(server.commands.path()).unwrap();
    let damage = "UPDATE applications SET effect = '{\"month' WHERE version = 300";
    assert_eq!(file.execute(damage, []).unwrap(), 1);
    drop(file);
    for _ in 0..2 {
        let mut said = String::new();
        let mut log = copy
            .get("/v1/copy/log?after=0", &[])
            .into_body()
            .into_reader();
        log.read_to_string(&mut said).unwrap();
        assert_eq!(said.matches("event: change").count(), 299);
        let (_, last) = said.rsplit_once("event: damaged\ndata: ").unwrap();
        let problem: Value = serde_json::from_str(last.trim_end()).unwrap();
        assert!(
            problem["message"].as_str().unwrap().contains("version 300"),
            "{problem}"
        );
        assert_eq!(problem["next"], "Run kanz check on the main server.");
    }
    // What comes after it goes on.
    let mut log = copy.follow(300, &stamp_at(&server, 300));
    assert_eq!(log.next().unwrap().version, 301);

    let log = server.get("/v1/admin/log").to_string();
    assert_eq!(log.matches("from version 300 on").count(), 1, "{log}");
    let found = server.commands.check().unwrap();
    assert_eq!(found, ["Version 300 of the history cannot be read."]);
}

fn stamp_at(server: &Server, version: u64) -> String {
    let store = server.commands.store();
    let origin = kanz_store::log::origin(store.connection(), version).unwrap();
    origin.unwrap().stamp
}

#[test]
fn a_machine_that_is_a_copy_gives_none() {
    let (server, copy) = with_the_network();
    let queue = server.commands.path().with_file_name("queue.db");
    let queue = Connection::open(queue).unwrap();
    queue
        .execute(
            "UPDATE machine SET main_address = 'http://127.0.0.1:1', main_token = 'x'",
            [],
        )
        .unwrap();
    assert!(!copy.hello().current);
    let replaced = (409, "replaced".to_owned());
    assert_eq!(copy.told("/v1/copy/file", &[]), replaced);
    assert_eq!(copy.told("/v1/copy/log?after=0", &[]), replaced);
}

/// R40: the main server goes back to a backup, and the copies find out.
#[test]
fn a_restored_backup_and_another_file_end_the_log() {
    let (server, copy) = with_the_network();
    let path = server.commands.path().to_owned();
    let backup = server.place("backup.db");
    kanz_store::copy_file(&path, &backup).unwrap();
    write(&server, "Lost with the backup");
    let (version, stamp) = last(&server.commands);

    // The same history in another file: it ends, and it goes on where it was.
    let mut log = copy.follow(version, &stamp);
    log.beats(1);
    let other = server.place("other.db");
    kanz_store::copy_file(&path, &other).unwrap();
    server.swap(open(&other)).unwrap();
    assert!(log.ends_in() < SECOND);
    let query = format!("?version={version}&stamp={stamp}");
    assert!(copy.hello_with(&query, &[]).known);
    let mut log = copy.follow(version, &stamp);
    let end = write(&server, "In the other file");
    assert_eq!(log.next().unwrap().version, end);

    // And back to a day before.
    let (version, stamp) = (end, last_stamp(&other));
    restore(&path, &backup, clock().now()).unwrap();
    server.swap(open(&path)).unwrap();
    assert!(log.ends_in() < SECOND);
    let query = format!("?version={version}&stamp={stamp}");
    let hello = copy.hello_with(&query, &[]);
    assert_eq!(
        (hello.known, hello.replaced, hello.current),
        (false, 1, true)
    );
    // Also once it has as many versions again.
    write(&server, "Another one");
    write(&server, "And another one");
    assert_eq!(copy.hello().version, version);
    let hello = copy.hello_with(&query, &[]);
    assert!(!hello.known);
    let told = copy.told(&format!("/v1/copy/log?after={version}&stamp={stamp}"), &[]);
    assert_eq!(told, (409, "replaced".to_owned()));
    let headers = [("kanz-budget", &*hello.budget), ("kanz-replaced", "0")];
    assert_eq!(
        copy.told("/v1/overview", &headers),
        (409, "replaced".to_owned())
    );
}

fn last_stamp(path: &Path) -> String {
    let sql = "SELECT stamp FROM applications ORDER BY version DESC LIMIT 1";
    let file = open_reader(path).unwrap();
    file.query_row(sql, [], |row| row.get(0)).unwrap()
}

#[test]
fn a_server_that_stops_ends_the_log_and_the_next_one_goes_on() {
    let (mut server, copy) = with_the_network();
    let (version, stamp) = last(&server.commands);
    let mut log = copy.follow(version, &stamp);
    log.beats(1);
    let end = write(&server, "Just before");
    server.stop();
    // What was saved comes, or the next time.
    let came = log.next().map(|one| one.version);
    assert!(came.is_none_or(|version| version == end));
    assert!(log.ends_in() < SECOND * 2);

    let path = server.commands.path().to_owned();
    let next = Server::on(|_| Commands::open(&path, clock(), Limits::default()).unwrap());
    let (network, _) = next.open_to_devices();
    // The same device, since it is in the file of the machine.
    let copy = Copy { network, ..copy };
    let mut log = copy.follow(version, &stamp);
    let one = log.next().unwrap();
    assert_eq!(
        (one.version, one.change.reason.as_deref()),
        (end, Some("Just before"))
    );
}

/// A connection on which the file or the log was asked for and nothing more is read.
fn asked(server: &Server, copy: &Copy, path: &str) -> TcpStream {
    let mut stream = server.connect(Ipv4Addr::LOCALHOST, copy.network);
    let sent = request("GET", path, Some(&format!("Bearer {}", copy.token)), "");
    stream.write_all(sent.as_bytes()).unwrap();
    let mut said = [0; 12];
    stream.read_exact(&mut said).unwrap();
    assert_eq!(&said, b"HTTP/1.1 200");
    stream
}

/// How much more comes until the connection ends.
fn rest(mut stream: TcpStream) -> usize {
    let mut all = Vec::new();
    let _ = stream.read_to_end(&mut all);
    all.len()
}

/// A budget whose file is large, also when it is packed. Its words are of no language.
fn large(path: &Path) -> Commands {
    with_more(path, 24)
}

fn with_more(path: &Path, megabytes: u32) -> Commands {
    let commands = sample::seed(path, TimeZone::UTC).unwrap();
    let store = commands.store();
    store
        .connection()
        .execute_batch(&format!(
            "CREATE TABLE filler (part BLOB);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {megabytes})
             INSERT INTO filler SELECT randomblob(1 << 20) FROM n",
        ))
        .unwrap();
    drop(store);
    commands
}

/// What this process has open of the file that is sent, which has no name any more.
fn held(server: &Server) -> usize {
    let sending = sending_file(&server.commands.path().canonicalize().unwrap());
    let sending = sending.display().to_string();
    std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|file| std::fs::read_link(file.ok()?.path()).ok())
        .filter(|file| file.display().to_string().starts_with(&sending))
        .count()
}

#[test]
fn a_revoked_device_gets_no_more_of_the_file_or_the_log() {
    let server = Server::on(large);
    let (network, _) = server.open_to_devices();
    let copy = Copy::of(&server, network);
    let (version, stamp) = last(&server.commands);
    let log = copy.follow(version, &stamp);
    let file = asked(&server, &copy, "/v1/copy/file");
    assert_eq!(held(&server), 1);
    let revoke = admin("revoke_device").unwrap().run;
    revoke(json!({"device": copy.id}), &server.commands, Who::Owner).unwrap();
    write(&server, "Not for you");
    assert!(log.ends_in() < SECOND);
    let came = rest(file);
    assert!(came < 24 << 20, "all of it came: {came}");
    until("the disk has its room again", || held(&server) == 0);
    for path in ["/v1/copy/hello", "/v1/copy/file", "/v1/copy/log?after=0"] {
        assert_eq!(copy.told(path, &[]).0, 401, "{path}");
    }
}

#[test]
fn a_download_that_is_revoked_while_the_file_is_made_sends_nothing() {
    let server = Server::on(large);
    let (network, _) = server.open_to_devices();
    for round in 0..6 {
        let copy = Copy::of(&server, network);
        let mut stream = server.connect(Ipv4Addr::LOCALHOST, network);
        let bearer = format!("Bearer {}", copy.token);
        let sent = request("GET", "/v1/copy/file", Some(&bearer), "");
        stream.write_all(sent.as_bytes()).unwrap();
        // It takes some tens of milliseconds.
        thread::sleep(Duration::from_millis(8 * round));
        let revoke = admin("revoke_device").unwrap().run;
        revoke(json!({"device": copy.id}), &server.commands, Who::Owner).unwrap();
        assert!(rest(stream) < 24 << 20);
        until("the disk has its room again", || held(&server) == 0);
    }
    until("nothing is left", || {
        !sending_file(server.commands.path()).exists()
    });
}

/// Someone downloads and reads nothing. The main server goes on as if they were not there.
#[test]
fn a_slow_download_holds_up_no_write_and_no_swap() {
    let server = Server::on(large);
    let (network, _) = server.open_to_devices();
    let copy = Copy::of(&server, network);
    let another = Copy::of(&server, network);
    let slow = asked(&server, &copy, "/v1/copy/file");
    // It has no name any more, so a crash leaves nothing.
    assert!(!sending_file(server.commands.path()).exists());
    assert_eq!(held(&server), 1);
    let version = server.commands.budget().version;
    // It goes on for 30 seconds, and whoever waits for it waits as long.
    let patience = SECOND * 20;
    for turn in 0..20 {
        let start = Instant::now();
        write(&server, &format!("Meanwhile {turn}"));
        assert!(start.elapsed() < patience, "{:?}", start.elapsed());
    }
    let other = server.place("other.db");
    kanz_store::copy_file(server.commands.path(), &other).unwrap();
    let start = Instant::now();
    server.swap(open(&other)).unwrap();
    assert!(start.elapsed() < patience, "{:?}", start.elapsed());

    // It keeps one of the 8 places that a device has for work, and each of the next ones too.
    let many: Vec<_> = (0..7)
        .map(|_| asked(&server, &copy, "/v1/copy/file"))
        .collect();
    assert_eq!(copy.told("/v1/overview", &[]), (503, "busy".to_owned()));
    // Another machine has places of its own.
    assert_eq!(another.told("/v1/overview", &[]).0, 200);
    // The owner is not asked to wait for a place.
    server.get("/v1/overview");
    drop(many);
    until("their places are free", || {
        copy.told("/v1/overview", &[]).0 == 200
    });

    // What it gets is the budget as it was when it asked.
    let mut said = Vec::new();
    let mut slow = slow;
    slow.set_read_timeout(Some(SECOND / 2)).unwrap();
    let _ = slow.read_to_end(&mut said);
    let head = said
        .windows(4)
        .position(|four| four == b"\r\n\r\n")
        .unwrap();
    let head = String::from_utf8_lossy(&said[..head]).into_owned();
    assert!(head.contains(&format!("kanz-version: {version}")), "{head}");
    drop(slow);
    until("the disk has its room again", || held(&server) == 0);
}

/// A write is not slower while the file for a copy is made.
#[test]
fn no_write_waits_until_the_file_is_made() {
    let server = Server::on(|path| with_more(path, 6));
    let (network, _) = server.open_to_devices();
    let copy = Copy::of(&server, network);
    let mine = tempfile::tempdir().unwrap();
    let over = AtomicBool::new(false);
    let slowest = thread::scope(|scope| {
        let end = SetsAtTheEnd(&over);
        let writes = scope.spawn(|| {
            let mut slowest = Duration::ZERO;
            while !over.load(Ordering::Relaxed) {
                let start = Instant::now();
                write(&server, "Meanwhile");
                slowest = slowest.max(start.elapsed());
            }
            slowest
        });
        for turn in 0..3 {
            let path = mine.path().join(format!("{turn}.db"));
            let version = copy.download(&path);
            let store = Store::open(&path).unwrap();
            assert_eq!(store.budget().version, version);
            assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
        }
        drop(end);
        writes.join().unwrap()
    });
    // Far more than a disk takes, and far less than a lock that is waited for.
    assert!(slowest < SECOND * 3, "{slowest:?}");
}

/// Each copy follows all day, so none may keep a place for work.
#[test]
fn many_logs_leave_every_place_free() {
    let (server, copy) = with_the_network();
    let (version, stamp) = last(&server.commands);
    let mut logs: Vec<_> = (0..40).map(|_| copy.follow(version, &stamp)).collect();
    for log in &mut logs {
        log.beats(1);
    }
    for _ in 0..3 {
        assert_eq!(copy.told("/v1/overview", &[]).0, 200);
    }
    let end = write(&server, "For all");
    for log in &mut logs {
        assert_eq!(log.next().unwrap().version, end);
    }
    // All of them wake up for each change, and nobody else is refused for it.
    for turn in 0..20 {
        write(&server, &format!("For all, {turn}"));
        for _ in 0..3 {
            assert_eq!(copy.told("/v1/overview", &[]), (200, String::new()));
        }
    }
    let end = server.commands.budget().version;
    for log in &mut logs {
        assert_eq!(log.until(end).len(), 20);
    }
    // One that nobody reads holds up neither the others nor the budget.
    let _unread = asked(&server, &copy, "/v1/copy/log?after=0");
    let end = write(&server, "For all but one");
    for log in &mut logs {
        assert_eq!(log.next().unwrap().version, end);
    }
}

/// A log has a place to read in only while a part is read, and whoever waits for one gets the next. So
/// a device that asks for the whole log on every connection it may have keeps none from another.
#[test]
fn one_device_cannot_keep_the_places_of_the_logs() {
    let (server, copy) = with_the_network();
    let greedy = Copy::of(&server, copy.network);
    let (version, stamp) = last(&server.commands);
    // The log begins with more than the system takes for a connection that nobody reads, so none of
    // those comes to its end. With less, a place that is kept too long comes back by itself.
    let long = "UPDATE changes SET reason = hex(zeroblob(1 << 19)) WHERE id <= 10";
    let store = server.commands.store();
    assert_eq!(store.connection().execute(long, []).unwrap(), 10);
    let tenth = "SELECT max(version), stamp FROM applications WHERE change_id <= 10";
    let get = |row: &rusqlite::Row<'_>| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?));
    let (tenth, its_stamp) = store.connection().query_row(tenth, [], get).unwrap();
    drop(store);
    let mut log = copy.follow(version, &stamp);
    log.beats(1);
    // There are 4 places.
    let _unread: Vec<_> = (0..6)
        .map(|_| asked(&server, &greedy, "/v1/copy/log?after=0"))
        .collect();
    // With every place kept from it, nothing comes at all. A computer that is busy is only slow.
    let patience = SECOND * 20;
    let mut waits = |turn: u32| {
        let start = Instant::now();
        let saved = write(&server, &format!("For the other one, {turn}"));
        log.comes_to(saved, || start.elapsed() > patience);
        start.elapsed()
    };
    let first = waits(0);
    assert!(first <= patience, "{first:?}");

    let after_those = format!("/v1/copy/log?after={tenth}&stamp={its_stamp}");
    let over = AtomicBool::new(false);
    let read = AtomicU32::new(0);
    let mut waited = thread::scope(|scope| {
        let _end = SetsAtTheEnd(&over);
        for _ in 0..8 {
            scope.spawn(|| {
                let is_over = || over.load(Ordering::Relaxed);
                while !is_over() {
                    let answer = greedy.get(&after_those, &[]);
                    // It has 8 places for work, and one that gets none comes again at once.
                    if answer.status() == 200 && Follows::from(answer).comes_to(version, is_over) {
                        read.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
        let in_time = (1..=20).map(waits).take_while(|took| *took <= patience);
        in_time.collect::<Vec<_>>()
    });
    assert_eq!(waited.len(), 20, "one waits too long, after {waited:?}");
    waited.sort();
    if std::env::var_os("KANZ_REQUIRE_TIME_BUDGETS").is_some() {
        assert!(waited[10] < SECOND, "{waited:?}");
    }
    assert!(read.into_inner() > 0, "nobody was in its way");
}

#[test]
fn what_a_crash_left_is_removed() {
    let (server, copy) = with_the_network();
    let path = server.commands.path().to_owned();
    let first = path.with_file_name("kanz.db.sending-first");
    let left = [sending_file(&path), first];
    let crash = || {
        left.iter()
            .for_each(|one| std::fs::write(one, b"half of it").unwrap())
    };
    let is_left = || left.iter().any(|one| one.exists());
    let mine = tempfile::tempdir().unwrap();
    crash();
    copy.download(&mine.path().join("kanz.db"));
    assert!(!is_left(), "by the next download");
    crash();
    drop(open(&path));
    assert!(!is_left(), "by the next start");
}

fn find(content: &[u8], text: &[u8]) -> bool {
    content.windows(text.len()).any(|part| part == text)
}

/// R3 and R7, in the bytes: also in the pages of what was deleted.
#[test]
fn neither_the_file_nor_the_log_has_anything_of_this_machine() {
    for from_0_2_0 in [false, true] {
        let mut secrets: Vec<(String, Vec<u8>)> = Vec::new();
        let mut secret = |what: &str, text: &str| {
            secrets.push((what.to_owned(), text.as_bytes().to_vec()));
            if text.len() == 64 && text.bytes().all(|one| one.is_ascii_hexdigit()) {
                let byte = |at| u8::from_str_radix(&text[at..at + 2], 16).unwrap();
                let bytes = (0..64).step_by(2).map(byte).collect();
                secrets.push((format!("{what}, as bytes"), bytes));
            }
        };
        let server = Server::on(|path| {
            if from_0_2_0 {
                let old = Connection::open(path).unwrap();
                old.execute_batch(OF_0_2_0).unwrap();
                let sql = "SELECT name, coalesce(token_hash, name) FROM connections";
                let mut apps = old.prepare(sql).unwrap();
                let apps = apps.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
                for app in apps.unwrap() {
                    let (name, hash): (String, String) = app.unwrap();
                    secret("the name of an app of before", &name);
                    secret("the hash of an app of before", &hash);
                }
                Commands::open(path, clock(), Limits::default()).unwrap()
            } else {
                sample::seed(path, TimeZone::UTC).unwrap()
            }
        });
        let (network, _) = server.open_to_devices();
        let copy = Copy::of(&server, network);
        let app = server.commands.connect("Quarterly sheet", "token").unwrap();
        let gone = server.commands.connect("Forgotten app", "token").unwrap();
        let mut token = |what: &str, token: &str| {
            secret(what, token);
            secret(
                what,
                token
                    .trim_start_matches("kanz_device_")
                    .trim_start_matches("kanz_"),
            );
            secret(what, &kanz_commands::token_hash(token));
        };
        token("the token of the owner", TOKEN);
        token("the token of the device", &copy.token);
        token("the token of an app", &app.token);
        token("the token of an app that was revoked", &gone.token);
        for name in [
            "Quarterly sheet",
            "Forgotten app",
            "Laptop",
            "Connected ",
            "Revoked ",
        ] {
            secret("a name, or a line of the admin log", name);
        }
        let standing = server.commands.machine().standing().unwrap();
        secret("the history", &standing.history);
        secret("the address of the network", &network.to_string());
        secret("the address of this computer", &server.here().to_string());

        // Each of them did something, and one of them is gone.
        let category = {
            let budget = server.commands.budget();
            budget.categories()[0].id
        };
        let body = json!({"category": category, "add": 1});
        for token in [&app.token, &gone.token] {
            let (status, answer) = server.ask(token, "POST", "/v1/assign", &body);
            assert_eq!(status, 200, "{answer}");
        }
        assert_eq!(copy.send("POST", "/v1/assign", &[], &body).status(), 200);
        let path = format!("/v1/admin/connections/{}", gone.id);
        server.send("DELETE", &path, &Value::Null);

        let mine = tempfile::tempdir().unwrap();
        let path: PathBuf = mine.path().join("kanz.db");
        let end = copy.download(&path);
        let file = std::fs::read(&path).unwrap();
        let mut log = Follows::from(copy.get("/v1/copy/log?after=0", &[]));
        log.until(end);
        assert!(find(&file, b"assign") && find(log.said.as_bytes(), b"assign"));
        for (what, bytes) in &secrets {
            assert!(!find(&file, bytes), "{what} is in the file");
            assert!(!find(log.said.as_bytes(), bytes), "{what} is in the log");
        }
        // R7: the name of this machine is the first part of its keys, and nowhere else.
        let name = standing.name.as_bytes();
        // An entry of the index that SQLite moved is left in the page, and its end may be written over. It
        // still says how long it was: `o` is a text of 49 bytes, the length of a whole key.
        assert_eq!(name.len() + 1 + 32, 49);
        let is_left = |bytes: &[u8], at: usize| at >= 3 && bytes[at - 3..at - 1] == *b"\x03o";
        for (bytes, place) in [(&file[..], "file"), (log.said.as_bytes(), "log")] {
            let all: Vec<_> = (bytes.windows(name.len()).enumerate())
                .filter(|(_, part)| *part == name)
                .collect();
            assert!(!all.is_empty(), "the {place} has no key of this machine");
            let of_a_key = |at: usize| bytes.get(at + name.len()) == Some(&b'/');
            for (at, _) in all {
                let is_a_key = of_a_key(at) || (place == "file" && is_left(bytes, at));
                assert!(is_a_key, "in the {place}, at {at}");
            }
        }
        // The page that was read is the one that is kept.
        let store = server.commands.store();
        let page = whole_after(store.connection(), end - 1).unwrap();
        assert_eq!(page.len(), 1);
    }
}

/// Nobody asks another machine for a file it was not made for.
#[test]
fn a_machine_without_a_budget_answers_too() {
    let server = Server::on(|path| Commands::open(path, clock(), Limits::default()).unwrap());
    let (network, _) = server.open_to_devices();
    let copy = Copy::of(&server, network);
    let hello = copy.hello();
    assert_eq!((hello.version, hello.known, hello.current), (0, true, true));
    let mut log = Follows::from(copy.get("/v1/copy/log?after=0", &[]));
    log.beats(1);
    let start = json!({"currency": "MAD", "account": {"name": "Current", "balance": 100}});
    server
        .commands
        .call("start_budget", start, Caller::OWNER)
        .unwrap();
    assert_eq!(log.next().unwrap().version, 1);
}
