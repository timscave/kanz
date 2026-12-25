//! A server on a budget of its own, and a plain client for it.
#![allow(dead_code, unreachable_pub)]

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kanz_api::Api;
use kanz_commands::{Commands, sample};
use kanz_ops::Problem;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;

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
        let folder = tempfile::tempdir().unwrap();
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
        self.runtime.block_on(self.api.swap(next))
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

    /// Asks it to stop. Returns once every answer has ended.
    pub fn stop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
    }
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
