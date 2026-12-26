//! `kanz serve --host` and `kanz devices`. The address on a network is 127.0.0.1 here, and no command
//! is given one that others reach if it could open it.

mod common;

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use common::{Kanz, PATIENCE, Said, Serving, ask_to_stop, ended, port, wait};
use kanz_api::client::Client;
use kanz_commands::operation;
use kanz_ops::{Code, Problem};
use serde_json::{Map, Value, json};

fn settings(kanz: &Kanz, network: &str) {
    std::fs::write(kanz.file("kanz.toml"), format!("[network]\n{network}\n")).unwrap();
}

/// The other machine, with the file it was given.
struct Laptop {
    client: Client,
    token: String,
}

impl Laptop {
    fn with(file: &Path) -> Self {
        let text = std::fs::read_to_string(file).unwrap();
        let file: Value = serde_json::from_str(&text).unwrap();
        let word = |name: &str| file[name].as_str().unwrap().to_owned();
        Self {
            client: Client::new(word("address"), word("token"), "api"),
            token: word("token"),
        }
    }

    fn call(&self, name: &str, input: Value) -> Result<Value, Problem> {
        let input: Map<_, _> = serde_json::from_value(input).unwrap();
        self.client.run(&operation(name).unwrap().definition, input)
    }

    fn reaches_it(&self) -> bool {
        self.call("get_overview", json!({})).is_ok()
    }
}

fn holds(content: &[u8], text: &str) -> bool {
    content
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

/// Looks for a token in every file under a folder.
fn is_in_no_file(folder: &Path, token: &str) {
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.is_dir() {
            is_in_no_file(&path, token);
        } else {
            let content = std::fs::read(&path).unwrap();
            assert!(!holds(&content, token), "{}", path.display());
        }
    }
}

/// The tests of a program run beside each other, and their servers may have the same tokens. One that
/// asks at the port of another would believe what it hears.
#[test]
fn no_two_tests_get_the_same_port() {
    let some = || (0..200).map(|_| port()).collect::<Vec<_>>();
    let all: Vec<_> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..8).map(|_| scope.spawn(some)).collect();
        all.into_iter()
            .flat_map(|one| one.join().unwrap())
            .collect()
    });
    assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), all.len());
}

#[test]
fn an_address_that_others_reach_is_refused() {
    let kanz = Kanz::with_the_sample();
    // None of these is an address of this computer.
    for host in ["8.8.8.8", "2001:db8::1", "kanz.example"] {
        let refused = kanz.run(&["serve", "--host", host, "--allow-remote"]);
        assert_eq!(refused.code, 2, "{refused:?}");
        assert!(refused.err.contains(host), "{refused:?}");
        assert!(refused.err.contains("such as Tailscale"), "{refused:?}");
    }
    let refused = kanz.run(&["serve", "--host", "127.0.0.1"]);
    assert_eq!(refused.code, 2, "{refused:?}");
    assert!(refused.err.contains("add --allow-remote"), "{refused:?}");
    assert_eq!(kanz.run(&["serve", "--allow-remote"]).code, 2);
    let any = [
        "serve",
        "--host",
        "127.0.0.1",
        "--allow-remote",
        "--port",
        "0",
    ];
    assert_eq!(kanz.run(&any).code, 2);
    assert!(!kanz.file("server.json").exists());

    // The same in the file. This command opens no address, whatever is written there.
    for (network, says) in [
        (
            "host = \"0.0.0.0\"\nallow_remote = true",
            "every address of this computer",
        ),
        (
            "host = \"8.8.8.8\"\nallow_remote = true",
            "not on a private network",
        ),
        ("host = \"127.0.0.1\"", "allow_remote = true"),
    ] {
        settings(&kanz, network);
        let refused = kanz.run(&["status"]);
        assert_eq!(refused.code, 2, "{refused:?}");
        assert!(refused.err.contains(says), "{refused:?}");
        assert!(refused.err.contains("kanz.toml"), "{refused:?}");
    }
}

#[test]
fn a_device_gets_a_file_and_is_cut_off_again() {
    let kanz = Kanz::with_the_sample();
    let port = port();
    let network = format!("http://127.0.0.1:{port}");
    let mut serving = kanz.serve_with(&[
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "--allow-remote",
    ]);
    let address = kanz.address();
    let open = json!({"url": network, "open": true});
    assert_eq!(address["network"], open);
    assert_ne!(
        address["port"], port,
        "this computer has a listener of its own"
    );
    assert_eq!(kanz.ask(&["status"])["server"]["network"], open);
    let said = kanz.run(&["status"]).out;
    assert!(
        said.contains(&network) && said.contains("Open  yes"),
        "{said}"
    );

    let file = kanz.data().with_file_name("laptop.kanz");
    let add = ["devices", "add", " Laptop ", "--to", "laptop.kanz"];
    let made = kanz.run(&add);
    assert_eq!(made.code, 0, "{made:?}");
    assert!(
        made.out.starts_with("Added the device Laptop\n"),
        "{made:?}"
    );
    assert!(made.out.contains(file.to_str().unwrap()), "{made:?}");
    assert!(!made.out.contains("does not answer"), "{made:?}");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let content = std::fs::read_to_string(&file).unwrap();
    let laptop = Laptop::with(&file);
    let expected = json!({
        "kanz": "device", "name": "Laptop", "address": network, "token": laptop.token,
    });
    assert_eq!(serde_json::from_str::<Value>(&content).unwrap(), expected);
    let digits = laptop.token.strip_prefix("kanz_device_").unwrap();
    assert_eq!(digits.len(), 64);

    // Never over a file that is there, and then there is no new device either.
    let again = kanz.run(&add);
    assert_eq!(again.code, 1, "{again:?}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), content);
    let nameless = kanz.run(&["devices", "add", " ", "--to", "nameless.kanz"]);
    assert_eq!(nameless.code, 2, "{nameless:?}");
    assert!(!file.with_file_name("nameless.kanz").exists());
    let list = kanz.ask(&["devices", "list"]);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(
        (&list[0]["name"], &list[0]["last_used"]),
        (&json!("Laptop"), &Value::Null)
    );

    // The whole budget, over the limits of a script.
    assert!(laptop.reaches_it());
    let assign = json!({"category": "Groceries", "add": 6000});
    let done = laptop.call("assign", assign.clone()).unwrap();
    assert_eq!(done["did"], "Assigned 6\u{202f}000.00 to Groceries");
    assert!(kanz.ask(&["devices", "list"])[0]["last_used"].is_object());

    let number = list[0]["id"].to_string();
    let revoked = kanz.run(&["devices", "revoke", &number]);
    assert_eq!(revoked.out, "Revoked the device Laptop\n");
    let refused = laptop.call("assign", assign).unwrap_err();
    assert_eq!(refused.code, Code::Unauthorized);
    assert_eq!(kanz.run(&["devices", "revoke", &number]).code, 1);
    assert_eq!(kanz.run(&["devices", "revoke", "Laptop"]).code, 2);

    // Its token is in the file for it, and nowhere else.
    let said: Vec<Said> = [
        &["devices", "list"][..],
        &["devices", "list", "--json"],
        &["status", "--json"],
        &["connections", "list", "--json"],
        &["log", "--json"],
        &["log", "--admin", "--json"],
        &["export", "--to", "-"],
    ]
    .map(|args| kanz.run(args))
    .into();
    for one in said.iter().chain([&made, &again, &revoked]) {
        assert!(
            !one.out.contains(digits) && !one.err.contains(digits),
            "{one:?}"
        );
    }
    let names = |said: &Said| said.out.contains("Laptop");
    assert!(
        !names(&said[2]) && !names(&said[3]),
        "it is no connected app"
    );
    assert!(names(&said[5]), "the owner's log has it");
    assert!(!said[6].out.is_empty() && !names(&said[6]));
    is_in_no_file(&kanz.data(), digits);
    for of in ["cmdline", "environ"] {
        let content = std::fs::read(format!("/proc/{}/{of}", serving.0.id())).unwrap();
        assert!(!holds(&content, digits), "{of}");
    }

    ask_to_stop(&serving.0.id().to_string());
    assert!(ended(&mut serving.0).success());
    assert!(!kanz.file("server.json").exists());
    assert!(!laptop.reaches_it());
}

#[test]
fn an_address_that_is_not_there_yet_is_opened_later() {
    let kanz = Kanz::with_the_sample();
    // A service may start before the network does. Here something else has the port first.
    let first = TcpListener::bind(("127.0.0.1", port())).unwrap();
    let at = first.local_addr().unwrap();
    settings(
        &kanz,
        &format!(
            "host = \"127.0.0.1\"\nport = {}\nallow_remote = true",
            at.port()
        ),
    );
    let mut command = kanz.command(&["serve"]);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut serving = Serving(command.spawn().unwrap());
    // A test that would ask it there is told that this is not its server.
    let told = kanz.has_its_ports(serving.0.id(), Duration::ZERO);
    let told = told.unwrap_err();
    assert!(told.contains("is not the server of this test"), "{told}");
    assert!(told.contains("in use"), "{told}");
    // This computer has the budget meanwhile, and a device can be let in. Both commands say that it
    // is something else that answers there now, which would get the token.
    kanz.ask(&["get-overview"]);
    let network = || kanz.ask(&["status"])["server"]["network"].clone();
    let closed = network();
    assert_eq!(
        (&closed["open"], &closed["url"]),
        (&json!(false), &json!(format!("http://{at}")))
    );
    assert!(
        closed["why"].as_str().unwrap().contains("in use"),
        "{closed}"
    );
    let made = kanz.ask(&["devices", "add", "Laptop", "--to", "laptop.kanz"]);
    assert_eq!(made["address_open"], false);
    let next = made["next"].as_str().unwrap();
    assert!(
        next.starts_with(&format!("Kanz does not answer at http://{at} yet: ")),
        "{next}"
    );
    assert!(next.contains("would send it the token"), "{next}");
    let laptop = Laptop::with(&kanz.data().with_file_name("laptop.kanz"));
    drop(first);
    kanz.has_its_ports(serving.0.id(), PATIENCE).unwrap();
    assert!(laptop.reaches_it());
    assert_eq!(
        network(),
        json!({"url": format!("http://{at}"), "open": true})
    );
    let made = kanz.ask(&["devices", "add", "Desk", "--to", "desk.kanz"]);
    assert_eq!(made["address_open"], true);
    assert!(
        made["next"].as_str().unwrap().starts_with("The file opens"),
        "{made}"
    );

    ask_to_stop(&serving.0.id().to_string());
    assert!(ended(&mut serving.0).success());
    let (mut out, mut err) = (String::new(), String::new());
    let said = (serving.0.stdout.take(), serving.0.stderr.take());
    said.0.unwrap().read_to_string(&mut out).unwrap();
    said.1.unwrap().read_to_string(&mut err).unwrap();
    assert!(
        out.contains(&format!("Your devices reach it at http://{at}.")),
        "{out}"
    );
    let told = format!("Your devices cannot reach the budget at {at} yet");
    assert_eq!(err.matches(&told).count(), 1, "{err}");
}

#[test]
fn a_device_needs_an_address_to_come_to() {
    let kanz = Kanz::with_the_sample();
    let add = ["devices", "add", "Laptop", "--to", "laptop.kanz"];
    let file = kanz.data().with_file_name("laptop.kanz");
    let refused = kanz.run(&add);
    assert_eq!(refused.code, 1, "{refused:?}");
    assert!(refused.err.contains("[network]"), "{refused:?}");
    assert!(!file.exists());
    assert_eq!(kanz.ask(&["devices", "list"]), json!([]));

    // Written while a server runs, which has not read it.
    let serving = kanz.serve();
    let port = port();
    settings(
        &kanz,
        &format!("host = \"127.0.0.1\"\nport = {port}\nallow_remote = true"),
    );
    let made = kanz.ask(&add);
    assert!(
        made["next"].as_str().unwrap().contains("start it again"),
        "{made}"
    );
    assert_eq!(made["address"], format!("http://127.0.0.1:{port}"));
    drop(serving);
    let serving = kanz.serve();
    let laptop = Laptop::with(&file);
    assert!(laptop.reaches_it());
    // Without a server there is none to start again: the next one reads the file.
    drop(serving);
    std::fs::remove_file(&file).unwrap();
    let made = kanz.ask(&add);
    let next = made["next"].as_str().unwrap();
    assert!(!next.contains("start it again"), "{made}");
    assert!(
        next.contains("closed now, and kanz serve opens it"),
        "{made}"
    );
    assert_eq!(made["address_open"], false);
}

/// A server that does what it is asked and is cut off before it says so.
#[test]
fn a_device_whose_answer_was_lost_is_looked_for_first() {
    let kanz = Kanz::with_the_sample();
    settings(&kanz, "host = \"127.0.0.1\"\nallow_remote = true");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    // It says that it is this process, which runs for as long as it is needed.
    let pid = std::process::id();
    let folder = std::fs::metadata(kanz.data()).unwrap();
    let address = json!({
        "pid": pid, "port": 1, "url": url, "token": "of the launch",
        "version": env!("CARGO_PKG_VERSION"),
        "folder": format!("{}:{}", folder.dev(), folder.ino()),
    });
    std::fs::write(kanz.file("server.json"), address.to_string()).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut asked = Vec::new();
            while !asked.windows(4).any(|part| part == b"\r\n\r\n") {
                let mut part = [0; 1024];
                let read = stream.read(&mut part).unwrap();
                asked.extend(&part[..read]);
            }
            if asked.starts_with(b"GET /health") {
                let health = json!({"app": "kanz", "pid": pid}).to_string();
                let length = health.len();
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{health}"
                );
                stream.write_all(answer.as_bytes()).unwrap();
            }
        }
    });
    let lost = kanz.run(&["devices", "add", "Laptop", "--to", "laptop.kanz"]);
    assert_eq!(lost.code, 1, "{lost:?}");
    assert!(lost.err.contains("Look at kanz devices list"), "{lost:?}");
    assert!(lost.err.contains("revoke that one first"), "{lost:?}");
    assert!(!kanz.data().with_file_name("laptop.kanz").exists());
}

/// The port on this computer is mostly any that is free, and could be the one that was named for the
/// devices. So the named address is opened first: here both want the same one, and the devices have it.
#[test]
fn the_address_for_the_devices_is_opened_before_the_one_on_this_computer() {
    let kanz = Kanz::with_the_sample();
    let port = port();
    settings(
        &kanz,
        &format!("host = \"127.0.0.1\"\nport = {port}\nallow_remote = true"),
    );
    let mut serve = kanz.command(&["serve", "--port", &port.to_string()]);
    let mut serving = Serving(serve.stderr(Stdio::piped()).spawn().unwrap());
    assert_eq!(ended(&mut serving.0).code(), Some(1));
    let mut said = String::new();
    let mut from = serving.0.stderr.take().unwrap();
    from.read_to_string(&mut said).unwrap();
    assert!(
        said.contains(&format!("Port {port} cannot be used")),
        "{said}"
    );
}

/// The status and the body of what a device gets.
fn gets(port: u16, token: &str, path: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let asks = format!(
        "GET {path} HTTP/1.1\r\nhost: kanz\r\nauthorization: Bearer {token}\r\nconnection: close\r\n\r\n"
    );
    stream.write_all(asks.as_bytes()).unwrap();
    let mut said = Vec::new();
    stream.read_to_end(&mut said).unwrap();
    let said = String::from_utf8_lossy(&said).into_owned();
    let (head, body) = said.split_once("\r\n\r\n").unwrap();
    (head[9..12].parse().unwrap(), body.to_owned())
}

/// No file of this server can be larger than a limit, which is what a full disk does to it.
#[test]
fn a_main_server_without_room_says_so() {
    let kanz = Kanz::with_the_sample();
    let port = port();
    settings(
        &kanz,
        &format!("host = \"127.0.0.1\"\nport = {port}\nallow_remote = true"),
    );
    kanz.ask(&["devices", "add", "Laptop", "--to", "laptop.kanz"]);
    let token = Laptop::with(&kanz.data().with_file_name("laptop.kanz")).token;
    // In blocks of 512 bytes. What is made needs the size of the budget twice and 16 MB more. The first
    // limit has room for that, and the second for the 16 MB and one and a half of the two.
    let size = std::fs::metadata(kanz.file("kanz.db")).unwrap().len();
    let blocks = |more: u64| ((16 << 20) + more) / 512;
    let limits = [
        (blocks(size * 4), 200, 200),
        (blocks(size * 3 / 2), 507, 200),
        (512, 507, 507),
    ];
    for (blocks, file, hello) in limits {
        let serve = kanz.command(&["serve"]);
        let limited = format!("trap '' XFSZ; ulimit -f {blocks}; exec \"$0\" \"$@\"");
        let mut command = std::process::Command::new("sh");
        command.args(["-c", &limited]).arg(serve.get_program());
        command.args(serve.get_args());
        for (name, value) in serve.get_envs() {
            command.env(name, value.unwrap());
        }
        command.stdin(Stdio::null()).stdout(Stdio::null());
        let serving = Serving(command.spawn().unwrap());
        kanz.has_its_ports(serving.0.id(), PATIENCE).unwrap();
        let full = |path| {
            let (status, body) = gets(port, &token, path);
            let refusal: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(
                (status, &refusal["code"]),
                (507, &json!("disk_full")),
                "{path}"
            );
            assert!(refusal["next"].is_string(), "{refusal}");
        };
        wait(|| gets(port, &token, "/v1/overview").0 == 200);
        for (path, status) in [("/v1/copy/file", file), ("/v1/copy/hello", hello)] {
            if status == 507 {
                full(path);
            } else {
                assert_eq!(gets(port, &token, path).0, status, "{path}, {blocks}");
            }
        }
        let names = std::fs::read_dir(kanz.data()).unwrap();
        for name in names.map(|file| file.unwrap().file_name().into_string().unwrap()) {
            assert!(
                !name.contains("sending") && !name.contains("room"),
                "{name}"
            );
        }
    }
}
