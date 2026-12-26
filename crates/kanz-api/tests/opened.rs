//! A write stays with the budget file it was made for, whatever takes its place in the meantime. The
//! rules are those of `docs/architecture/sync.md`.

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use common::{Heard, Server, TOKEN, device, last_answer, request};
use jiff::tz::TimeZone;
use kanz_commands::{Caller, Clock, Commands, Limits, restore};
use kanz_core::Id;
use serde_json::{Value, json};

fn clock() -> Clock {
    let clock = Clock::fixed(TimeZone::UTC, 0);
    clock.set("2026-12-15".parse().unwrap(), 9, 0);
    clock
}

fn open(path: &Path) -> Commands {
    Commands::open(path, clock(), Limits::default()).unwrap()
}

fn done(commands: &Commands, name: &str, input: Value) -> Value {
    commands.call(name, input, Caller::OWNER).unwrap()
}

/// A budget with these categories, which get their numbers in this order.
fn budget(path: &Path, categories: &[&str]) -> Commands {
    let commands = open(path);
    let account = json!({"name": "Current", "balance": 10_000});
    let start = json!({"currency": "MAD", "account": account});
    done(&commands, "start_budget", start);
    let group = json!({"action": "add", "what": "group", "name": "Daily"});
    done(&commands, "manage_setup", group);
    for name in categories {
        let add = json!({"action": "add", "what": "category", "name": name, "group": "Daily"});
        done(&commands, "manage_setup", add);
    }
    commands
}

const ONE: [&str; 6] = ["Rent", "Food", "Fun", "Health", "Gifts", "Books"];
const TWO: [&str; 6] = ["Garden", "Bikes", "Trips", "Tools", "Music", "Films"];

fn server() -> Server {
    Server::on(|path| budget(path, &ONE))
}

/// Another budget. Category 5 is there too, and is another one.
fn another(server: &Server) -> Arc<Commands> {
    let two = budget(&server.place("two.db"), &TWO);
    let name = |commands: &Commands| commands.budget().category(5).unwrap().name.clone();
    assert_ne!(name(&server.commands), name(&two));
    assert_ne!(server.commands.history(), two.history());
    Arc::new(two)
}

/// What a copy works on by itself: the budget as it is now, in a file of its own.
fn copy(server: &Server, name: &str) -> Arc<Commands> {
    let path = server.place(name);
    kanz_store::copy_file(server.commands.path(), &path).unwrap();
    let copy = open(&path);
    assert_eq!(copy.history(), server.commands.history());
    Arc::new(copy)
}

/// What is assigned to a category this month.
fn assigned(commands: &Commands, category: Id) -> i64 {
    let month = "2026-12".parse().unwrap();
    let budget = commands.budget();
    budget.category_month(category, month).assigned.milli() / 1000
}

fn assign(amount: i64) -> Value {
    json!({"category": 5, "amount": amount})
}

/// The same input with other fields.
fn with(mut input: Value, fields: Value) -> Value {
    let Value::Object(fields) = fields else {
        panic!("{fields} are no fields")
    };
    input.as_object_mut().unwrap().extend(fields);
    input
}

/// Writes for the file that `opened` names.
fn write(server: &Server, opened: &str, path: &str, input: &Value) -> Heard {
    server.ask_of(&[opened.as_bytes()], "POST", path, input)
}

fn is_made(heard: &Heard) {
    assert_eq!(heard.status, 200, "{heard:?}");
}

/// Refused because the budget is another one, with what to do.
fn is_replaced(heard: &Heard) {
    is_stale(heard);
    let message = heard.body["message"].as_str().unwrap();
    assert!(message.contains("replaced"), "{heard:?}");
    assert!(heard.body["next"].is_string(), "{heard:?}");
}

fn is_stale(heard: &Heard) {
    assert_eq!(heard.status, 409, "{heard:?}");
    assert_eq!(heard.body["code"], "stale", "{heard:?}");
}

fn first(opened: &str) -> &str {
    opened.split_once('-').unwrap().0
}

#[test]
fn every_answer_says_which_file_it_is_of() {
    // R49, R50
    let server = server();
    let (_, opened) = server.snapshot();
    assert_eq!(first(&opened), server.commands.history());
    let version = server.commands.budget().version;
    let dry = with(assign(1), json!({"dry_run": true}));
    let stale = with(assign(3), json!({"based_on": version}));
    for (method, path, body, status) in [
        ("GET", "/v1/setup", &Value::Null, 200),
        ("GET", "/v1/transactions", &Value::Null, 200),
        ("GET", "/v1/categories/Nothing", &Value::Null, 404),
        ("GET", "/v1/admin/status", &Value::Null, 200),
        ("POST", "/v1/assign", &dry, 200),
        ("POST", "/v1/assign", &assign(2), 200),
        ("POST", "/v1/assign", &stale, 409),
        ("POST", "/v1/assign", &json!({"nonsense": 1}), 400),
    ] {
        let heard = server.ask_of(&[], method, path, body);
        assert_eq!(heard.status, status, "{method} {path} {body}: {heard:?}");
        assert_eq!(heard.opened.as_ref(), Some(&opened), "{method} {path}");
    }

    let copy = copy(&server, "copy.db");
    server.swap(copy).unwrap();
    let of_the_copy = server.ask_of(&[], "GET", "/v1/setup", &Value::Null).opened;
    let of_the_copy = of_the_copy.unwrap();
    assert_eq!(first(&of_the_copy), first(&opened));
    assert_ne!(of_the_copy, opened);
    server.swap(another(&server)).unwrap();
    assert_ne!(first(&server.snapshot().1), first(&opened));
}

/// Runs `then` while a swap to `next` waits for a write that has the file. Gives back what `then` gave.
fn behind_a_swap<T: Send>(
    server: &Server,
    next: &Arc<Commands>,
    then: impl FnOnce() -> T + Send,
) -> T {
    thread::scope(|scope| {
        let slow = server.commands.store();
        let before = scope.spawn(|| server.send("POST", "/v1/assign", &assign(1)));
        thread::sleep(Duration::from_millis(100));
        let (api, next) = (server.api.clone(), Arc::clone(next));
        let swap = server
            .runtime
            .spawn(async move { api.swap(|_| Ok(next)).await });
        thread::sleep(Duration::from_millis(100));
        let behind = scope.spawn(then);
        thread::sleep(Duration::from_millis(200));
        assert!(!behind.is_finished(), "it did not wait");
        drop(slow);
        before.join().unwrap();
        server.runtime.block_on(swap).unwrap().unwrap();
        behind.join().unwrap()
    })
}

#[test]
fn a_write_that_waits_behind_a_swap_never_changes_another_category() {
    // R49, R53
    for says_which in [false, true] {
        let server = server();
        let two = another(&server);
        let (_, opened) = server.snapshot();
        let says: Vec<&[u8]> = says_which
            .then_some(opened.as_bytes())
            .into_iter()
            .collect();
        let heard = behind_a_swap(&server, &two, || {
            server.ask_of(&says, "POST", "/v1/assign", &assign(77))
        });
        is_replaced(&heard);
        assert_eq!(heard.opened, Some(server.snapshot().1));
        assert_eq!(assigned(&two, 5), 0);
        // The one before the swap is where it was asked for, and the other one nowhere.
        assert_eq!(assigned(&server.commands, 5), 1);
    }
}

#[test]
fn a_write_that_waits_behind_a_swap_to_a_copy_is_made_there() {
    // R49, R52, R53
    for says_which in [false, true] {
        let server = server();
        let copy = copy(&server, "copy.db");
        let (_, opened) = server.snapshot();
        let says: Vec<&[u8]> = says_which
            .then_some(opened.as_bytes())
            .into_iter()
            .collect();
        let heard = behind_a_swap(&server, &copy, || {
            server.ask_of(&says, "POST", "/v1/assign", &assign(77))
        });
        is_made(&heard);
        assert_eq!((assigned(&copy, 5), assigned(&server.commands, 5)), (77, 1));
    }
}

#[test]
fn a_file_is_swapped_between_a_form_and_its_write() {
    // R49, each row that a server without a queue has.
    let server = server();
    let (start, opened) = server.snapshot();
    let form = |input| with(input, json!({"based_on": start["version"]}));
    let copy = copy(&server, "copy.db");
    // Somebody changes another category there, which is no reason to refuse.
    done(&copy, "assign", json!({"category": 6, "amount": 9}));
    server.swap(Arc::clone(&copy)).unwrap();
    is_made(&write(&server, &opened, "/v1/assign", &form(assign(40))));
    // And then this one.
    let heard = write(&server, &opened, "/v1/assign", &form(assign(50)));
    is_stale(&heard);
    assert_eq!(heard.body["changes"].as_array().unwrap().len(), 1);
    assert_eq!(assigned(&copy, 5), 40);

    let two = another(&server);
    server.swap(Arc::clone(&two)).unwrap();
    let version = two.budget().version;
    let spend = json!({"amount": 5, "title": "Market", "category": 5});
    for (path, input) in [
        ("/v1/assign", form(assign(60))),
        ("/v1/assign", assign(60)),
        ("/v1/transactions", spend),
        ("/v1/assign", with(assign(60), json!({"dry_run": true}))),
        ("/v1/undo", json!({})),
        ("/v1/undo", json!({"change": 3})),
        ("/v1/redo", json!({})),
    ] {
        is_replaced(&write(&server, &opened, path, &input));
    }
    assert_eq!(two.budget().version, version);

    // Whoever looks at it again does it with what they see then.
    let (start, opened) = server.snapshot();
    let form = with(assign(60), json!({"based_on": start["version"]}));
    is_made(&write(&server, &opened, "/v1/assign", &form));
    assert_eq!(assigned(&two, 5), 60);
}

#[test]
fn a_retry_after_a_swap_gets_the_first_answer_and_is_saved_once() {
    // R13
    let server = server();
    let (_, opened) = server.snapshot();
    let once = with(assign(40), json!({"idempotency_key": "a", "patch": true}));
    let copy = copy(&server, "copy.db");
    let made = write(&server, &opened, "/v1/assign", &once);
    is_made(&made);
    assert_eq!(made.opened.as_ref(), Some(&opened));
    let two = another(&server);

    for next in [&copy, &two] {
        let version = next.budget().version;
        server.swap(Arc::clone(next)).unwrap();
        for says in [&[opened.as_bytes()][..], &[]] {
            let again = server.ask_of(says, "POST", "/v1/assign", &once);
            is_made(&again);
            assert_eq!(again.body["change"], made.body["change"]);
            assert_eq!(again.body["version"], made.body["version"]);
            // Its version is none of the file that is served, and it says so (R51).
            let of = again.opened.unwrap();
            assert!(of.ends_with("-before"), "{of}");
        }
        assert_eq!(next.budget().version, version);
        // The key of another write is refused as before.
        let other = with(once.clone(), json!({"amount": 41}));
        let heard = write(&server, &opened, "/v1/assign", &other);
        assert_ne!(heard.status, 200);
        assert_ne!(heard.body["code"], "stale", "{heard:?}");
    }

    // One that was made on the copy is found there.
    server.swap(Arc::new(open(server.commands.path()))).unwrap();
    server.swap(Arc::new(open(copy.path()))).unwrap();
    let (_, opened) = server.snapshot();
    let there = with(assign(50), json!({"idempotency_key": "b"}));
    let made = write(&server, &opened, "/v1/assign", &there);
    let again = write(&server, &opened, "/v1/assign", &there);
    assert_eq!(made.body, again.body);
    assert_eq!(
        (made.opened, again.opened),
        (Some(opened.clone()), Some(opened))
    );
}

#[test]
fn a_retry_that_waits_for_the_first_try_and_a_swap_finds_it() {
    // R13
    let server = server();
    let (_, opened) = server.snapshot();
    let once = with(assign(40), json!({"idempotency_key": "a"}));
    let two = another(&server);
    let (made, again) = thread::scope(|scope| {
        let slow = server.commands.store();
        let made = scope.spawn(|| write(&server, &opened, "/v1/assign", &once));
        thread::sleep(Duration::from_millis(100));
        let (api, next) = (server.api.clone(), Arc::clone(&two));
        let swap = server
            .runtime
            .spawn(async move { api.swap(|_| Ok(next)).await });
        thread::sleep(Duration::from_millis(100));
        let again = scope.spawn(|| write(&server, &opened, "/v1/assign", &once));
        thread::sleep(Duration::from_millis(100));
        drop(slow);
        server.runtime.block_on(swap).unwrap().unwrap();
        (made.join().unwrap(), again.join().unwrap())
    });
    is_made(&made);
    assert_eq!(made.body, again.body);
    assert_eq!((assigned(&server.commands, 5), assigned(&two, 5)), (40, 0));
}

#[test]
fn a_write_is_made_when_the_server_was_started_again() {
    // R49, R50
    let server = server();
    let (start, opened) = server.snapshot();
    let form = |input| with(input, json!({"based_on": start["version"]}));
    server.send("POST", "/v1/assign", &json!({"category": 6, "amount": 9}));
    let once = with(assign(30), json!({"idempotency_key": "a"}));
    let made = write(&server, &opened, "/v1/assign", &once);

    let server = server.start_again(open);
    let (_, now) = server.snapshot();
    assert_eq!(first(&now), first(&opened));
    assert_ne!(now, opened);
    assert_eq!(write(&server, &opened, "/v1/assign", &once).body, made.body);
    let other = form(json!({"category": 4, "amount": 40}));
    is_made(&write(&server, &opened, "/v1/assign", &other));
    is_stale(&write(&server, &opened, "/v1/assign", &form(assign(50))));
    assert_eq!(assigned(&server.commands, 5), 30);
}

#[test]
fn a_write_is_refused_when_a_backup_was_restored() {
    // R49, R52, R53
    let server = server();
    let backup = server.place("backup.db");
    kanz_store::copy_file(server.commands.path(), &backup).unwrap();
    // Numbers given after the backup are given again.
    let add =
        |name: &str| json!({"action": "add", "what": "category", "name": name, "group": "Daily"});
    let shoes = server.send("POST", "/v1/setup", &add("Shoes"))["record"].clone();
    let (start, opened) = server.snapshot();

    let server = server.start_again(|path| {
        restore(path, &backup, clock().now()).unwrap();
        open(path)
    });
    let lamps = server.send("POST", "/v1/setup", &add("Lamps"))["record"].clone();
    assert_eq!(shoes, lamps);
    let version = server.commands.budget().version;
    let to_shoes = json!({"category": shoes, "amount": 20});
    let spend = json!({"amount": 5, "title": "Market", "category": shoes});
    for (path, input) in [
        (
            "/v1/assign",
            with(to_shoes.clone(), json!({"based_on": start["version"]})),
        ),
        ("/v1/assign", to_shoes.clone()),
        ("/v1/transactions", spend),
    ] {
        is_replaced(&write(&server, &opened, path, &input));
    }
    assert_eq!(server.commands.budget().version, version);
    // Nothing tells how old the number of a script is.
    is_made(&server.ask_of(&[], "POST", "/v1/assign", &to_shoes));
}

#[test]
fn a_header_that_names_no_file_is_refused_and_harms_nothing() {
    let server = server();
    let (_, opened) = server.snapshot();
    let opened = opened.as_bytes();
    let long = "a".repeat(20_000);
    let version = server.commands.budget().version;
    let nonsense: [&[&[u8]]; 7] = [
        &[b"-"],
        &[b"nonsense"],
        &[b"\xff\xfe-1"],
        &["Größe-1".as_bytes()],
        &[long.as_bytes()],
        &[opened, opened],
        &[b"nonsense", opened],
    ];
    for says in nonsense {
        is_replaced(&server.ask_of(says, "POST", "/v1/assign", &assign(5)));
        is_replaced(&server.ask_of(says, "POST", "/v1/undo", &json!({})));
        // A read has no file to stay with, and what belongs to the machine neither.
        for path in ["/v1/setup", "/v1/admin/status"] {
            is_made(&server.ask_of(says, "GET", path, &Value::Null));
        }
        is_made(&server.ask_of(says, "POST", "/v1/admin/check", &json!({})));
    }
    assert_eq!(server.commands.budget().version, version);
    // One that is empty says nothing, and the second part is not looked at.
    let history = server.commands.history().as_bytes();
    let one_more = json!({"category": 5, "add": 1});
    for says in [&[&b""[..]][..], &[history], &[opened]] {
        is_made(&server.ask_of(says, "POST", "/v1/assign", &one_more));
    }
}

#[test]
fn an_undo_from_an_old_list_is_refused() {
    // R49
    let server = server();
    let made = |amount| server.send("POST", "/v1/assign", &assign(amount));
    let named = made(40)["change"].clone();
    let list = server.commands.budget().version;
    let undo = |fields| with(json!({"change": named}), fields);
    let send = |path: &str, input| server.ask_of(&[], "POST", path, &input);

    // Another category is no reason to refuse.
    server.send("POST", "/v1/assign", &json!({"category": 6, "amount": 9}));
    is_made(&send("/v1/undo", undo(json!({"based_on": list}))));
    // What was done with the change itself is none either.
    is_made(&send("/v1/redo", undo(json!({"based_on": list}))));

    let later = made(50)["change"].clone();
    let heard = send("/v1/undo", undo(json!({"based_on": list})));
    is_stale(&heard);
    assert_eq!(heard.body["changes"][0]["change"], later);
    assert_eq!(heard.body["changes"].as_array().unwrap().len(), 1);
    assert_eq!(assigned(&server.commands, 5), 50);
    // The latest one is not the one that the list had as the latest.
    is_stale(&send("/v1/undo", json!({"based_on": list})));
    // A dry run changes nothing, and somebody who sends no `based_on` goes on as before.
    is_made(&send(
        "/v1/undo",
        undo(json!({"based_on": list, "dry_run": true})),
    ));
    is_made(&send("/v1/undo", undo(json!({}))));
    assert_eq!(assigned(&server.commands, 5), 10);

    // The same for a redo.
    let list = server.commands.budget().version;
    made(70);
    is_stale(&send("/v1/redo", undo(json!({"based_on": list}))));
    is_made(&send("/v1/redo", undo(json!({"based_on": list + 1}))));
}

#[test]
fn an_undo_that_takes_later_changes_along_compares_those_too() {
    // R49
    let server = server();
    let spend = json!({"amount": 5, "title": "Market", "category": 5});
    let bought = server.send("POST", "/v1/transactions", &spend);
    let list = server.commands.budget().version;
    let path = format!("/v1/transactions/{}", bought["record"]);
    let edit = |title: &str| server.send("PATCH", &path, &json!({"title": title}));
    let edited = edit("Bakery");
    let undo = |based_on| {
        let input =
            json!({"change": bought["change"], "choice": "undo_later", "based_on": based_on});
        server.ask_of(&[], "POST", "/v1/undo", &input)
    };
    let heard = undo(list);
    is_stale(&heard);
    assert_eq!(heard.body["changes"][0]["change"], edited["change"]);
    let seen = server.commands.budget().version;
    // Whoever saw the edit, and that it goes too, takes both back.
    is_made(&undo(seen));
    let (_, found) = server.ask(TOKEN, "GET", "/v1/transactions", &Value::Null);
    let titles: Vec<_> = found["transactions"].as_array().unwrap().iter().collect();
    assert!(
        titles
            .iter()
            .all(|one| one["title"] != "Bakery" && one["title"] != "Market")
    );
}

#[test]
fn an_undo_is_refused_for_a_record_that_only_the_later_changes_touch() {
    // R49: adding the category touches no amount. The changes that go with it do.
    let server = server();
    let add = json!({"action": "add", "what": "category", "name": "Shoes", "group": "Daily"});
    let added = server.send("POST", "/v1/setup", &add);
    let shoes = added["record"].as_i64().unwrap();
    let put = |amount: i64| {
        let input = json!({"category": shoes, "amount": amount});
        server.send("POST", "/v1/assign", &input)["change"].clone()
    };
    put(10);
    let list = server.commands.budget().version;
    let later = put(20);
    let undo = |based_on| {
        let input =
            json!({"change": added["change"], "choice": "undo_later", "based_on": based_on});
        server.ask_of(&[], "POST", "/v1/undo", &input)
    };
    let heard = undo(list);
    is_stale(&heard);
    assert_eq!(heard.body["changes"][0]["change"], later);
    assert_eq!(assigned(&server.commands, shoes), 20);
    is_made(&undo(list + 1));
}

/// Asks at a listener with a token, and with a `Kanz-Opened` when there is one.
fn ask_at(
    server: &Server,
    (to, token): (SocketAddr, &str),
    opened: Option<&str>,
    (method, path): (&str, &str),
    body: &Value,
) -> Heard {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let bearer = format!("Bearer {token}");
    let mut request = request(method, path, Some(&bearer), &body);
    if let Some(opened) = opened {
        let named = format!("\r\nkanz-opened: {opened}\r\n");
        request = request.replacen("\r\n", &named, 1);
    }
    // Each from another machine: one that sends wrong tokens has to wait.
    static NEXT: AtomicU32 = AtomicU32::new(0x7f02_0000);
    let from = Ipv4Addr::from_bits(NEXT.fetch_add(1, Ordering::Relaxed));
    let (status, said) = last_answer(server.connect(from, to), &request);
    let (head, body) = said.split_once("\r\n\r\n").unwrap();
    let named = head
        .lines()
        .find_map(|line| line.strip_prefix("kanz-opened: "));
    Heard {
        status,
        opened: named.map(str::to_owned),
        body: serde_json::from_str(body).unwrap(),
    }
}

/// A place to ask at, and a token that opens it: one for each listener.
fn both(server: &Server) -> [(SocketAddr, String); 2] {
    let (network, _) = server.open_to_devices();
    let (_, laptop) = device(&server.commands, "Laptop");
    [(server.here(), TOKEN.to_owned()), (network, laptop)]
}

const ASSIGN: (&str, &str) = ("POST", "/v1/assign");

/// R49, R53: which file a write is for is known from when it came, at each of the two listeners.
#[test]
fn a_write_stays_with_its_budget_at_both_listeners() {
    for listener in [0, 1] {
        let server = server();
        let two = another(&server);
        let [here, network] = both(&server);
        let (to, token) = if listener == 0 { here } else { network };
        let ask = |opened, amount| ask_at(&server, (to, &token), opened, ASSIGN, &assign(amount));
        let (_, opened) = server.snapshot();
        // With and without the header, on the file that is served.
        for (amount, says) in [(20, Some(opened.as_str())), (30, None)] {
            let heard = ask(says, amount);
            is_made(&heard);
            assert_eq!(heard.opened.as_ref(), Some(&opened));
            assert_eq!(assigned(&server.commands, 5), amount);
        }
        // One that says nothing and waits is for the file that was there when it came.
        let heard = behind_a_swap(&server, &two, || ask(None, 77));
        is_replaced(&heard);
        let (_, now) = server.snapshot();
        assert_eq!(heard.opened.as_ref(), Some(&now));
        is_replaced(&ask(Some(&opened), 78));
        assert_eq!(assigned(&two, 5), 0);
        is_made(&ask(Some(&now), 79));
        assert_eq!(assigned(&two, 5), 79);
    }
}

#[test]
fn every_answer_to_a_device_says_which_file_it_is_of() {
    // R49
    let server = server();
    let [_, (network, token)] = both(&server);
    let (_, opened) = server.snapshot();
    for (what, body, status) in [
        (("GET", "/v1/setup"), &Value::Null, 200),
        (("GET", "/v1/transactions"), &Value::Null, 200),
        (("GET", "/v1/categories/Nothing"), &Value::Null, 404),
        (ASSIGN, &assign(2), 200),
        (ASSIGN, &json!({"nonsense": 1}), 400),
        // It is not for a device, and says so to one.
        (("GET", "/v1/admin/status"), &Value::Null, 403),
    ] {
        let heard = ask_at(&server, (network, &token), None, what, body);
        assert_eq!(heard.status, status, "{what:?}: {heard:?}");
        assert_eq!(heard.opened.as_ref(), Some(&opened), "{what:?}");
    }
}

/// The headers of a copy are looked at again after a swap, and the refusal is of the file that is
/// served by then (R49).
#[test]
fn a_write_of_a_copy_that_waits_behind_a_swap_is_looked_at_again() {
    let server = server();
    let two = another(&server);
    let [_, (network, token)] = both(&server);
    let budget = server.commands.identity();
    let ask = |amount| {
        let bearer = format!("Bearer {token}");
        let sent = request(
            ASSIGN.0,
            ASSIGN.1,
            Some(&bearer),
            &assign(amount).to_string(),
        );
        let sent = sent.replacen("\r\n", &format!("\r\nkanz-budget: {budget}\r\n"), 1);
        last_answer(server.connect(Ipv4Addr::LOCALHOST, network), &sent)
    };
    assert_eq!(ask(20).0, 200);
    let version = two.budget().version;
    let (status, said) = behind_a_swap(&server, &two, || ask(77));
    assert_eq!(status, 409, "{said}");
    assert!(said.contains(r#""code":"other_budget""#), "{said}");
    let named = format!("kanz-opened: {}\r\n", server.snapshot().1);
    assert!(said.contains(&named), "{said}");
    assert_eq!(two.budget().version, version);
}

/// It would say that a budget is there, and when another one was opened.
#[test]
fn somebody_without_a_token_is_not_told_which_file_is_served() {
    let server = server();
    let [(here, owner), (network, laptop)] = both(&server);
    let (revoked, lost) = device(&server.commands, "Lost");
    let path = format!("/v1/admin/devices/{revoked}");
    server.send("DELETE", &path, &Value::Null);
    let (_, opened) = server.snapshot();
    for (to, token) in [
        (here, "wrong"),
        (here, &*laptop),
        (network, "wrong"),
        (network, &*owner),
        (network, &*lost),
    ] {
        for says in [None, Some(opened.as_str()), Some("other-1")] {
            for (what, body) in [
                (("GET", "/v1/setup"), Value::Null),
                (("GET", "/v1/nowhere"), Value::Null),
                (ASSIGN, assign(5)),
            ] {
                let heard = ask_at(&server, (to, token), says, what, &body);
                assert_eq!((heard.status, &heard.opened), (401, &None), "{what:?}");
            }
        }
    }
}

/// Who asks is looked at first, also once the write has the budget: `stale` is for somebody who may
/// write at all.
#[test]
fn whoever_was_revoked_while_a_write_waits_is_not_told_that_it_is_stale() {
    let server = server();
    let made = server.commands.connect("Script", "token").unwrap();
    let write = || {
        let who = (server.here(), made.token.as_str());
        ask_at(&server, who, Some("other-1"), ASSIGN, &assign(5))
    };
    is_replaced(&write());
    let heard = thread::scope(|scope| {
        let busy = server.commands.store();
        let waits = scope.spawn(write);
        thread::sleep(Duration::from_millis(300));
        let revoke = scope.spawn(|| {
            let path = format!("/v1/admin/connections/{}", made.id);
            server.send("DELETE", &path, &Value::Null)
        });
        thread::sleep(Duration::from_millis(300));
        assert!(!waits.is_finished());
        drop(busy);
        revoke.join().unwrap();
        waits.join().unwrap()
    });
    assert_eq!((heard.status, &heard.opened), (401, &None), "{heard:?}");
    assert_eq!(heard.body["message"], "This token was revoked.");
}

/// Has another file take the place of the budget, and runs `then` while nothing is served. Gives back
/// what `then` gave.
fn in_a_pause<T: Send>(
    server: &mut Server,
    next: Arc<Commands>,
    then: impl FnOnce(&Server) -> T + Send,
) -> T {
    // The server has the budget alone.
    let elsewhere = budget(&server.place("elsewhere.db"), &TWO);
    drop(std::mem::replace(&mut server.commands, Arc::new(elsewhere)));
    let next = Arc::into_inner(next).unwrap();
    let ((begun, has_begun), (go, may_go)) = (mpsc::channel(), mpsc::channel());
    let api = server.api.clone();
    let replaced = server.runtime.spawn(async move {
        let work = move |old: Commands| {
            drop(old);
            begun.send(()).unwrap();
            may_go.recv().unwrap();
            ((), Ok(next))
        };
        api.replace(work).await
    });
    has_begun.recv().unwrap();
    let server = &*server;
    let gave = thread::scope(|scope| {
        let behind = scope.spawn(|| then(server));
        thread::sleep(Duration::from_millis(200));
        assert!(!behind.is_finished(), "it did not wait");
        go.send(()).unwrap();
        behind.join().unwrap()
    });
    server.runtime.block_on(replaced).unwrap().unwrap();
    gave
}

/// R53: nothing is served as it comes, and its sender means the budget that was there.
#[test]
fn a_write_that_comes_while_the_budget_is_replaced_is_for_the_one_before() {
    for at in [0, 1] {
        let mut server = server();
        let place = both(&server)[at].clone();
        let ask = |server: &Server| {
            let place = (place.0, &*place.1);
            ask_at(server, place, None, ASSIGN, &assign(77))
        };
        let two = another(&server);
        let before = two.budget().version;
        let heard = in_a_pause(&mut server, two, ask);
        is_replaced(&heard);
        assert_eq!(server.snapshot().0["version"], before, "{at}");
    }

    // The same history, as when a copy gets its budget again: the number means the same there.
    let mut server = server();
    let copy = copy(&server, "copy.db");
    let before = copy.budget().version;
    let heard = in_a_pause(&mut server, copy, |server| {
        server.ask_of(&[], "POST", "/v1/assign", &assign(77))
    });
    is_made(&heard);
    assert_eq!(server.snapshot().0["version"], before + 1);
}
