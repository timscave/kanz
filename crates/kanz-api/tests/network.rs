//! The address on a private network: which token opens what at each of the two listeners, and what
//! somebody without one can do there. Every listener here is at 127.0.0.1.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::over::SetsAtTheEnd;
use common::{Server, TOKEN, device, last_answer, request};
use jiff::tz::TimeZone;
use kanz_commands::{Clock, Commands, Limits, new_device_token, new_token, sample, token_hash};
use serde_json::{Value, json};

/// The budget: for everyone who has a token.
const ALL: &str = "owner assistant script device";
/// What a device does not need: it starts no budget, and the document is about this computer.
const HERE: &str = "owner assistant script";
/// The file and the connected apps.
const TWO: &str = "owner assistant";
const OWNER: &str = "owner";
/// What another machine needs for a copy of the budget.
const DEVICE: &str = "device";

/// **Every route, and who it opens to.** The owner, an assistant and a script come by the listener for
/// this computer, and a device by the one on the network. A route that is not here fails the test: say
/// who it is for. For a device it has to be in `FOR_DEVICES` of `routes.rs` too.
const TABLE: &[(&str, &str)] = &[
    ("POST /v1/accounts/{account}/reconcile", ALL),
    ("POST /v1/assign", ALL),
    ("GET /v1/categories/{category}", ALL),
    ("PUT /v1/categories/{category}/goal", ALL),
    ("PUT /v1/categories/{category}/pin", ALL),
    ("GET /v1/changes", ALL),
    ("GET /v1/changes/{change}", ALL),
    ("GET /v1/copy/file", DEVICE),
    ("GET /v1/copy/hello", DEVICE),
    ("GET /v1/copy/log", DEVICE),
    ("GET /v1/events", ALL),
    ("GET /v1/explain", ALL),
    ("GET /v1/goals", ALL),
    ("GET /v1/loans/{loan}", ALL),
    ("PATCH /v1/loans/{loan}", ALL),
    ("POST /v1/loans/{loan}/payments", ALL),
    ("GET /v1/months/{month}", ALL),
    ("POST /v1/months/{month}/cover-overspending", ALL),
    ("POST /v1/months/{month}/fund-targets", ALL),
    ("POST /v1/move-money", ALL),
    ("PUT /v1/note", ALL),
    ("GET /v1/openapi.json", HERE),
    ("GET /v1/overview", ALL),
    ("POST /v1/redo", ALL),
    ("GET /v1/reports/income", ALL),
    ("GET /v1/reports/spending", ALL),
    ("GET /v1/search", ALL),
    ("GET /v1/settings", ALL),
    ("PATCH /v1/settings", ALL),
    ("GET /v1/setup", ALL),
    ("POST /v1/setup", ALL),
    ("GET /v1/snapshot", ALL),
    ("POST /v1/start", HERE),
    ("GET /v1/titles", ALL),
    ("GET /v1/transactions", ALL),
    ("POST /v1/transactions", ALL),
    ("POST /v1/transactions/category", ALL),
    ("DELETE /v1/transactions/{transaction}", ALL),
    ("PATCH /v1/transactions/{transaction}", ALL),
    ("POST /v1/transactions/{transaction}/restore", ALL),
    ("POST /v1/transfers", ALL),
    ("POST /v1/undo", ALL),
    // What this computer has to do with its main server. Another machine asks its own.
    ("DELETE /v1/sync/main", TWO),
    ("PUT /v1/sync/main", TWO),
    ("POST /v1/sync/now", TWO),
    ("GET /v1/sync", HERE),
    // A script may see what was set aside. The choice is for the owner and the assistant.
    ("GET /v1/sync/conflicts", HERE),
    ("POST /v1/sync/conflicts/{conflict}", TWO),
    ("POST /v1/admin/assistant", OWNER),
    ("POST /v1/admin/backups", TWO),
    ("POST /v1/admin/backups/open", TWO),
    ("POST /v1/admin/check", TWO),
    ("POST /v1/admin/connections", TWO),
    ("DELETE /v1/admin/connections/{connection}", TWO),
    ("GET /v1/admin/devices", OWNER),
    ("POST /v1/admin/devices", OWNER),
    ("DELETE /v1/admin/devices/{device}", OWNER),
    ("GET /v1/admin/export", OWNER),
    ("POST /v1/admin/export", TWO),
    ("GET /v1/admin/log", TWO),
    ("GET /v1/admin/status", TWO),
];

/// What is no route.
const NOWHERE: [&str; 14] = [
    "/",
    "/index.html",
    "/v1",
    "/v1/",
    "/v1/x",
    "/v1/overview/",
    "//v1/overview",
    "/V1/overview",
    "/v1/admin",
    "/v1/admin/x",
    "/v1/admin/status/",
    "/v1/%61dmin/status",
    "/v1/../v1/admin/status",
    "/health/",
];

const METHODS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

const SECOND: Duration = Duration::from_secs(1);

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

/// Another machine every third time: so many wrong tokens from one address have no wait, and there
/// are not more addresses than are known at once.
fn another() -> Ipv4Addr {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    Ipv4Addr::from_bits(0x7f01_0000 + NEXT.fetch_add(1, Ordering::Relaxed) / 3)
}

/// The status of a request that a new machine sends.
fn status(server: &Server, to: SocketAddr, authorization: Option<&str>, what: (&str, &str)) -> u16 {
    let (method, path) = what;
    // What gets in is refused for its body, so that nothing is done.
    let body = if matches!(method, "GET" | "HEAD") {
        ""
    } else {
        "[1]"
    };
    let stream = server.connect(another(), to);
    last_answer(stream, &request(method, path, authorization, body)).0
}

#[test]
fn every_route_is_written_in_the_table() {
    let written: BTreeSet<_> = TABLE.iter().map(|(route, _)| (*route).to_owned()).collect();
    let there: BTreeSet<_> = kanz_api::routes().into_iter().collect();
    assert_eq!(written, there, "say in the table who a new route is for");
    // And there is no other place that makes one.
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let ways = [
            "Router::new",
            ".route(",
            ".route_service(",
            ".nest(",
            ".merge(",
            ".fallback(",
        ];
        let makes = ways.iter().any(|way| text.contains(way));
        assert_eq!(makes, path.ends_with("routes.rs"), "{}", path.display());
    }
}

#[test]
fn every_token_at_every_route_of_both_listeners() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let connect = |kind| server.commands.connect(kind, kind).unwrap().token;
    let revoked = device(&server.commands, "Old laptop");
    server.send(
        "DELETE",
        &format!("/v1/admin/devices/{}", revoked.0),
        &Value::Null,
    );
    let laptop = device(&server.commands, "Laptop").1;
    let digits = laptop.strip_prefix("kanz_device_").unwrap().to_owned();

    // The whole header, and who it is.
    let tokens: Vec<(&str, Option<String>)> = vec![
        ("owner", Some(bearer(TOKEN))),
        ("assistant", Some(bearer(&connect("mcp")))),
        ("script", Some(bearer(&connect("token")))),
        // A kind that a later version may write in the file.
        ("script", Some(bearer(&connect("another")))),
        ("device", Some(bearer(&laptop))),
        ("nobody", None),
        ("nobody", Some(bearer(""))),
        ("nobody", Some(laptop.clone())),
        ("nobody", Some(bearer(&digits))),
        ("nobody", Some(bearer(&new_token()))),
        ("nobody", Some(bearer(&new_device_token()))),
        ("nobody", Some(bearer(&revoked.1))),
    ];

    let mut paths: BTreeMap<String, BTreeMap<&str, &str>> = BTreeMap::new();
    for &(route, who) in TABLE {
        let (method, path) = route.split_once(' ').unwrap();
        let mut path = path.replace(['{', '}'], "");
        if path == "/v1/events" {
            // One that is let in would never end.
            path.push_str("?after=x");
        }
        let methods = paths.entry(path).or_default();
        methods.insert(method, who);
        if method == "GET" {
            // What an assistant may do to the file goes by its exact method.
            methods.insert("HEAD", if *who == *TWO { OWNER } else { who });
        }
    }
    let tokens = &tokens;
    let server = &server;
    let paths: Vec<_> = paths.into_iter().collect();
    thread::scope(|scope| {
        for part in paths.chunks(paths.len().div_ceil(4)) {
            scope.spawn(move || {
                for (path, methods) in part {
                    for method in METHODS {
                        let what = (method, path.as_str());
                        let Some(who) = methods.get(method) else {
                            // A method that nobody wrote down opens nowhere.
                            let of = |who: &str| {
                                let found = tokens.iter().find(|(one, _)| *one == who);
                                found.unwrap().1.as_deref()
                            };
                            let here = status(server, server.here(), of("owner"), what);
                            assert_eq!(here, 405, "{method} {path} for the owner");
                            assert_eq!(
                                status(server, network, of("device"), what),
                                403,
                                "{what:?}"
                            );
                            assert_eq!(status(server, network, None, what), 401, "{what:?}");
                            continue;
                        };
                        for (one, authorization) in tokens {
                            let ask = |to| status(server, to, authorization.as_deref(), what);
                            let is_let_in = |status| !matches!(status, 0 | 401 | 403 | 405);
                            let is_for = who.split(' ').any(|who| who == *one);

                            let here = ask(server.here());
                            let expected = is_for && *one != "device";
                            assert_eq!(is_let_in(here), expected, "{one} here, {what:?}: {here}");
                            if matches!(*one, "device" | "nobody") {
                                assert_eq!(here, 401, "{one} here, {what:?}");
                            }

                            let there = ask(network);
                            if *one != "device" {
                                assert_eq!(there, 401, "{one} on the network, {what:?}");
                            } else if is_for {
                                assert!(is_let_in(there), "{what:?}: {there}");
                            } else {
                                assert_eq!(there, 403, "{what:?}");
                            }
                        }
                    }
                }
            });
        }
    });
    let device = bearer(&laptop);
    for path in NOWHERE {
        for method in ["GET", "POST"] {
            let ask = |token| status(server, network, token, (method, path));
            assert_eq!(ask(None), 401, "{method} {path}");
            assert_eq!(ask(Some(&device)), 403, "{method} {path}");
        }
    }
    // Nothing was done by any of it.
    let devices = server.get("/v1/admin/devices")["devices"].clone();
    assert_eq!(devices.as_array().unwrap().len(), 2);
    let status = server.get("/v1/admin/status");
    assert_eq!(status["connections"].as_array().unwrap().len(), 3);
}

#[test]
fn the_network_is_told_that_kanz_is_there_and_nothing_else() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let ask = |to, path, token: Option<&str>| {
        last_answer(
            server.connect(another(), to),
            &request("GET", path, token, ""),
        )
    };
    let (status, said) = ask(network, "/health", None);
    assert_eq!(status, 200);
    assert_eq!(said.split_once("\r\n\r\n").unwrap().1, r#"{"app":"kanz"}"#);
    assert!(ask(server.here(), "/health", None).1.contains("version"));
    assert_eq!(ask(server.here(), "/", None).0, 200, "the page is here");

    let (_, said) = ask(network, "/v1/overview", None);
    let (head, refusal) = said.split_once("\r\n\r\n").unwrap();
    assert!(head.contains("connection: close"), "{head}");
    let refusal: Value = serde_json::from_str(refusal).unwrap();
    assert_eq!(refusal["code"], "unauthorized");
    assert_eq!(refusal["message"], "This needs the token of a device.");
    let laptop = bearer(&device(&server.commands, "Laptop").1);
    let (_, said) = ask(network, "/v1/admin/status", Some(&laptop));
    assert!(said.contains("A device cannot do this."), "{said}");
}

/// An answer without its date.
fn undated(said: &str) -> String {
    let lines = said.lines().filter(|line| !line.starts_with("date: "));
    lines.collect::<Vec<_>>().join("\n")
}

#[test]
fn a_stranger_is_told_nothing_of_the_routes() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let wrong = bearer(&new_device_token());
    let ask = |method, path, token: Option<&str>| {
        let stream = server.connect(another(), network);
        let (status, said) = last_answer(stream, &request(method, path, token, ""));
        assert!(!said.contains("\r\nallow: "), "{method} {path}: {said}");
        (status, undated(&said))
    };
    let nowhere = ask("GET", "/v1/nowhere", None);
    assert_eq!(nowhere.0, 401);
    for path in ["/v1/overview", "/v1/undo", "/v1/admin/status", "/", "/v1/x"] {
        for method in ["GET", "POST", "PUT", "DELETE", "OPTIONS"] {
            for token in [None, Some(wrong.as_str())] {
                assert_eq!(ask(method, path, token), nowhere, "{method} {path}");
            }
        }
    }
    // Another method there says no more.
    assert_eq!(ask("POST", "/health", None).0, 405);
}

/// A client of one connection, which stays open.
struct Open(TcpStream);

impl Open {
    /// The status of an answer that has a length.
    fn ask(&mut self, request: &str) -> Option<u16> {
        self.0.write_all(request.as_bytes()).ok()?;
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            self.0.read_exact(&mut byte).ok()?;
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "));
        let mut body = vec![0; length.map_or(0, |length| length.parse().unwrap())];
        self.0.read_exact(&mut body).ok()?;
        head.split(' ').nth(1)?.parse().ok()
    }

    /// How long it takes until the server has closed it. One that goes on says something now and
    /// then, so the time of a single read is not enough.
    fn closes_in(&mut self) -> Duration {
        let start = Instant::now();
        self.0.set_read_timeout(Some(SECOND / 10)).unwrap();
        while start.elapsed() < SECOND * 8 {
            match self.0.read(&mut [0; 1024]) {
                Ok(0) => return start.elapsed(),
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => {
                    assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
                    return start.elapsed();
                }
            }
        }
        panic!("it is still open");
    }
}

#[test]
fn a_revoked_device_is_out_at_once_and_its_stream_ends() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let from = another();
    let open = || Open(server.connect(from, network));
    let get = |path, token: &str| request("GET", path, Some(&bearer(token)), "");
    let revoke = |id| server.send("DELETE", &format!("/v1/admin/devices/{id}"), &Value::Null);

    let round = |commands: &Commands| {
        let (id, token) = device(commands, "Laptop");
        let (other_id, other) = device(commands, "Desk");
        let (mut stream, mut waits, mut stays) = (open(), open(), open());
        assert_eq!(stream.ask(&get("/v1/events", &token)), Some(200));
        assert_eq!(waits.ask(&get("/v1/overview", &token)), Some(200));
        assert_eq!(stays.ask(&get("/v1/events", &other)), Some(200));
        revoke(id);
        assert!(stream.closes_in() < SECOND);
        assert!(waits.closes_in() < SECOND);
        assert_eq!(open().ask(&get("/v1/overview", &token)), Some(401));
        assert_eq!(open().ask(&get("/v1/overview", &other)), Some(200));
        // The other one goes on.
        stays.0.set_read_timeout(Some(SECOND / 5)).unwrap();
        while stays.0.read(&mut [0; 64]).is_ok_and(|read| {
            assert!(read > 0, "it was closed");
            true
        }) {}
        stays.0.set_read_timeout(Some(SECOND * 20)).unwrap();
        (other_id, other, stays)
    };
    let (desk, token, mut before) = round(&server.commands);

    // With another file of this machine the stream is over, and its connection carries the next
    // request of the same device.
    let next = Arc::new(sample::seed(&server.place("next.db"), TimeZone::UTC).unwrap());
    server.swap(Arc::clone(&next)).unwrap();
    let mut rest = Vec::new();
    while !rest.ends_with(b"\r\n0\r\n\r\n") {
        let mut byte = [0];
        before.0.read_exact(&mut byte).unwrap();
        rest.push(byte[0]);
    }
    assert!(String::from_utf8(rest).unwrap().contains("event: restart"));
    assert_eq!(before.ask(&get("/v1/events", &token)), Some(200));
    // Revoking it now ends what it opened while the first file was served.
    revoke(desk);
    assert!(before.closes_in() < SECOND);
    assert_eq!(open().ask(&get("/v1/overview", &token)), Some(401));
    round(&next);
}

/// Asks on a new connection of the network. The status.
fn asks(server: &Server, network: SocketAddr, token: &str) -> u16 {
    let get = request("GET", "/v1/overview", Some(&bearer(token)), "");
    last_answer(server.connect(another(), network), &get).0
}

fn again(path: &Path) -> Arc<Commands> {
    let clock = Clock::fixed(TimeZone::UTC, 0);
    clock.set("2026-12-15".parse().unwrap(), 9, 0);
    Arc::new(Commands::open(path, clock, Limits::default()).unwrap())
}

/// The devices are those of the machine, whichever file is served (R3).
#[test]
fn a_device_gets_in_whichever_file_is_served() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let revoke = |id| server.send("DELETE", &format!("/v1/admin/devices/{id}"), &Value::Null);
    let (first_id, first) = device(&server.commands, "First");
    let (lost_id, lost) = device(&server.commands, "Lost");
    let next = Arc::new(sample::seed(&server.place("next.db"), TimeZone::UTC).unwrap());
    // What the next file did not see when it was opened.
    let (_, later) = device(&server.commands, "Later");
    revoke(lost_id);
    let all = |tokens: [&str; 4]| tokens.map(|token| asks(&server, network, token));
    let last = new_device_token();
    let tokens = [&*first, &*later, &*lost, &*last];
    assert_eq!(all(tokens), [200, 200, 401, 401]);
    server.swap(next).unwrap();
    assert_eq!(all(tokens), [200, 200, 401, 401]);

    // And back to the first one, which is open since the beginning.
    revoke(first_id);
    let body = json!({"name": "Last", "token_hash": token_hash(&last)});
    server.send("POST", "/v1/admin/devices", &body);
    assert_eq!(all(tokens), [401, 200, 401, 200]);
    server.swap(Arc::clone(&server.commands)).unwrap();
    assert_eq!(all(tokens), [401, 200, 401, 200]);
    server.swap(again(&server.place("next.db"))).unwrap();
    assert_eq!(all(tokens), [401, 200, 401, 200]);
}

/// Whether a write that comes now waits for a swap. This one is refused for its body as soon as it has its
/// turn, so nothing is done. `time` is how long it may take when it does not wait.
fn a_write_waits_for_a_swap(server: &Server, time: Duration) -> bool {
    let mut write = server.connect(another(), server.here());
    let what = request("POST", "/v1/assign", Some(&bearer(TOKEN)), "[1]");
    write.write_all(what.as_bytes()).unwrap();
    // What asks for no file never waits, so a server that is slow is not taken for one.
    let health = request("GET", "/health", None, "");
    let asked = server.connect(another(), server.here());
    assert_eq!(last_answer(asked, &health).0, 200);
    write.set_read_timeout(Some(time)).unwrap();
    write.peek(&mut [0]).is_err()
}

/// Waits until a swap waits for the write that was there before it. False when it did not wait: the
/// write had no turn yet.
fn waits_its_turn<T>(server: &Server, swap: &thread::ScopedJoinHandle<'_, T>) -> bool {
    let start = Instant::now();
    while !swap.is_finished() {
        if a_write_waits_for_a_swap(server, SECOND * 2) {
            return true;
        }
        assert!(start.elapsed() < SECOND * 20, "no write waits for the swap");
    }
    false
}

/// Nothing shows from outside when a write has its turn. So `round` gets a time for that, and says
/// whether it was enough for the swap to come second.
fn with_a_swap_that_comes_second(round: impl Fn(Duration) -> bool) {
    let times = [SECOND / 5, SECOND, SECOND * 5, SECOND * 15];
    let is_done = times.into_iter().any(round);
    assert!(is_done, "a swap does not wait for the write before it");
}

#[test]
fn a_device_that_is_let_in_while_a_swap_waits_gets_in_after_it() {
    with_a_swap_that_comes_second(lets_in_while_a_swap_waits);
}

fn lets_in_while_a_swap_waits(time: Duration) -> bool {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let next = Arc::new(sample::seed(&server.place("next.db"), TimeZone::UTC).unwrap());
    let token = new_device_token();
    let body = json!({"name": "Laptop", "token_hash": token_hash(&token)});
    let comes_second = thread::scope(|scope| {
        // The owner's request has its turn already, and the swap is ready for the change.
        let busy = server.commands.machine();
        let adds = scope.spawn(|| server.send("POST", "/v1/admin/devices", &body));
        thread::sleep(time);
        assert!(
            !a_write_waits_for_a_swap(&server, SECOND * 20),
            "there is none yet"
        );
        let swap = scope.spawn(|| server.swap(next));
        let comes_second = waits_its_turn(&server, &swap);
        assert!(!adds.is_finished());
        drop(busy);
        adds.join().unwrap();
        swap.join().unwrap().unwrap();
        comes_second
    });
    assert_eq!(asks(&server, network, &token), 200);
    comes_second
}

/// A write that waits for a swap has one place, and needs no other for the look at its token after it.
#[test]
fn every_write_that_waits_for_a_swap_is_made() {
    with_a_swap_that_comes_second(makes_every_write_that_waits);
}

fn makes_every_write_that_waits(time: Duration) -> bool {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    // A copy, since a write that does not name its file is refused on another budget (R49).
    kanz_store::copy_file(server.commands.path(), &server.place("next.db")).unwrap();
    let next = again(&server.place("next.db"));
    assert_eq!(next.history(), server.commands.history());
    let before = next.budget().version;
    let body = json!({"category": "Fuel", "add": 1});
    let tokens = ["Laptop", "Desk"].map(|name| device(&server.commands, name).1);
    let comes_second = thread::scope(|scope| {
        // The owner's write has its turn and the swap waits for it.
        let busy = server.commands.store();
        let owners = scope.spawn(|| server.send("POST", "/v1/assign", &body));
        thread::sleep(time);
        assert!(
            !a_write_waits_for_a_swap(&server, SECOND * 20),
            "there is none yet"
        );
        let swap = scope.spawn(|| server.swap(Arc::clone(&next)));
        if !waits_its_turn(&server, &swap) {
            return false;
        }
        // As many as all devices may have at once, and as one of them may.
        let writes: Vec<_> = (0..16)
            .map(|number| {
                let token = bearer(&tokens[number % 2]);
                let write = request("POST", "/v1/assign", Some(&token), &body.to_string());
                let server = &server;
                scope.spawn(move || last_answer(server.connect(another(), network), &write))
            })
            .collect();
        // None of them gets by.
        thread::sleep(SECOND / 2);
        assert!(!swap.is_finished() && writes.iter().all(|one| !one.is_finished()));
        drop(busy);
        owners.join().unwrap();
        swap.join().unwrap().unwrap();
        for one in writes {
            let (status, said) = one.join().unwrap();
            assert_eq!(status, 200, "{said}");
        }
        true
    });
    if comes_second {
        assert_eq!(next.budget().version, before + 16);
    }
    comes_second
}

/// A read whose body comes after a swap. Nothing else would refuse it: what is asked again once a write
/// has the budget is only for writes.
#[test]
fn a_read_that_a_swap_overtakes_is_not_for_a_revoked_app() {
    let server = Server::with_the_sample();
    let next = Arc::new(sample::seed(&server.place("next.db"), TimeZone::UTC).unwrap());
    let script = server.commands.connect("Script", "token").unwrap();
    let get = request("GET", "/v1/overview", Some(&bearer(&script.token)), "{}");
    let (head, body) = get.split_at(get.len() - 2);
    let [mut stays, mut goes] =
        [(); 2].map(|()| Open(let_in(&server, another(), server.here(), head)));
    server.swap(next).unwrap();
    assert_eq!(stays.ask(body), Some(200));
    let path = format!("/v1/admin/connections/{}", script.id);
    server.send("DELETE", &path, &Value::Null);
    assert_eq!(goes.ask(body), Some(401));
}

/// A device that is in `queue.db` from before, also one that this version did not make. Here it is
/// nobody: no script, and not even somebody who was seen.
#[test]
fn a_device_in_the_file_of_the_machine_is_nobody_on_this_computer() {
    let (token, odd) = (new_device_token(), new_token());
    let server = Server::on(|path| {
        let commands = sample::seed(path, TimeZone::UTC).unwrap();
        for token in [&token, &odd] {
            let machine = commands.machine();
            let hash = token_hash(token);
            machine
                .add_connection("Laptop", "device", &hash, 1)
                .unwrap();
        }
        drop(commands);
        sample::seed(&path.with_file_name("other.db"), TimeZone::UTC).unwrap()
    });
    let (network, _) = server.open_to_devices();
    let kinds = || {
        let all = kanz_store::connections(&server.commands.machine()).unwrap();
        let all = all.into_iter().map(|one| (one.kind, one.last_used));
        all.collect::<Vec<_>>()
    };
    let never_used = vec![("device".to_owned(), None); 2];
    assert_eq!(kinds(), never_used);
    let version = server.commands.budget().version;
    let wrong = new_device_token();
    let here = |token: &str, method, path, body: &Value| {
        let sent = request(method, path, Some(&bearer(token)), &body.to_string());
        undated(&last_answer(server.connect(another(), server.here()), &sent).1)
    };
    let assign = json!({"category": "Fuel", "add": 1});
    for (method, path) in [
        ("GET", "/v1/overview"),
        ("GET", "/v1/events"),
        ("POST", "/v1/assign"),
        ("GET", "/v1/admin/status"),
    ] {
        let unknown = here(&wrong, method, path, &assign);
        assert!(unknown.starts_with("HTTP/1.1 401 "), "{unknown}");
        for token in [&token, &odd] {
            assert_eq!(here(token, method, path, &assign), unknown, "{path}");
        }
    }
    assert_eq!(server.commands.budget().version, version);
    assert_eq!(kinds(), never_used);
    // On the network it is the one it was made for, when its token has the form of one.
    assert_eq!(asks(&server, network, &token), 200);
    assert_eq!(asks(&server, network, &odd), 401);
}

#[test]
fn a_stream_that_starts_as_its_device_is_revoked_ends_too() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    for round in 0..12 {
        let (id, token) = device(&server.commands, "Laptop");
        let follow = request("GET", "/v1/events", Some(&bearer(&token)), "");
        let from = another();
        thread::scope(|scope| {
            let mut streams = Vec::new();
            for _ in 0..12 {
                let (server, follow) = (&server, &follow);
                streams.push(scope.spawn(move || {
                    let mut stream = Open(server.connect(from, network));
                    let _ = stream.0.write_all(follow.as_bytes());
                    stream
                }));
            }
            // A little later each time, so that it falls in the middle of them.
            thread::sleep(Duration::from_micros(300 * round));
            server.send("DELETE", &format!("/v1/admin/devices/{id}"), &Value::Null);
            let revoked = Instant::now();
            for stream in streams {
                stream.join().unwrap().closes_in();
            }
            // Those that came after it wait for their refusal: 2 seconds at most.
            assert!(revoked.elapsed() < SECOND * 4, "one goes on");
        });
    }
}

/// The first time a device shows its token on a connection, it may have been revoked just before the
/// connection became its own, and then nothing would close it. So it is asked twice.
#[test]
fn a_device_that_is_revoked_as_it_is_let_in_gets_nothing() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let (_, token) = device(&server.commands, "Laptop");
    // The first look notes that the device was used. Here that is the moment in which it is revoked.
    let queue = server.place("queue.db");
    let store = server.commands.store();
    let sql = store.connection();
    sql.execute("ATTACH ?1 AS machine", [queue.to_str().unwrap()])
        .unwrap();
    sql.execute_batch(
        "CREATE TRIGGER machine.now AFTER UPDATE OF last_used ON connections BEGIN
             UPDATE connections SET revoked = 1, token_hash = NULL WHERE id = new.id;
         END;
         DETACH machine;",
    )
    .unwrap();
    drop(store);
    assert!(server.commands.device(&token_hash(&token)).is_some());
    let follow = request("GET", "/v1/events", Some(&bearer(&token)), "");
    let mut stream = Open(server.connect(another(), network));
    assert_eq!(stream.ask(&follow), Some(401));
    assert!(stream.closes_in() < SECOND);
}

/// The 5 seconds of a stranger are for what it sends, and not for what the server does with it.
#[test]
fn a_device_gets_its_answer_however_long_the_look_at_its_token_takes() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let (_, token) = device(&server.commands, "Laptop");
    let get = request("GET", "/v1/overview", Some(&bearer(&token)), "");
    thread::scope(|scope| {
        let busy = server.commands.machine();
        let start = Instant::now();
        let mut stranger = Open(server.connect(another(), network));
        let asks = scope.spawn(|| Open(server.connect(another(), network)).ask(&get));
        stranger.closes_in();
        assert!(start.elapsed() > SECOND * 4, "it had no time to ask");
        // Two of its rounds.
        thread::sleep((SECOND * 11).saturating_sub(start.elapsed()));
        assert!(!asks.is_finished(), "it was closed without a word");
        drop(busy);
        assert_eq!(asks.join().unwrap(), Some(200));
    });
}

/// The look at a token takes a thread too, and one of the places. Without it as many as came would
/// wait for `queue.db`.
#[test]
fn the_look_at_a_token_has_a_place_too() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let tokens = ["Laptop", "Desk"].map(|name| device(&server.commands, name).1);
    let gets = tokens.map(|token| request("GET", "/v1/overview", Some(&bearer(&token)), ""));
    thread::scope(|scope| {
        let busy = server.commands.machine();
        let (tell, told) = std::sync::mpsc::channel();
        let next = || told.recv_timeout(SECOND * 15).unwrap();
        // The first one has 8 places. That takes none from the other one, which has 8 as well.
        for get in &gets {
            for _ in 0..20 {
                let (server, tell) = (&server, tell.clone());
                scope.spawn(move || {
                    let mut open = Open(server.connect(another(), network));
                    let status = open.ask(get);
                    let ended = status == Some(503) && open.closes_in() < SECOND;
                    tell.send((status, ended)).unwrap();
                });
            }
            for _ in 0..12 {
                assert_eq!(next(), (Some(503), true), "it waits, or stays open");
            }
        }
        drop(busy);
        for _ in 0..16 {
            assert_eq!(next(), (Some(200), false));
        }
    });
}

#[test]
fn a_write_that_waits_is_not_made_once_its_sender_is_revoked() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let from = another();
    for kind in ["device", "token", "mcp"] {
        let (id, token, at, revoke) = if kind == "device" {
            let (id, token) = device(&server.commands, "Laptop");
            (id, token, network, "devices")
        } else {
            let made = server.commands.connect(kind, kind).unwrap();
            (made.id, made.token, server.here(), "connections")
        };
        let get = request("GET", "/v1/overview", Some(&bearer(&token)), "");
        let asks = || Open(server.connect(from, at)).ask(&get);
        assert_eq!(asks(), Some(200));
        let body = json!({"category": "Fuel", "add": 1}).to_string();
        let write = request("POST", "/v1/assign", Some(&bearer(&token)), &body);
        let (head, _) = write.split_at(write.len() - body.len());
        let before = server.commands.budget().version;
        thread::scope(|scope| {
            // A long write has the budget.
            let busy = server.commands.store();
            // As many as one device may have at once. Each was let in.
            let writes = if kind == "device" {
                take_every_place(&server, from, at, (head, &body))
            } else {
                let mut writes: Vec<_> = (0..8).map(|_| let_in(&server, from, at, head)).collect();
                for one in &mut writes {
                    one.write_all(body.as_bytes()).unwrap();
                }
                writes
            };
            let owner = scope.spawn(|| {
                let path = format!("/v1/admin/{revoke}/{id}");
                server.send("DELETE", &path, &Value::Null);
            });
            let start = Instant::now();
            loop {
                match asks() {
                    Some(401) => break,
                    // Until it is revoked. A device has no place left.
                    Some(503) if kind == "device" => {}
                    Some(200) if kind != "device" => {}
                    // It was revoked before it had its answer, and its connection is closed then.
                    None if kind == "device" => {}
                    other => panic!("a {kind} is told {other:?}"),
                }
                assert!(
                    start.elapsed() < SECOND * 20,
                    "a {kind} is not out while the budget is busy"
                );
                thread::sleep(SECOND / 100);
            }
            // Time for it to be over, which it may not be.
            thread::sleep(SECOND / 5);
            assert!(
                !owner.is_finished(),
                "the write that runs may be of a {kind}"
            );
            drop(busy);
            owner.join().unwrap();
            for mut one in writes {
                one.set_nonblocking(false).unwrap();
                let mut said = [0; 12];
                match one.read(&mut said).unwrap_or(0) {
                    // Its connection was closed when it was revoked.
                    0 => assert_eq!(kind, "device"),
                    _ => assert_eq!(&said, b"HTTP/1.1 401", "{kind}"),
                }
            }
            // The work goes on without the connection, so it has some time to do harm.
            thread::sleep(SECOND / 2);
            assert_eq!(server.commands.budget().version, before, "{kind}");
        });
    }
}

/// A connection whose request was let in, and whose body is still to come: the server asks for the
/// body only after it has looked at the token.
fn let_in(server: &Server, from: Ipv4Addr, to: SocketAddr, head: &str) -> TcpStream {
    let mut stream = server.connect(from, to);
    let head = head.replacen("\r\n", "\r\nexpect: 100-continue\r\n", 1);
    stream.write_all(head.as_bytes()).unwrap();
    let mut said = [0; 25];
    stream.read_exact(&mut said).unwrap();
    assert_eq!(&said, b"HTTP/1.1 100 Continue\r\n\r\n");
    stream
}

/// Takes every place a device may have, with writes that wait for the budget. There are 8 and nine
/// ask at once, so when one is refused the others have theirs. Nobody else may ask meanwhile: who
/// has a place for a moment would leave it empty.
fn take_every_place(
    server: &Server,
    from: Ipv4Addr,
    to: SocketAddr,
    (head, body): (&str, &str),
) -> Vec<TcpStream> {
    let mut open: Vec<_> = (0..9).map(|_| let_in(server, from, to, head)).collect();
    for stream in &mut open {
        stream.write_all(body.as_bytes()).unwrap();
        stream.set_nonblocking(true).unwrap();
    }
    let start = Instant::now();
    let refused = loop {
        let has_its_answer = |stream: &TcpStream| stream.peek(&mut [0]).is_ok();
        if let Some(refused) = open.iter().position(has_its_answer) {
            break refused;
        }
        assert!(start.elapsed() < SECOND * 20, "none is refused");
        thread::sleep(SECOND / 100);
    };
    let mut refused = open.remove(refused);
    refused.set_nonblocking(false).unwrap();
    let mut said = [0; 12];
    refused.read_exact(&mut said).unwrap();
    assert_eq!(&said, b"HTTP/1.1 503");
    open
}

/// The file is busy from the first write to the last look, so whoever waits for it gets no answer at
/// all. That is what tells them from the others, and no clock.
#[test]
fn work_from_the_network_leaves_room_for_this_computer() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let (_, token) = device(&server.commands, "Laptop");
    let from = another();
    let get = request("GET", "/v1/overview", Some(&bearer(&token)), "");
    let body = json!({"category": "Fuel", "add": 1}).to_string();
    let write_of = |token: &str| request("POST", "/v1/assign", Some(&bearer(token)), &body);
    let write = write_of(&token);
    let ask = |what: &str| last_answer(server.connect(from, network), what);
    let asks_as = |token: &str| ask(&request("GET", "/v1/overview", Some(&bearer(token)), "")).0;
    let [desk, third] = ["Desk", "Third"].map(|name| device(&server.commands, name).1);
    assert_eq!(ask(&get).0, 200);
    // It was let in, and what it sends comes when there is no place left.
    let (head, _) = write.split_at(write.len() - body.len());
    let mut late = Open(let_in(&server, from, network, head));
    let before = server.commands.budget().version;

    let busy = server.commands.store();
    // They leave, and what they asked for goes on and keeps its place.
    drop(take_every_place(&server, from, network, (head, &body)));
    // What does not fit is told so, and to come back. None of it waits here, however much comes.
    for _ in 0..600 {
        let (status, said) = ask(&write);
        assert_eq!(status, 503, "{said}");
        assert!(said.contains(r#""code":"busy""#), "{said}");
        assert!(said.contains("Try again"), "{said}");
    }
    let owners = request("GET", "/v1/overview", Some(&bearer(TOKEN)), "");
    assert_eq!(
        last_answer(server.connect(from, server.here()), &owners).0,
        200
    );
    assert_eq!(late.ask(&body), Some(503));
    // Its connection ends, as when there is no place for the look at its token.
    late.closes_in();
    // Another device is answered all the same.
    for _ in 0..50 {
        assert_eq!(asks_as(&desk), 200);
    }
    // Two of them can have all there is.
    let desks = write_of(&desk);
    let desks = desks.split_at(desks.len() - body.len());
    let open = take_every_place(&server, from, network, desks);
    assert_eq!(asks_as(&third), 503);
    // Somebody without a token is refused before any of it, and takes no place.
    assert_eq!(asks_as(&new_device_token()), 401);
    drop(busy);

    // Only those that had a place are made, and each gives it back.
    let start = Instant::now();
    while asks_as(&third) != 200 || ask(&write).0 != 200 {
        assert!(start.elapsed() < SECOND * 20, "no place was given back");
        thread::sleep(SECOND / 20);
    }
    let made = || server.commands.budget().version - before;
    while made() < 17 {
        assert!(start.elapsed() < SECOND * 20, "only {} are made", made());
        thread::sleep(SECOND / 20);
    }
    thread::sleep(SECOND / 2);
    assert_eq!(made(), 17, "both have 8 places, and one came after them");
    drop(open);

    // One that only listens has no work, however long it stays.
    let follow = request("GET", "/v1/events", Some(&bearer(&token)), "");
    let mut streams: Vec<_> = (0..40)
        .map(|_| Open(server.connect(from, network)))
        .collect();
    for stream in &mut streams {
        assert_eq!(stream.ask(&follow), Some(200));
    }
    assert_eq!(ask(&write).0, 200);
}

/// The lines of the admin log about the network.
fn logged(server: &Server) -> Vec<String> {
    let log = server.get("/v1/admin/log")["entries"].clone();
    let said = log.as_array().unwrap().iter();
    said.map(|one| one["did"].as_str().unwrap().to_owned())
        .filter(|did| did.starts_with("Network: ") && !did.contains(" the device "))
        .collect()
}

#[test]
fn a_flood_of_wrong_tokens_does_not_slow_a_device_at_the_same_address() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let (_, token) = device(&server.commands, "Laptop");
    let get = request("GET", "/v1/overview", Some(&bearer(&token)), "");
    let from = another();
    let over = AtomicBool::new(false);
    let wrong = new_device_token();
    let refused = AtomicU32::new(0);
    thread::scope(|scope| {
        let end = SetsAtTheEnd(&over);
        for _ in 0..12 {
            scope.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    let wrong = request("GET", "/v1/overview", Some(&bearer(&wrong)), "");
                    let (status, _) = last_answer(server.connect(from, network), &wrong);
                    // Without a status it was closed, to make room for another.
                    assert!(matches!(status, 401 | 0), "{status}");
                    refused.fetch_add(u32::from(status == 401), Ordering::Relaxed);
                }
            });
        }
        // And those that say nothing at all: more than there is room for.
        let silent: Vec<_> = (0..100).map(|_| server.connect(from, network)).collect();
        let start = Instant::now();
        while start.elapsed() < SECOND * 3 {
            let asked = Instant::now();
            assert_eq!(Open(server.connect(from, network)).ask(&get), Some(200));
            assert!(asked.elapsed() < SECOND, "{:?}", asked.elapsed());
        }
        drop(end);
        drop(silent);
    });
    // Each of the twelve waited, so there were few. Without the wait it is thousands.
    let refused = refused.load(Ordering::Relaxed);
    assert!((3..100).contains(&refused), "{refused}");
    // One line, however many they were, and no token in it.
    let lines = logged(&server);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Network: refused "), "{lines:?}");
    assert!(lines[0].ends_with(&format!("from {from}")), "{lines:?}");
    assert!(!lines[0].contains("kanz_device_"), "{lines:?}");
}

/// `::ffff:127.0.0.1` is 127.0.0.1 by another name, which is on no list of private addresses. So a
/// connection to it from this computer is to Kanz like one from the internet.
#[test]
fn whoever_comes_from_outside_gets_no_answer_and_the_owner_is_told_once() {
    let server = Server::with_the_sample();
    let listener = tokio::net::TcpListener::bind("[::ffff:127.0.0.1]:0");
    let listener = server.runtime.block_on(listener).unwrap();
    let port = listener.local_addr().unwrap().port();
    server
        .runtime
        .spawn(server.api.clone().serve_devices(listener));
    let at = SocketAddr::from(([127, 0, 0, 1], port));
    let laptop = bearer(&device(&server.commands, "Laptop").1);
    for _ in 0..20 {
        for token in [None, Some(laptop.as_str())] {
            for path in ["/health", "/v1/overview"] {
                let ask = request("GET", path, token, "");
                let answer = last_answer(server.connect([127, 0, 0, 1], at), &ask);
                assert_eq!(answer, (0, String::new()), "{path}");
            }
        }
    }
    let start = Instant::now();
    while logged(&server).is_empty() && start.elapsed() < SECOND * 5 {
        thread::sleep(SECOND / 20);
    }
    thread::sleep(SECOND / 5);
    let lines = logged(&server);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let says = "Network: closed a connection from ::ffff:127.0.0.1, which is not on a private";
    assert!(lines[0].starts_with(says), "{lines:?}");
    assert!(lines[0].contains("open to the internet"), "{lines:?}");
}

#[test]
fn a_connection_that_shows_no_token_is_closed_and_there_is_room_for_few() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let from = another();
    let start = Instant::now();
    let mut silent: Vec<_> = (0..100)
        .map(|_| Open(server.connect(from, network)))
        .collect();
    // One that sends its request a byte at a time, and one that only asks whether Kanz is there.
    let mut slow = server.connect(another(), network);
    let mut asks = Open(server.connect(another(), network));
    let health = request("GET", "/health", None, "");
    let mut sent = 0;
    let mut told = 0;
    while start.elapsed() < SECOND * 9 {
        let byte = b"GET /v1/overview HTTP/1.1\r\n"
            .get(sent)
            .copied()
            .unwrap_or(b'x');
        let goes_on = slow.write_all(&[byte]).is_ok();
        sent += usize::from(goes_on);
        told += usize::from(asks.ask(&health).is_some());
        thread::sleep(SECOND / 5);
        if !goes_on && start.elapsed() > SECOND * 7 {
            break;
        }
    }
    assert!((15..35).contains(&sent), "{sent}");
    assert!((15..35).contains(&told), "{told}");
    // The first 36 had to make room at once, and nobody is left.
    for one in &mut silent {
        assert!(one.closes_in() < SECOND / 2);
    }
    assert_eq!(
        logged(&server),
        Vec::<String>::new(),
        "they showed nothing wrong"
    );
}

#[test]
fn a_device_works_with_the_whole_budget() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let (_, token) = device(&server.commands, "Laptop");
    let send = |path, body: &Value| {
        let request = request("POST", path, Some(&bearer(&token)), &body.to_string());
        let (status, said) = last_answer(server.connect(another(), network), &request);
        assert_eq!(status, 200, "{said}");
        serde_json::from_str::<Value>(said.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    // Over every limit of a script, and longer than the head of a request may be.
    let title = "Long ".repeat(10);
    let splits: Vec<_> = (0..900)
        .map(|_| json!({"category": "Groceries", "amount": 10, "memo": title}))
        .collect();
    let long = json!({"amount": 9000, "account": "Cash", "title": "Shop", "splits": splits});
    assert!(long.to_string().len() > 64 * 1024);
    let made = send("/v1/transactions", &long);
    // It reads in History like any other, and the owner takes it back here.
    let last = server.get("/v1/changes?limit=1")["changes"][0].clone();
    assert_eq!(last["did"], made["did"]);
    let undone = send("/v1/undo", &json!({}));
    assert!(undone["did"].as_str().unwrap().starts_with("Undone: "));

    // A head that is too long is refused before anything else.
    let long = "x".repeat(200 * 1024);
    let request = request(
        "GET",
        &format!("/v1/search?text={long}"),
        Some(&bearer(&token)),
        "",
    );
    let (status, _) = last_answer(server.connect(another(), network), &request);
    assert!(matches!(status, 0 | 414 | 431), "{status}");
}

/// R19: a change that a device made yesterday is of yesterday, and nobody else can say so.
#[test]
fn a_device_says_when_it_made_a_change_and_nobody_else_does() {
    let server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let laptop = device(&server.commands, "Laptop").1;
    let connect = |kind| server.commands.connect(kind, kind).unwrap().token;
    let (assistant, script) = (connect("mcp"), connect("token"));
    let today = server.commands.clock().now();
    let yesterday = today.today.plus_days(-1).unwrap();
    let input = json!({
        "amount": 5, "account": "Cash", "title": "Bakery", "patch": true,
        "made_at": today.at - 86_400, "made_on": yesterday
    });
    let version = server.commands.budget().version;
    let send = |token: &str, path: &str, input: &Value| {
        let request = request("POST", path, Some(&bearer(token)), &input.to_string());
        last_answer(server.connect(another(), network), &request)
    };
    for token in [TOKEN, &assistant, &script] {
        for path in ["/v1/transactions", "/v1/undo", "/v1/redo"] {
            let (status, refused) = server.ask(token, "POST", path, &input);
            assert_eq!(status, 400, "{path}: {refused}");
            let said = refused["message"].as_str().unwrap();
            assert!(said.starts_with("Only another device"), "{path}: {said}");
            // On the network they are nobody.
            assert_eq!(send(token, path, &input).0, 401, "{path}");
        }
    }
    assert_eq!(server.commands.budget().version, version);

    let (status, said) = send(&laptop, "/v1/transactions", &input);
    assert_eq!(status, 200, "{said}");
    let made: Value = serde_json::from_str(said.split_once("\r\n\r\n").unwrap().1).unwrap();
    let spent = made["patch"].as_array().unwrap().iter();
    let mut spent = spent.filter(|one| one["entity"] == "transaction");
    assert_eq!(spent.next().unwrap()["after"]["date"], json!(yesterday));
    let last = server.get("/v1/changes?limit=1")["changes"][0].clone();
    assert_eq!(last["day"], "Today");
    assert_eq!(
        last["made"],
        json!({"date": yesterday, "text": "Made yesterday"})
    );
}

#[test]
fn a_server_that_stops_does_not_wait_for_the_network() {
    let mut server = Server::with_the_sample();
    let (network, served) = server.open_to_devices();
    let (_, token) = device(&server.commands, "Laptop");
    let follow = request("GET", "/v1/events", Some(&bearer(&token)), "");
    let mut stream = Open(server.connect(another(), network));
    assert_eq!(stream.ask(&follow), Some(200));
    let _silent = server.connect(another(), network);
    let mut half = server.connect(another(), network);
    half.write_all(b"POST /v1/undo HTTP/1.1\r\nauthorization: ")
        .unwrap();
    // A device that sent half of what it wants to write.
    let whole = request("POST", "/v1/undo", Some(&bearer(&token)), &" ".repeat(500));
    let (head, body) = whole.split_at(whole.len() - 500);
    // It is let in, so the server has those that came before it too.
    let mut writes = let_in(&server, another(), network, head);
    writes.write_all(&body.as_bytes()[..400]).unwrap();
    let start = Instant::now();
    server.stop();
    assert!(stream.closes_in() < SECOND);
    let ended = async { tokio::time::timeout(SECOND * 10, served).await };
    let ended = server.runtime.block_on(ended);
    ended.expect("it never stopped").unwrap();
    // One that is updated has 5 seconds before it is ended by force.
    assert!(start.elapsed() < SECOND * 4, "{:?}", start.elapsed());
}

/// Nobody can be looked up then, so whoever comes by the network may be a stranger.
#[test]
fn only_the_owner_is_told_why_the_budget_cannot_be_opened() {
    let mut server = Server::with_the_sample();
    let (network, _) = server.open_to_devices();
    let (_, laptop) = device(&server.commands, "Laptop");
    let script = server.commands.connect("Script", "token").unwrap().token;
    let path = server.commands.path().to_owned();
    let elsewhere = tempfile::tempdir().unwrap();
    let elsewhere = sample::seed(&elsewhere.path().join("kanz.db"), TimeZone::UTC).unwrap();
    // The server has the budget alone.
    drop(std::mem::replace(&mut server.commands, Arc::new(elsewhere)));
    let work = move |commands: Commands| {
        let closed = commands.close();
        std::fs::write(&path, "This is no budget.").unwrap();
        ((), closed.open())
    };
    let replaced = server.runtime.block_on(server.api.replace(work));
    replaced.unwrap();

    let ask = |from, to, token: Option<&str>| {
        let bearer = token.map(bearer);
        let get = request("GET", "/v1/overview", bearer.as_deref(), "");
        last_answer(server.connect(from, to), &get)
    };
    let here = Ipv4Addr::LOCALHOST;
    let (status, said) = ask(here, server.here(), Some(TOKEN));
    assert_eq!(status, 500);
    assert!(said.contains("not a database"), "{said}");
    let plain = json!({
        "code": "busy", "message": "Kanz cannot answer this now.", "next": "Try again later.",
    });
    let is_plain = |(status, said): (u16, String)| {
        let (head, body) = said.split_once("\r\n\r\n").unwrap();
        assert_eq!(status, 503);
        assert_eq!(serde_json::from_str::<Value>(body).unwrap(), plain);
        assert!(!head.contains("kanz-opened"), "{head}");
    };
    for token in [None, Some("wrong"), Some(&*script), Some(&*laptop)] {
        is_plain(ask(here, server.here(), token));
    }
    // One address is slowed down as for a wrong token, and no other is.
    let wrong = new_device_token();
    let tokens = [None, Some(&*wrong), Some(&*laptop), Some(TOKEN)];
    for (number, token) in (0..).zip(tokens) {
        let (from, begun) = (Ipv4Addr::new(127, 3, 0, number), Instant::now());
        (0..5).for_each(|_| is_plain(ask(from, network, token)));
        assert!(begun.elapsed() >= Duration::from_millis(750), "{token:?}");
        let (other, begun) = (Ipv4Addr::new(127, 3, 1, number), Instant::now());
        is_plain(ask(other, network, token));
        assert!(begun.elapsed() < Duration::from_millis(250), "{token:?}");
    }
}

/// A body that nobody takes is refused like anything else, and its connection carries the next request.
/// What is after the limit is read too: a client that still sends would not get to the answer.
#[test]
fn a_body_that_is_too_large_is_refused_in_words() {
    let server = Server::with_the_sample();
    let (network, _open) = server.open_to_devices();
    let (_, of_a_device) = device(&server.commands, "Laptop");
    let here = TcpStream::connect(server.here()).unwrap();
    let there = server.connect(Ipv4Addr::LOCALHOST, network);
    let title = |length: usize| {
        json!({"amount": 5, "account": "Cash", "title": "x".repeat(length)}).to_string()
    };
    for (mut stream, token) in [(here, TOKEN), (there, of_a_device.as_str())] {
        let authorization = format!("Bearer {token}");
        let sends = |body: &str| {
            let post = "/v1/transactions";
            request("POST", post, Some(&authorization), body)
        };
        for length in [2 << 20, 5 << 20] {
            stream.write_all(sends(&title(length)).as_bytes()).unwrap();
            let (head, refusal) = next_answer(&mut stream);
            assert!(head.starts_with("HTTP/1.1 413 "), "{head}");
            assert!(head.contains("\r\nkanz-opened: "), "{head}");
            assert_eq!(
                refusal,
                json!({
                    "code": "invalid_input",
                    "message": "This change is larger than the main server takes.",
                    "next": "Make it shorter, or make it in parts.",
                })
            );
        }
        stream.write_all(sends(&title(5)).as_bytes()).unwrap();
        let (head, made) = next_answer(&mut stream);
        assert!(head.starts_with("HTTP/1.1 200 "), "{head} {made}");
    }
}

/// The head and the body of one answer, on a connection that goes on.
fn next_answer(stream: &mut TcpStream) -> (String, Value) {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let length = head.split("content-length: ").nth(1).unwrap();
    let mut body = vec![0; length.split("\r\n").next().unwrap().parse().unwrap()];
    stream.read_exact(&mut body).unwrap();
    (head, serde_json::from_slice(&body).unwrap())
}
