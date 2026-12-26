//! Another budget file takes the place of the one that is served, while clients go on asking.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::{Server, TOKEN};
use jiff::tz::TimeZone;
use kanz_api::Api;
use kanz_commands::{Caller, Clock, Commands, Limit, Limits};
use kanz_core::{Budget, Change, Snapshot};
use kanz_ops::Code;
use kanz_store::{Follows, MainServer};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

fn open(path: &Path) -> Commands {
    let clock = Clock::fixed(TimeZone::UTC, 0);
    clock.set("2026-12-15".parse().unwrap(), 9, 0);
    let limits = Limits {
        scripts: Limit {
            changes_an_hour: None,
            ..Limits::default().scripts
        },
        ..Limits::default()
    };
    Commands::open(path, clock, limits).unwrap()
}

fn done(commands: &Commands, name: &str, input: Value) -> Value {
    commands.call(name, input, Caller::OWNER).unwrap()
}

/// A budget with one category and one account, which has the name of the file.
fn small(path: &Path) -> Commands {
    let commands = open(path);
    let name = path.file_stem().unwrap().to_str().unwrap();
    let account = json!({"name": name, "balance": 10_000});
    done(
        &commands,
        "start_budget",
        json!({"currency": "MAD", "account": account}),
    );
    for (what, name) in [("group", "Daily"), ("category", "Food")] {
        let mut input = json!({"action": "add", "what": what, "name": name});
        if what == "category" {
            input["group"] = json!("Daily");
        }
        done(&commands, "manage_setup", input);
    }
    commands
}

/// A copy of a budget that [`small`] made, as one made offline is, with its account named after it. The
/// history is the same, so a write without `Kanz-Opened` is made on either of them (R53).
fn copy_of(one: &Commands, path: &Path) -> Commands {
    kanz_store::copy_file(one.path(), path).unwrap();
    let copy = open(path);
    assert_eq!(copy.history(), one.history());
    let name = |path: &Path| path.file_stem().unwrap().to_str().unwrap().to_owned();
    let (from, to) = (name(one.path()), name(path));
    let rename = json!({"action": "rename", "what": "account", "target": from, "name": to});
    done(&copy, "manage_setup", rename);
    copy
}

fn spend(title: &str) -> Value {
    json!({"amount": 1, "title": title, "category": "Food"})
}

/// A write that leaves no transaction, so that a file with thousands of them still opens fast.
fn assign(reason: &str) -> Value {
    json!({"category": "Food", "add": 1, "reason": reason})
}

/// How often each reason is in the change log of a file.
fn reasons(commands: &Commands) -> BTreeMap<String, u32> {
    let store = commands.store();
    let sql = "SELECT reason, count(*) FROM changes WHERE reason IS NOT NULL GROUP BY reason";
    let mut found = store.connection().prepare(sql).unwrap();
    let rows = found.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    rows.unwrap().collect::<Result<_, _>>().unwrap()
}

/// How often each title is in the transactions of a file.
fn titles(commands: &Commands) -> BTreeMap<String, u32> {
    let whole: Value =
        serde_json::from_slice(&kanz_commands::export::json(commands).unwrap()).unwrap();
    let mut titles = BTreeMap::new();
    for one in whole["transactions"].as_array().unwrap() {
        let title = one["title"].as_str().unwrap_or_default().to_owned();
        *titles.entry(title).or_default() += 1;
    }
    titles
}

/// What this process has open of a file, with what SQLite keeps beside it.
fn open_files(path: &Path) -> Vec<String> {
    let path = path.canonicalize().unwrap().display().to_string();
    std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|file| std::fs::read_link(file.ok()?.path()).ok())
        .map(|file| file.display().to_string())
        .filter(|file| file.starts_with(&path))
        .collect()
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        thread::sleep(Duration::from_millis(2));
    }
}

/// What a client that follows holds: the snapshot, then every change, then the snapshot again when
/// it is told to. It ends on the change that says `last`.
fn followed(server: &Server, heard: &AtomicBool, last: &str) -> Budget {
    let mut restarts = 0;
    loop {
        let (start, opened) = server.snapshot();
        let snapshot: Snapshot = serde_json::from_value(start["snapshot"].clone()).unwrap();
        let mut budget = Budget::from(snapshot);
        budget.version = start["version"].as_u64().unwrap();
        for event in server.follow_from(budget.version, &opened) {
            if event.name == "restart" {
                restarts += 1;
                continue;
            }
            assert_eq!(event.name, "change");
            assert_eq!(event.id, Some(budget.version + 1), "a version is missing");
            let patch: Vec<Change> = serde_json::from_value(event.data["patch"].clone()).unwrap();
            budget.apply(&patch).unwrap();
            budget.version += 1;
            let did = event.data["did"].as_str().unwrap();
            if did.contains("Are you there") {
                heard.store(true, Ordering::Relaxed);
            }
            if did.contains(last) {
                assert!(restarts > 0, "it was never told to start again");
                return budget;
            }
        }
    }
}

const SWAPS: usize = 1000;

#[test]
fn a_thousand_swaps_lose_no_write_and_give_no_error() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    let paths = [server.place("one.db"), server.place("two.db")];
    drop(copy_of(&server.commands, &paths[1]));
    let app = server.commands.connect("Script", "token").unwrap().token;

    let over = AtomicBool::new(false);
    let heard = AtomicBool::new(false);
    let going = || !over.load(Ordering::Relaxed);
    let (written, by_app, held) = thread::scope(|scope| {
        let client = scope.spawn(|| followed(&server, &heard, "The last one"));
        let writers: Vec<_> = (0..3)
            .map(|writer| {
                let (server, going) = (&server, &going);
                scope.spawn(move || {
                    let mut written = Vec::new();
                    while going() {
                        let title = format!("Shop {writer} {}", written.len());
                        server.send("POST", "/v1/assign", &assign(&title));
                        written.push(title);
                    }
                    written
                })
            })
            .collect();
        for path in ["/v1/months/current", "/v1/transactions?text=shop"] {
            let (server, going) = (&server, &going);
            scope.spawn(move || {
                while going() {
                    server.get(path);
                }
            });
        }
        // The machine knows it, whichever file is served (R3).
        let app = scope.spawn(|| {
            let mut written = Vec::new();
            while going() {
                let (status, setup) = server.ask(&app, "GET", "/v1/setup", &Value::Null);
                assert_eq!(status, 200, "{setup}");
                let title = format!("App {}", written.len());
                let (status, answer) = server.ask(&app, "POST", "/v1/assign", &assign(&title));
                assert_eq!(status, 200, "{answer}");
                written.push(title);
            }
            written
        });

        // What went wrong in one is told once all have ended, or the test would hang.
        let swapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for turn in 1..=SWAPS {
                let next = Arc::new(open(&paths[turn % 2]));
                server.swap(next).unwrap();
            }
        }));
        over.store(true, Ordering::Relaxed);
        let writers: Vec<_> = writers.into_iter().map(|writer| writer.join()).collect();
        let app = app.join();
        until("the client follows the last file", || {
            server.send("POST", "/v1/transactions", &spend("Are you there"));
            client.is_finished() || heard.load(Ordering::Relaxed)
        });
        server.send("POST", "/v1/transactions", &spend("The last one"));
        let held = client.join().unwrap();
        swapped.unwrap();
        let written: Vec<_> = writers.into_iter().flat_map(Result::unwrap).collect();
        (written, app.unwrap(), held)
    });

    // An even number of swaps ends where it began, on a file that was opened again.
    let (end, _) = server.snapshot();
    let mut now =
        Budget::from(serde_json::from_value::<Snapshot>(end["snapshot"].clone()).unwrap());
    now.version = end["version"].as_u64().unwrap();
    assert_eq!(held, now);

    server.swap(Arc::new(open(&paths[1]))).unwrap();
    let one = open(&paths[0]);
    server
        .swap(Arc::new(small(&server.place("three.db"))))
        .unwrap();
    let two = open(&paths[1]);
    assert_eq!(one.check().unwrap(), Vec::<String>::new());
    assert_eq!(two.check().unwrap(), Vec::<String>::new());
    let (one, two) = (reasons(&one), reasons(&two));
    let in_both = |title: &String| {
        one.get(title).copied().unwrap_or(0) + two.get(title).copied().unwrap_or(0)
    };
    println!("{} writes, {} of the app", written.len(), by_app.len());
    for title in written.iter().chain(&by_app) {
        assert_eq!(in_both(title), 1, "{title}");
    }
    let shops: BTreeSet<_> = one.keys().chain(two.keys()).collect();
    let shops = shops
        .iter()
        .filter(|title| title.starts_with("Shop"))
        .count();
    assert_eq!(
        shops,
        written.len(),
        "one was written that was not answered"
    );
    for file in [&one, &two] {
        assert!(
            file.keys().any(|title| title.starts_with("Shop")),
            "all went to one file"
        );
    }
}

#[test]
fn a_client_that_follows_starts_again_on_the_new_file() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    // The same changes up to a version, then others in each: a copy that was changed offline.
    let copy = server.place("copy.db");
    kanz_store::copy_file(server.commands.path(), &copy).unwrap();
    let copy = Arc::new(open(&copy));
    done(&copy, "add_transaction", spend("On the copy"));
    server.send("POST", "/v1/transactions", &spend("On the first"));
    let (start, opened) = server.snapshot();
    let version = start["version"].as_u64().unwrap();
    assert_eq!(version, copy.budget().version);

    let mut events = server.follow_from(version, &opened);
    server.send("POST", "/v1/transactions", &spend("Before the swap"));
    server.swap(Arc::clone(&copy)).unwrap();
    // The first file is still open here. What happens in it is for nobody.
    done(&server.commands, "add_transaction", spend("After the swap"));
    server.send("POST", "/v1/transactions", &spend("On the copy too"));
    let mut told = Vec::new();
    for event in events.by_ref() {
        told.push(event.data["did"].as_str().unwrap_or(&event.name).to_owned());
    }
    assert_eq!(told.pop().unwrap(), "restart");
    assert!(
        told.len() <= 1 && told.iter().all(|did| did.contains("Before the swap")),
        "{told:?}"
    );

    // One that was away has a version that both files have, of the wrong one.
    let mut late = server.follow_from(version, &opened);
    assert_eq!(late.next().unwrap().name, "restart");
    assert_eq!(late.next(), None);

    let (start, opened) = server.snapshot();
    let snapshot: Snapshot = serde_json::from_value(start["snapshot"].clone()).unwrap();
    let mut budget = Budget::from(snapshot);
    budget.version = start["version"].as_u64().unwrap();
    assert_eq!(budget, *copy.budget());
    let mut events = server.follow_from(budget.version, &opened);
    server.send("POST", "/v1/transactions", &spend("Heard"));
    let event = events.next().unwrap();
    assert_eq!(event.id, Some(budget.version + 1));
    assert!(event.data["did"].as_str().unwrap().contains("Heard"));
}

#[test]
fn a_file_that_was_served_before_is_followed_again() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    // Kept open by whoever swaps.
    let two = Arc::new(small(&server.place("two.db")));
    server.swap(Arc::clone(&two)).unwrap();
    server.swap(Arc::clone(&server.commands)).unwrap();
    let mut events = server.follow(None);
    done(&two, "add_transaction", spend("In two"));
    server.send("POST", "/v1/transactions", &spend("In one"));
    let event = events.next().unwrap();
    assert!(event.data["did"].as_str().unwrap().contains("In one"));
}

#[test]
fn no_file_stays_open_after_a_swap() {
    let mut server = Server::on(|path| small(&path.with_file_name("one.db")));
    let one = server.place("one.db");
    // Only the server has it.
    server.commands = Arc::new(small(&server.place("other.db")));
    let _events = server.follow(None);
    for path in ["/v1/months/current", "/v1/transactions", "/v1/admin/status"] {
        server.get(path);
    }
    server.send("POST", "/v1/transactions", &spend("One"));
    assert!(!open_files(&one).is_empty());

    let two = server.place("two.db");
    server.swap(Arc::new(small(&two))).unwrap();
    assert_eq!(open_files(&one), Vec::<String>::new());
    // SQLite has moved its log into the file, which is whole by itself.
    assert!(!server.place("one.db-wal").exists());
    assert_eq!(titles(&open(&one)).get("One"), Some(&1));

    server.get("/v1/transactions");
    server.swap(Arc::new(open(&one))).unwrap();
    assert_eq!(open_files(&two), Vec::<String>::new());
}

#[test]
fn a_swap_waits_for_the_write_before_it_and_no_read_waits() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    let two = Arc::new(copy_of(&server.commands, &server.place("two.db")));
    let flag = || Arc::new(AtomicBool::new(false));
    let (swapped, second_done) = (flag(), flag());
    let accounts = || server.get("/v1/setup")["accounts"][0]["name"].clone();
    thread::scope(|scope| {
        // A write that is slow: the file is held under it.
        let slow = server.commands.store();
        let first = scope.spawn(|| server.send("POST", "/v1/transactions", &spend("First")));
        thread::sleep(Duration::from_millis(100));

        // One that is given up while it waits changes nothing, and lets go of the writes.
        let api = server.api.clone();
        let next = Arc::clone(&two);
        let given_up = server
            .runtime
            .spawn(async move { api.swap(|_| Ok(next)).await });
        thread::sleep(Duration::from_millis(100));
        given_up.abort();
        assert!(
            server
                .runtime
                .block_on(given_up)
                .unwrap_err()
                .is_cancelled()
        );

        let (api, next, told) = (server.api.clone(), Arc::clone(&two), Arc::clone(&swapped));
        let swap = server.runtime.spawn(async move {
            api.swap(|_| Ok(next)).await.unwrap();
            told.store(true, Ordering::Relaxed);
        });
        thread::sleep(Duration::from_millis(100));
        let second = scope.spawn(|| {
            server.send("POST", "/v1/transactions", &spend("Second"));
            second_done.store(true, Ordering::Relaxed);
        });
        thread::sleep(Duration::from_millis(100));
        // Reads go on meanwhile, on the old file.
        for _ in 0..20 {
            assert_eq!(accounts(), "one");
        }
        assert!(!swapped.load(Ordering::Relaxed));
        assert!(!second_done.load(Ordering::Relaxed));

        drop(slow);
        first.join().unwrap();
        second.join().unwrap();
        server.runtime.block_on(swap).unwrap();
    });
    assert_eq!(accounts(), "two");
    let (one, two) = (titles(&server.commands), titles(&two));
    assert_eq!((one.get("First"), one.get("Second")), (Some(&1), None));
    assert_eq!((two.get("First"), two.get("Second")), (None, Some(&1)));
}

/// Swaps beside the test. The flag is set when the swap has returned.
fn swap_beside(server: &Server, next: &Arc<Commands>) -> (JoinHandle<()>, Arc<AtomicBool>) {
    let returned = Arc::new(AtomicBool::new(false));
    let (api, next, told) = (server.api.clone(), Arc::clone(next), Arc::clone(&returned));
    let swap = server.runtime.spawn(async move {
        api.swap(|_| Ok(next)).await.unwrap();
        told.store(true, Ordering::Relaxed);
    });
    (swap, returned)
}

fn served(server: &Server) -> Value {
    server.get("/v1/setup")["accounts"][0]["name"].clone()
}

#[test]
fn a_write_whose_client_is_gone_still_ends_before_the_swap() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    let two = Arc::new(small(&server.place("two.db")));
    let slow = server.commands.store();
    let body = spend("Nobody waits").to_string();
    let mut client = TcpStream::connect(server.url.strip_prefix("http://").unwrap()).unwrap();
    let request = format!(
        "POST /v1/transactions HTTP/1.1\r\nhost: kanz\r\nauthorization: Bearer {TOKEN}\r\n\
         content-length: {}\r\n\r\n{body}",
        body.len()
    );
    client.write_all(request.as_bytes()).unwrap();
    thread::sleep(Duration::from_millis(100));
    drop(client);
    thread::sleep(Duration::from_millis(100));

    let (swap, returned) = swap_beside(&server, &two);
    thread::sleep(Duration::from_millis(200));
    // The new file would answer already if the swap had not waited.
    assert_eq!(served(&server), "one");
    assert!(!returned.load(Ordering::Relaxed));
    drop(slow);
    server.runtime.block_on(swap).unwrap();
    assert_eq!(served(&server), "two");
    assert_eq!(titles(&server.commands).get("Nobody waits"), Some(&1));
}

#[test]
fn a_swap_returns_when_the_last_reader_has_left_the_old_file() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    let two = Arc::new(small(&server.place("two.db")));
    thread::scope(|scope| {
        // What a change would undo is looked up with the file held.
        let slow = server.commands.store();
        let reader = scope.spawn(|| server.get("/v1/changes/1"));
        thread::sleep(Duration::from_millis(100));
        let (swap, returned) = swap_beside(&server, &two);
        until("the new file is served", || served(&server) == "two");
        thread::sleep(Duration::from_millis(100));
        assert!(!returned.load(Ordering::Relaxed));
        assert!(!reader.is_finished());
        drop(slow);
        reader.join().unwrap();
        server.runtime.block_on(swap).unwrap();
    });
}

/// The clock of the server runs ahead whenever nothing is done, so the test does not wait.
#[tokio::test(start_paused = true)]
async fn the_daily_work_is_done_for_the_new_file_too() {
    let folder = tempfile::tempdir().unwrap();
    let place = |name: &str| {
        let own = folder.path().join(name);
        std::fs::create_dir(&own).unwrap();
        own.join("kanz.db")
    };
    let backup = |path: &Path| path.with_file_name("backups/kanz-2026-12-15.db");
    let (one, two) = (place("one"), place("two"));
    let api = Api::new(Arc::new(small(&one)), TOKEN.to_owned());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let serving = tokio::spawn(api.clone().serve(listener, std::future::pending()));
    let a_while = || tokio::time::sleep(Duration::from_secs(60));
    a_while().await;
    assert!(backup(&one).exists());

    // It is the same day, and the work of the first file is done.
    let next = Arc::new(small(&two));
    api.swap(|_| Ok(next)).await.unwrap();
    a_while().await;
    assert!(backup(&two).exists());
    serving.abort();
}

/// Sends the head of a request, swaps, does `then`, and sends the body. The answer is the whole of
/// it.
fn slow(
    server: &Server,
    next: &Arc<Commands>,
    then: impl FnOnce(),
    token: &str,
    path: &str,
    body: &Value,
) -> String {
    let body = body.to_string();
    let mut connection = TcpStream::connect(server.url.strip_prefix("http://").unwrap()).unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nhost: kanz\r\nauthorization: Bearer {token}\r\n\
         connection: close\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    connection.write_all(head.as_bytes()).unwrap();
    thread::sleep(Duration::from_millis(100));
    let api = server.api.clone();
    let next = Arc::clone(next);
    server.runtime.block_on(async move {
        let swap = api.swap(|_| Ok(next));
        tokio::time::timeout(Duration::from_secs(10), swap)
            .await
            .expect("the swap waits for a body")
            .unwrap();
    });
    then();
    connection.write_all(body.as_bytes()).unwrap();
    let mut answer = String::new();
    connection.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn a_request_that_is_slow_to_come_holds_up_nothing() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    let two = Arc::new(copy_of(&server.commands, &server.place("two.db")));
    let answer = slow(
        &server,
        &two,
        || (),
        TOKEN,
        "/v1/transactions",
        &spend("Slow"),
    );
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    assert_eq!(titles(&two).get("Slow"), Some(&1));
    assert_eq!(titles(&server.commands).get("Slow"), None);
}

#[test]
fn a_swap_that_fails_leaves_the_file_that_was_served() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    let mut events = server.follow(None);
    let refused = |next: Commands| {
        let problem = server.swap(Arc::new(next)).unwrap_err();
        assert!(problem.message.ends_with('.'), "{}", problem.message);
        problem.code
    };
    // The same file by another name.
    let link = server.place("link.db");
    std::os::unix::fs::symlink(server.commands.path(), &link).unwrap();
    assert_eq!(refused(open(&link)), Code::Refused);
    // One that is gone.
    let gone = small(&server.place("gone.db"));
    std::fs::remove_file(gone.path()).unwrap();
    assert_eq!(refused(gone), Code::Refused);
    // One that cannot be read any more.
    let broken = small(&server.place("broken.db"));
    broken
        .store()
        .connection()
        .execute_batch("DROP TABLE application_rows; DROP TABLE applications;")
        .unwrap();
    refused(broken);

    let version = server.commands.budget().version;
    server.send("POST", "/v1/transactions", &spend("Still here"));
    let event = events.next().unwrap();
    assert_eq!(
        (event.name.as_str(), event.id),
        ("change", Some(version + 1))
    );
    assert_eq!(titles(&server.commands).get("Still here"), Some(&1));
}

/// The apps are those of the machine, whichever file is served (R3).
#[test]
fn a_connected_app_gets_in_whichever_file_is_served() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    let first = server.commands.connect("First", "token").unwrap();
    let copy = server.place("copy.db");
    kanz_store::copy_file(server.commands.path(), &copy).unwrap();
    let asks = |token: &str| server.ask(token, "GET", "/v1/setup", &Value::Null).0;
    let later = server.commands.connect("Later", "token").unwrap();
    assert_eq!((asks(&first.token), asks(&later.token)), (200, 200));
    server.swap(Arc::new(open(&copy))).unwrap();
    assert_eq!((asks(&first.token), asks(&later.token)), (200, 200));
    assert_eq!(asks(TOKEN), 200);

    // One that is let out while the copy is served does not come back with the first file.
    let path = format!("/v1/admin/connections/{}", first.id);
    server.send("DELETE", &path, &json!({}));
    assert_eq!((asks(&first.token), asks(&later.token)), (401, 200));
    server.swap(Arc::new(open(server.commands.path()))).unwrap();
    assert_eq!((asks(&first.token), asks(&later.token)), (401, 200));
}

/// Whether an app is let in is asked again when the work starts, of the machine.
#[test]
fn an_app_that_is_let_out_while_its_request_comes_in_does_nothing() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    let assistant = server.commands.connect("Assistant", "mcp").unwrap();
    let copy = |name: &str| {
        let path = server.place(name);
        kanz_store::copy_file(server.commands.path(), &path).unwrap();
        Arc::new(open(&path))
    };
    let asks = |next: &Arc<Commands>, then: &dyn Fn()| {
        let path = "/v1/admin/connections";
        let body = json!({"name": "New"});
        slow(&server, next, then, &assistant.token, path, &body)
    };
    let connected = || {
        kanz_store::connections(&server.commands.machine())
            .unwrap()
            .len()
    };
    let answer = asks(&copy("still.db"), &|| ());
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    assert_eq!(connected(), 2);
    let next = copy("next.db");
    let answer = asks(&next, &|| {
        next.machine().revoke_connection(assistant.id, 1).unwrap();
    });
    assert!(answer.starts_with("HTTP/1.1 401 "), "{answer}");
    assert_eq!(connected(), 2);
}

/// Each export is of the file that is served, and the log of the machine has all of them (R3).
#[test]
fn an_export_is_of_the_file_that_is_served() {
    let server = Server::on(|path| small(&path.with_file_name("one.db")));
    let two = Arc::new(small(&server.place("two.db")));
    let exports = || {
        let sent = server.get("/v1/admin/export");
        let written = server.send("POST", "/v1/admin/export", &json!({"format": "json"}));
        let path = written["file"].as_str().unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        [sent, written].map(|whole| whole["accounts"][0]["name"].clone())
    };
    // The daily check of the books is logged too, a moment after a file is opened.
    let logged = || {
        let log = server.get("/v1/admin/log");
        let entries = log["entries"].as_array().unwrap().iter();
        entries
            .filter(|entry| entry["did"].as_str().unwrap().starts_with("Exported"))
            .count()
    };
    assert_eq!(exports(), ["one", "one"]);
    assert_eq!(logged(), 2);
    server.swap(Arc::clone(&two)).unwrap();
    assert_eq!(exports(), ["two", "two"]);
    assert_eq!(logged(), 4);
}

/// A swap holds back what is no `GET`, so a `GET` must be a read.
#[test]
fn what_changes_the_budget_is_no_get() {
    let own = kanz_commands::admin::ADMIN.iter().map(|one| one.definition);
    let all = kanz_commands::ALL.iter().map(|one| one.definition);
    for one in all.chain(own) {
        let reads = one.kind == kanz_ops::Kind::Read;
        assert_eq!(reads, one.method == kanz_ops::Method::Get, "{}", one.name);
    }
}

/// R5: a copy makes no backup, and is a main server on the day it leaves. The clock of the server runs
/// ahead whenever nothing is done.
#[tokio::test(start_paused = true)]
async fn a_copy_that_leaves_backs_up_on_that_day() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanz.db");
    let commands = Arc::new(small(&path));
    let follows = Follows {
        main: MainServer {
            address: "http://127.0.0.1:1".to_owned(),
            token: "of the device".to_owned(),
        },
        last: commands.holds().unwrap().last,
    };
    assert!(commands.follow_main(&follows, 0, "Connected").unwrap());
    let api = Api::new(Arc::clone(&commands), TOKEN.to_owned());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let serving = tokio::spawn(api.serve(listener, std::future::pending()));
    let a_while = || tokio::time::sleep(Duration::from_secs(60));
    a_while().await;
    assert!(!path.with_file_name("backups").exists());
    commands.leave_main("Disconnected").unwrap();
    a_while().await;
    assert!(
        path.with_file_name("backups/kanz-2026-12-15.db").exists(),
        "it waits for the next day"
    );
    serving.abort();
}
