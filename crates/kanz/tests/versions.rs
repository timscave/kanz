//! A server left from another version. The real server stands in for one: what it says of its version
//! in `server.json` is changed.

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use common::{Kanz, Serving, ask_to_stop, ended, wait};
use serde_json::{Value, json};

const OWN: &str = env!("CARGO_PKG_VERSION");
const OLDER: &str = "0.0.9";

/// Stops the server that a command left in the background.
struct Background<'a>(&'a Kanz);

impl Drop for Background<'_> {
    fn drop(&mut self) {
        if self.0.file("server.json").exists() {
            ask_to_stop(&self.0.address()["pid"].to_string());
            wait(|| !self.0.file("server.json").exists());
        }
    }
}

fn pretend(kanz: &Kanz, version: &str) {
    let mut address = kanz.address();
    address["version"] = json!(version);
    let new = kanz.file("server.json.new");
    std::fs::write(&new, address.to_string()).unwrap();
    std::fs::rename(new, kanz.file("server.json")).unwrap();
}

fn runs(serving: &mut Serving) -> bool {
    serving.0.try_wait().unwrap().is_none()
}

/// The title of every transaction that starts with `made`.
fn made(kanz: &Kanz) -> Vec<String> {
    let found = kanz.ask(&["find-transactions", "--text", "made", "--limit", "200"]);
    let found = found["transactions"].as_array().unwrap();
    let title = |one: &Value| one["title"].as_str().unwrap().to_owned();
    found.iter().map(title).collect()
}

/// A write as it goes over the wire: all but its last byte, and that one.
fn write_in_two(address: &Value, title: &str) -> (String, String) {
    let body = json!({
        "amount": 1, "title": title, "category": "Groceries", "account": "Cash",
    })
    .to_string();
    let head = format!(
        "POST /v1/transactions HTTP/1.1\r\nhost: kanz\r\nauthorization: Bearer {}\r\n\
         content-type: application/json\r\ncontent-length: {}\r\n\r\n",
        address["token"].as_str().unwrap(),
        body.len(),
    );
    let (first, last) = body.split_at(body.len() - 1);
    (head + first, last.to_owned())
}

fn connect(address: &Value) -> TcpStream {
    let port = u16::try_from(address["port"].as_u64().unwrap()).unwrap();
    let to = TcpStream::connect(("127.0.0.1", port)).unwrap();
    to.set_read_timeout(Some(std::time::Duration::from_secs(20)))
        .unwrap();
    to
}

fn overview(kanz: &Kanz) -> Child {
    let mut command = kanz.command(&["get-overview"]);
    command.stdout(Stdio::null()).spawn().unwrap()
}

#[test]
fn an_older_server_gives_way_to_one_of_this_version() {
    let kanz = Kanz::with_the_sample();
    let mut old = kanz.serve();
    pretend(&kanz, OLDER);
    let _background = Background(&kanz);
    kanz.ask(&["get-overview"]);
    assert!(ended(&mut old.0).success(), "it was asked, not forced");
    let new = kanz.address();
    assert_eq!(new["version"], OWN);
    assert_ne!(new["pid"], old.0.id());
    kanz.ask(&["get-overview"]);
    assert_eq!(kanz.address(), new, "one of this version is kept");
}

#[test]
fn a_newer_server_is_left_alone() {
    let kanz = Kanz::with_the_sample();
    let mut serving = kanz.serve();
    pretend(&kanz, "99.10.0");
    let refused = kanz.run(&["get-overview"]);
    assert_eq!(refused.code, 1);
    assert!(refused.err.contains("Kanz 99.10.0 has"), "{refused:?}");
    assert!(refused.err.contains("Update this one."), "{refused:?}");
    assert!(runs(&mut serving));
    // A version it cannot read is not known to be older.
    pretend(&kanz, "of another kind");
    kanz.ask(&["get-overview"]);
    assert!(runs(&mut serving));
}

#[test]
fn a_process_that_only_has_the_number_of_an_old_server_is_left_alone() {
    let kanz = Kanz::with_the_sample();
    let serving = kanz.serve();
    let mut address = kanz.address();
    // A Kanz answers there, and it is another process.
    let mut other = Serving(
        std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap(),
    );
    address["pid"] = json!(other.0.id());
    address["version"] = json!(OLDER);
    drop(serving);
    let elsewhere = Kanz::with_the_sample();
    let _elsewhere = elsewhere.serve();
    address["url"] = elsewhere.address()["url"].clone();
    std::fs::write(kanz.file("server.json"), address.to_string()).unwrap();
    kanz.ask(&["get-overview"]);
    assert!(runs(&mut other));
    std::fs::remove_file(kanz.file("server.json")).unwrap();
}

/// As from a container with process numbers of its own: what answers and the file agree on a number,
/// and here it is another program.
#[test]
fn a_server_whose_number_is_another_program_here_is_not_stopped() {
    let kanz = Kanz::with_the_sample();
    let mut other = Serving(
        std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap(),
    );
    let pid = other.0.id();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let health = json!({"app": "kanz", "version": OLDER, "pid": pid}).to_string();
        for mut asked in listener.incoming().flatten() {
            let _ = asked.read(&mut [0; 2048]);
            let _ = write!(
                asked,
                "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{health}",
                health.len()
            );
        }
    });
    let address = json!({
        "pid": pid, "port": port, "url": format!("http://127.0.0.1:{port}"), "token": "t",
        "version": OLDER,
    });
    std::fs::write(kanz.file("server.json"), address.to_string()).unwrap();
    let refused = kanz.run(&["get-overview"]);
    assert_eq!(refused.code, 1, "{refused:?}");
    assert!(
        refused.err.contains("cannot be stopped from here"),
        "{refused:?}"
    );
    assert!(runs(&mut other));
    // The same when there is no process of that number.
    other.0.kill().unwrap();
    ended(&mut other.0);
    let refused = kanz.run(&["get-overview"]);
    assert!(
        refused.err.contains("cannot be stopped from here"),
        "{refused:?}"
    );
}

#[test]
fn many_that_notice_at_once_end_with_one_server() {
    let kanz = Kanz::with_the_sample();
    let mut old = kanz.serve();
    pretend(&kanz, OLDER);
    let _background = Background(&kanz);
    let all: Vec<_> = (0..6).map(|_| overview(&kanz)).collect();
    for mut one in all {
        assert!(ended(&mut one).success());
    }
    assert!(ended(&mut old.0).success());
    let new = kanz.address();
    assert_eq!(new["version"], OWN);
    let second = kanz.run(&["serve"]);
    assert_eq!(second.code, 3, "the one that is named has the budget");
    assert!(second.err.contains(&new["pid"].to_string()), "{second:?}");
}

#[test]
fn a_write_that_was_running_is_finished() {
    let kanz = Kanz::with_the_sample();
    let _old = kanz.serve();
    let address = kanz.address();
    pretend(&kanz, OLDER);
    let _background = Background(&kanz);
    let mut writer = connect(&address);
    let (first, last) = write_in_two(&address, "made slowly");
    writer.write_all(first.as_bytes()).unwrap();
    let mut replacing = overview(&kanz);
    // It was asked to stop: it takes no one new, and it still has this one.
    let port = u16::try_from(address["port"].as_u64().unwrap()).unwrap();
    wait(|| TcpStream::connect(("127.0.0.1", port)).is_err());
    writer.write_all(last.as_bytes()).unwrap();
    let mut answer = String::new();
    writer.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(ended(&mut replacing).success());
    assert_eq!(made(&kanz), ["made slowly"]);
    assert_eq!(kanz.ask(&["check"])["fine"], true);
}

#[test]
fn a_write_that_never_ends_is_not_made_and_holds_nobody_up() {
    let kanz = Kanz::with_the_sample();
    let mut old = kanz.serve();
    let address = kanz.address();
    pretend(&kanz, OLDER);
    let _background = Background(&kanz);
    let mut writer = connect(&address);
    let (first, _) = write_in_two(&address, "made never");
    writer.write_all(first.as_bytes()).unwrap();
    kanz.ask(&["get-overview"]);
    assert!(!ended(&mut old.0).success(), "it was ended by force");
    assert_eq!(kanz.address()["version"], OWN);
    assert!(made(&kanz).is_empty());
    assert_eq!(kanz.ask(&["check"])["fine"], true);
}

#[test]
fn every_write_that_was_answered_is_kept() {
    let kanz = Kanz::with_the_sample();
    let _old = kanz.serve();
    let address = kanz.address();
    pretend(&kanz, OLDER);
    let _background = Background(&kanz);
    let begun = AtomicBool::new(false);
    let write = |writer: usize| {
        let mut answered = Vec::new();
        for number in 0..40 {
            let title = format!("made {writer} {number}");
            let (first, last) = write_in_two(&address, &title);
            let port = u16::try_from(address["port"].as_u64().unwrap()).unwrap();
            let Ok(mut to) = TcpStream::connect(("127.0.0.1", port)) else {
                break;
            };
            let mut start = [0; 12];
            let sent = to.write_all((first + &last).as_bytes());
            if sent.and_then(|()| to.read_exact(&mut start)).is_err() {
                break;
            }
            assert_eq!(&start, b"HTTP/1.1 200");
            answered.push(title);
            begun.store(true, Ordering::Release);
        }
        answered
    };
    let answered: Vec<String> = std::thread::scope(|scope| {
        let writers: Vec<_> = (0..4).map(|n| scope.spawn(move || write(n))).collect();
        wait(|| begun.load(Ordering::Acquire));
        kanz.ask(&["get-overview"]);
        let all = writers.into_iter().map(|one| one.join().unwrap());
        all.flatten().collect()
    });
    let made = made(&kanz);
    for title in &answered {
        assert!(made.contains(title), "{title} was answered and is gone");
    }
    // Each writer had at most one that was not answered.
    assert!(made.len() <= answered.len() + 4);
    assert_eq!(kanz.ask(&["check"])["fine"], true);
}

/// A server from before `server.json` had its folder.
#[test]
fn an_old_file_that_came_along_with_a_copy_harms_nobody() {
    let kanz = Kanz::with_the_sample();
    let mut serving = kanz.serve();
    let without_folder = |version: &str| {
        let mut address = kanz.address();
        address.as_object_mut().unwrap().remove("folder");
        std::fs::write(kanz.file("server.json"), address.to_string()).unwrap();
        pretend(&kanz, version);
        kanz.copied()
    };
    let add = [
        "add-transaction",
        "--amount",
        "1",
        "--account",
        "Cash",
        "--title",
        "made in the copy",
    ];
    let same = without_folder(OWN);
    same.ask(&add);
    assert_eq!(made(&same).len(), 1);
    assert_eq!(kanz.ask(&["status"])["server"]["process"], serving.0.id());

    let older = without_folder(OLDER);
    let refused = older.run(&add);
    assert!(
        refused.err.contains("cannot be stopped from here"),
        "{refused:?}"
    );
    assert!(runs(&mut serving));
    pretend(&kanz, OWN);
    assert_eq!(made(&kanz).len(), 0);
}
