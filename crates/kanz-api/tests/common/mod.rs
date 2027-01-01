//! A server on a budget of its own, and a plain client for it.
#![allow(dead_code, unreachable_pub)]

pub mod over;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use jiff::tz::TimeZone;
use kanz_api::Api;
use kanz_commands::{Commands, new_device_token, sample, token_hash};
use kanz_core::Id;
use kanz_ops::Problem;
use serde_json::Value;
use tokio::net::{TcpListener, TcpSocket};
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

pub const TOKEN: &str = "the-token-of-this-launch";

pub struct Server {
    /// The budget it started with.
    pub commands: Arc<Commands>,
    pub api: Api,
    pub url: String,
    agent: ureq::Agent,
    stop: Option<oneshot::Sender<()>>,
    pub runtime: Runtime,
    folder: tempfile::TempDir,
}

impl Server {
    pub fn on(make: impl FnOnce(&std::path::Path) -> Commands) -> Self {
        Self::within(tempfile::tempdir().unwrap(), make)
    }

    /// Stops it unless it was asked to already, and starts another one on its folder once it is over. `make`
    /// opens the budget again.
    ///
    /// A server that stops still puts the last changes into `kanz.db`. The next one would take that for
    /// somebody else's write, so the first has to end before it, as `kanz serve` does before it lets go of
    /// the lock.
    pub fn start_again(mut self, make: impl FnOnce(&std::path::Path) -> Commands) -> Self {
        if self.stop.is_some() {
            self.stop();
        }
        let Self {
            commands,
            api,
            runtime,
            folder,
            ..
        } = self;
        // It waits for what is being written.
        drop(runtime);
        drop(api);
        let commands = Arc::into_inner(commands);
        drop(commands.expect("something still has the budget of the server that stopped"));
        Self::within(folder, make)
    }

    fn within(folder: tempfile::TempDir, make: impl FnOnce(&std::path::Path) -> Commands) -> Self {
        let commands = Arc::new(make(&folder.path().join("kanz.db")));
        let runtime = Runtime::new().unwrap();
        let api = Api::new(Arc::clone(&commands), TOKEN.to_owned());
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (stop, stopped) = oneshot::channel();
        runtime.spawn(api.clone().serve(listener, async {
            let _ = stopped.await;
        }));
        let config = ureq::Agent::config_builder().http_status_as_error(false);
        Self {
            commands,
            api,
            url,
            agent: config.build().into(),
            stop: Some(stop),
            runtime,
            folder,
        }
    }

    pub fn with_the_sample() -> Self {
        Self::on(|path| sample::seed(path, TimeZone::UTC).unwrap())
    }

    /// Where another file of this test goes.
    pub fn place(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn swap(&self, next: Arc<Commands>) -> Result<(), Problem> {
        self.runtime.block_on(self.api.swap(|_| Ok(next)))
    }

    /// The status and the answer.
    pub fn ask(&self, token: &str, method: &str, path: &str, body: &Value) -> (u16, Value) {
        self.ask_as(None, token, method, path, body)
    }

    /// The same for a client that says which door it is.
    pub fn ask_as(
        &self,
        door: Option<&str>,
        token: &str,
        method: &str,
        path: &str,
        body: &Value,
    ) -> (u16, Value) {
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.url))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json");
        if let Some(door) = door {
            request = request.header("kanz-door", door);
        }
        let body = if body.is_null() {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        let mut answer = self.agent.run(request.body(body).unwrap()).unwrap();
        let body = answer.body_mut().with_config().limit(100_000_000);
        let body = body.read_to_vec().unwrap();
        let text = String::from_utf8_lossy(&body).into_owned();
        (
            answer.status().as_u16(),
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        )
    }

    /// The same with a value of `Kanz-Opened` for each of `opened`. The one of the answer comes with it.
    pub fn ask_of(&self, opened: &[&[u8]], method: &str, path: &str, body: &Value) -> Heard {
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.url))
            .header("authorization", format!("Bearer {TOKEN}"));
        for one in opened {
            request = request.header("kanz-opened", *one);
        }
        let body = if body.is_null() {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        let mut answer = self.agent.run(request.body(body).unwrap()).unwrap();
        let named = answer.headers().get("kanz-opened");
        Heard {
            status: answer.status().as_u16(),
            opened: named.map(|one| one.to_str().unwrap().to_owned()),
            body: serde_json::from_str(&answer.body_mut().read_to_string().unwrap()).unwrap(),
        }
    }

    pub fn get(&self, path: &str) -> Value {
        let (status, answer) = self.ask(TOKEN, "GET", path, &Value::Null);
        assert_eq!(status, 200, "GET {path}: {answer}");
        answer
    }

    pub fn send(&self, method: &str, path: &str, body: &Value) -> Value {
        let (status, answer) = self.ask(TOKEN, method, path, body);
        assert_eq!(status, 200, "{method} {path} {body}: {answer}");
        answer
    }

    /// The snapshot, and which opening of a file it is of.
    pub fn snapshot(&self) -> (Value, String) {
        let mut answer = self
            .agent
            .get(format!("{}/v1/snapshot", self.url))
            .header("authorization", format!("Bearer {TOKEN}"))
            .call()
            .unwrap();
        assert_eq!(answer.status(), 200);
        let opened = answer.headers()["kanz-opened"].to_str().unwrap().to_owned();
        let start = answer.body_mut().read_to_string().unwrap();
        (serde_json::from_str(&start).unwrap(), opened)
    }

    pub fn follow(&self, after: Option<u64>) -> Events {
        self.follow_with(after.map_or(String::new(), |version| format!("?after={version}")))
    }

    /// Follows as the page does: from a snapshot, and of its file.
    pub fn follow_from(&self, version: u64, opened: &str) -> Events {
        self.follow_with(format!("?after={version}&opened={opened}"))
    }

    fn follow_with(&self, after: String) -> Events {
        let answer = self
            .agent
            .get(format!("{}/v1/events{after}", self.url))
            .header("authorization", format!("Bearer {TOKEN}"))
            .call()
            .unwrap();
        assert_eq!(answer.status(), 200);
        Events(BufReader::new(Box::new(answer.into_body().into_reader())))
    }

    /// Lets devices in at another address of this computer. Never at one that others reach.
    pub fn open_to_devices(&self) -> (SocketAddr, JoinHandle<()>) {
        let listener = self.runtime.block_on(TcpListener::bind("127.0.0.1:0"));
        let listener = listener.unwrap();
        let at = listener.local_addr().unwrap();
        let served = self.runtime.spawn(self.api.clone().serve_devices(listener));
        (at, served)
    }

    /// The address of the listener for this computer.
    pub fn here(&self) -> SocketAddr {
        self.url.strip_prefix("http://").unwrap().parse().unwrap()
    }

    /// A connection from any address of 127.0.0.0/8, each like another machine.
    pub fn connect(&self, from: impl Into<IpAddr>, to: SocketAddr) -> TcpStream {
        let stream = self.runtime.block_on(async {
            let socket = TcpSocket::new_v4().unwrap();
            socket.bind((from.into(), 0).into()).unwrap();
            socket.connect(to).await.unwrap()
        });
        let stream = stream.into_std().unwrap();
        stream.set_nonblocking(false).unwrap();
        let patience = Some(Duration::from_secs(20));
        stream.set_read_timeout(patience).unwrap();
        stream
    }

    /// Asks to stop, and waits for nothing: the server still answers and writes after this. Before its
    /// budget is opened again it has to be over, which is what [`Self::start_again`] is for.
    pub fn stop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
    }
}

/// Lets a device in. Its number and its token.
pub fn device(commands: &Commands, name: &str) -> (Id, String) {
    let token = new_device_token();
    let made = commands.add_device(name, &token_hash(&token)).unwrap();
    (made.device, token)
}

/// A request as it is sent. `authorization` is the whole value of the header.
pub fn request(method: &str, path: &str, authorization: Option<&str>, body: &str) -> String {
    let authorization =
        authorization.map_or(String::new(), |value| format!("authorization: {value}\r\n"));
    let length = body.len();
    format!(
        "{method} {path} HTTP/1.1\r\nhost: kanz\r\n{authorization}content-length: {length}\r\n\r\n{body}"
    )
}

/// Sends a request and reads to the end of the connection. The status, and everything it said.
pub fn last_answer(mut stream: TcpStream, request: &str) -> (u16, String) {
    let closes = request.replacen("\r\n", "\r\nconnection: close\r\n", 1);
    // It may have been closed already.
    let _ = stream.write_all(closes.as_bytes());
    let mut said = Vec::new();
    let _ = stream.read_to_end(&mut said);
    let said = String::from_utf8_lossy(&said).into_owned();
    let status = said
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok());
    (status.unwrap_or(0), said)
}

/// An answer, and which file it is of.
#[derive(Debug)]
pub struct Heard {
    pub status: u16,
    pub opened: Option<String>,
    pub body: Value,
}

/// An event stream, read as it comes.
pub struct Events(BufReader<Box<dyn std::io::Read + Send>>);

#[derive(Debug, Default, PartialEq)]
pub struct Event {
    pub name: String,
    pub id: Option<u64>,
    pub data: Value,
}

impl Iterator for Events {
    type Item = Event;

    fn next(&mut self) -> Option<Event> {
        let mut event = Event::default();
        loop {
            let mut line = String::new();
            if self.0.read_line(&mut line).ok()? == 0 {
                return None;
            }
            match line.trim_end().split_once(':') {
                Some(("event", name)) => name.trim().clone_into(&mut event.name),
                Some(("id", id)) => event.id = id.trim().parse().ok(),
                Some(("data", data)) => event.data = serde_json::from_str(data).unwrap(),
                Some(_) => {}
                None if event.name.is_empty() => {}
                None => return Some(event),
            }
        }
    }
}
