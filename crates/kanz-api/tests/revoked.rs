//! What a script or an assistant follows on this computer ends when it is revoked. A device is in
//! `network.rs`: its whole connection is closed.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use common::{Server, TOKEN, request};
use jiff::tz::TimeZone;
use kanz_commands::{Commands, sample};
use serde_json::{Value, json};

const SECOND: Duration = Duration::from_secs(1);

/// The events, as they come.
struct Follows(BufReader<TcpStream>);

/// What follows the events with this token. It says that it has a body and does not send it.
fn begins(server: &Server, token: &str, path: &str) -> TcpStream {
    let get = request("GET", path, Some(&format!("Bearer {token}")), "{}");
    let get = get.replacen("\r\n", "\r\nconnection: close\r\n", 1);
    let mut stream = server.connect(Ipv4Addr::LOCALHOST, server.here());
    let head = get.strip_suffix("{}").unwrap();
    stream.write_all(head.as_bytes()).unwrap();
    stream
}

impl Follows {
    /// Sends the body, and it begins.
    fn on(mut stream: TcpStream) -> Self {
        stream.write_all(b"{}").unwrap();
        let mut follows = Self(BufReader::new(stream));
        let mut status = String::new();
        follows.0.read_line(&mut status).unwrap();
        assert!(status.starts_with("HTTP/1.1 200 "), "{status}");
        follows
    }

    fn new(server: &Server, token: &str) -> Self {
        Self::on(begins(server, token, "/v1/events"))
    }

    /// Reads up to the change with this version. False when it ends before.
    fn gets(&mut self, version: &Value) -> bool {
        let id = format!("id: {version}");
        let lines = self.0.by_ref().lines();
        lines.map(Result::unwrap).any(|line| line == id)
    }

    /// It ends now, without another change that would wake it. What it still said.
    fn ends(mut self) -> String {
        let start = Instant::now();
        self.0.get_ref().set_read_timeout(Some(SECOND)).unwrap();
        let mut said = Vec::new();
        let ended = self.0.read_to_end(&mut said);
        let said = String::from_utf8(said).unwrap();
        ended.unwrap_or_else(|error| panic!("it goes on, {error}: {said}"));
        assert!(start.elapsed() < SECOND);
        said
    }
}

/// Follows as everybody and has the owner cut one of them off, with `revoke`.
fn round(server: &Server, commands: &Commands, kind: &str, revoke: impl FnOnce(i64)) {
    let gone = commands.connect("Gone", kind).unwrap();
    let assign = || {
        let body = json!({"category": "Fuel", "add": 1});
        server.send("POST", "/v1/assign", &body)["version"].clone()
    };
    let mut stream = Follows::new(server, &gone.token);
    let others = ["token", "another"].map(|kind| commands.connect(kind, kind).unwrap().token);
    let others = [&others[0], &others[1], TOKEN];
    let mut others = others.map(|token| Follows::new(server, token));
    let before = assign();
    assert!(stream.gets(&before) && others.iter_mut().all(|one| one.gets(&before)));
    revoke(gone.id);
    let said = stream.ends();
    assert!(!said.contains("event: "), "{kind}: {said}");
    let after = assign();
    assert!(others.iter_mut().all(|one| one.gets(&after)), "{kind}");
}

#[test]
fn the_stream_of_an_app_ends_when_it_is_revoked_and_the_others_go_on() {
    let server = Server::with_the_sample();
    let by_number = |id| {
        let path = format!("/v1/admin/connections/{id}");
        server.send("DELETE", &path, &Value::Null);
    };
    let both = |commands: &Commands| {
        for kind in ["token", "mcp", "another"] {
            round(&server, commands, kind, by_number);
        }
        // Another assistant takes the place of the one before.
        round(&server, commands, "mcp", |_| {
            server.send("POST", "/v1/admin/assistant", &json!({}));
        });
    };
    both(&server.commands);
    // With another file, and with the first one again.
    let next = Arc::new(sample::seed(&server.place("next.db"), TimeZone::UTC).unwrap());
    server.swap(Arc::clone(&next)).unwrap();
    both(&next);
    server.swap(Arc::clone(&server.commands)).unwrap();
    both(&server.commands);
}

fn was_used(server: &Server, id: i64) -> bool {
    let all = kanz_store::connections(&server.commands.machine()).unwrap();
    all.iter()
        .any(|one| one.id == id && one.last_used.is_some())
}

/// Its token was looked at, and it was revoked before the stream began.
#[test]
fn a_stream_that_begins_after_its_app_is_revoked_says_nothing() {
    let server = Server::with_the_sample();
    let version = server.commands.budget().version;
    let path = format!("/v1/events?after={}", version - 1);
    for (kind, is_revoked) in [("token", false), ("token", true), ("mcp", true)] {
        let app = server.commands.connect("App", kind).unwrap();
        let begins = begins(&server, &app.token, &path);
        // The look at a token notes that it was used.
        let start = Instant::now();
        while !was_used(&server, app.id) {
            assert!(start.elapsed() < SECOND * 10, "it was not looked at");
            thread::sleep(SECOND / 100);
        }
        if is_revoked {
            let path = format!("/v1/admin/connections/{}", app.id);
            server.send("DELETE", &path, &Value::Null);
            let said = Follows::on(begins).ends();
            assert!(!said.contains("event: "), "{said}");
        } else {
            assert!(Follows::on(begins).gets(&json!(version)));
        }
    }
}
