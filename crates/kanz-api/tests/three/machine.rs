//! A computer with Kanz on it, which starts, stops and is killed while the others go on.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request};
use hyper::service::Service;
use hyper_util::service::TowerToHyperService;
use jiff::Timestamp;
use jiff::tz::{TimeZone, offset};
use kanz_api::Api;
use kanz_commands::{Clock, Commands, Limits};
use kanz_core::Date;
use kanz_store::{Logged, open_reader, whole_after};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::net::{Computer, Life, NAMES, Net, as_one, folder};

/// 15 December 2026, at 09:12 in London.
const NOW: i64 = 1_797_325_920;

const TOKEN: &str = "the-token-of-this-launch";

/// The answer to a request: the status, `Kanz-Opened` and the body.
#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u16,
    pub opened: String,
    pub body: Value,
}

struct Running {
    life: Arc<Life>,
    /// For whoever is at it.
    router: Router,
    stop: oneshot::Sender<()>,
    served: JoinHandle<()>,
}

pub struct Machine {
    pub who: usize,
    pub folder: tempfile::TempDir,
    pub clock: Arc<Clock>,
    zone: TimeZone,
    /// How far its clock is from the others, in seconds.
    shift: i64,
    net: Arc<Net>,
    running: Option<Running>,
}

/// Asks a machine for something on that machine, as its owner. Nothing when it was killed before it
/// answered.
async fn ask(
    life: Arc<Life>,
    router: Router,
    method: Method,
    path: String,
    opened: Option<String>,
    body: Value,
) -> Option<Answer> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1")
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("content-type", "application/json");
    if let Some(opened) = opened {
        request = request.header("kanz-opened", opened);
    }
    let body = match body {
        Value::Null => Body::empty(),
        body => Body::from(body.to_string()),
    };
    let router = TowerToHyperService::new(router);
    let answer = router.call(request.body(body).unwrap()).await.unwrap();
    let status = answer.status().as_u16();
    let opened = answer.headers().get("kanz-opened");
    let opened = opened.map_or(String::new(), |one| one.to_str().unwrap().to_owned());
    let body = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (!life.is_over()).then_some(Answer {
        status,
        opened,
        body,
    })
}

/// A main server with a small budget: two accounts, a loan, three categories. Every run starts from a
/// copy of it.
static BUDGET: LazyLock<Vec<(String, Vec<u8>)>> = LazyLock::new(|| {
    use serde_json::json;
    let folder = folder();
    let path = folder.path().join("kanz.db");
    let clock = Clock::fixed(TimeZone::UTC, NOW - 20 * 86_400);
    let commands = Commands::open(&path, clock, Limits::default()).unwrap();
    let setup = |input: Value| ("manage_setup", input);
    for (name, input) in [
        (
            "start_budget",
            json!({"currency": "MAD", "account": {"name": "Current", "balance": 10_000}}),
        ),
        setup(
            json!({"action": "add", "what": "account", "kind": "cash", "name": "Cash", "balance": 500}),
        ),
        setup(json!({"action": "add", "what": "group", "name": "Daily"})),
        setup(json!({"action": "add", "what": "category", "name": "Food", "group": "Daily"})),
        setup(json!({"action": "add", "what": "category", "name": "Fun", "group": "Daily"})),
        setup(json!({"action": "add", "what": "category", "name": "Debt", "group": "Daily"})),
        setup(
            json!({"action": "add", "what": "account", "name": "Car", "balance": 5_000,
            "loan": {"kind": "interest", "rate": 6.5, "payment": 200, "category": "Debt"}}),
        ),
        ("assign", json!({"category": "Food", "amount": 800})),
        (
            "add_transaction",
            json!({"amount": 120, "account": "Current", "title": "Shop", "category": "Food"}),
        ),
    ] {
        let made = commands.call(name, input.clone(), kanz_commands::Caller::OWNER);
        made.unwrap_or_else(|problem| panic!("{name} {input}: {problem}"));
    }
    drop(commands);
    ["kanz.db", "queue.db"]
        .map(|name| {
            (
                name.to_owned(),
                std::fs::read(folder.path().join(name)).unwrap(),
            )
        })
        .into()
});

impl Machine {
    pub fn new(net: &Arc<Net>, who: usize) -> Self {
        let folder = folder();
        if who == 0 {
            for (name, bytes) in &*BUDGET {
                std::fs::write(folder.path().join(name), bytes).unwrap();
            }
        }
        // One is ahead of the main server and the other behind, so that it is another day there now
        // and then.
        let zone = TimeZone::fixed(offset([0, 9, -10][who]));
        Self {
            who,
            folder,
            clock: Arc::new(Clock::fixed(zone.clone(), NOW)),
            zone,
            shift: 0,
            net: Arc::clone(net),
            running: None,
        }
    }

    pub fn name(&self) -> &'static str {
        NAMES[self.who]
    }

    pub fn path(&self) -> PathBuf {
        self.folder.path().join("kanz.db")
    }

    /// The clock on the wall goes on with the one of the runtime.
    pub fn looks_at_the_clock(&self) {
        let elapsed = i64::try_from(self.net.elapsed().as_secs()).unwrap();
        let at = Timestamp::from_second(NOW + self.shift + elapsed).unwrap();
        let here = at.to_zoned(self.zone.clone());
        let part = |part: i8| u8::try_from(part).unwrap();
        let day = here.date();
        let day = Date::new(day.year().into(), part(day.month()), part(day.day())).unwrap();
        self.clock.set(day, part(here.hour()), part(here.minute()));
    }

    pub fn days_go_by(&mut self, days: u8, slept: bool) {
        let seconds = u32::from(days) * 86_400;
        self.shift += i64::from(seconds);
        if slept {
            self.clock.sleep(seconds);
        }
        self.looks_at_the_clock();
    }

    pub fn runs(&self) -> bool {
        self.running.as_ref().is_some_and(|one| !one.life.is_over())
    }

    /// As `kanz serve` does.
    pub async fn start(&mut self) {
        assert!(self.running.is_none());
        self.looks_at_the_clock();
        let life = Life::new(self.who, self.folder.path());
        self.net.note(format!("{} starts", self.name()));
        let commands = as_one(&life, || {
            let commands = Commands::open(&self.path(), Arc::clone(&self.clock), Limits::default());
            let commands = commands.unwrap_or_else(|problem| panic!("{problem}"));
            commands.make_what_waits().unwrap();
            commands
        });
        if life.is_over() {
            // It was killed while it opened its files. The folder is another one by now.
            return;
        }
        let around = Computer {
            net: Arc::clone(&self.net),
            life: Arc::clone(&life),
        };
        let api = Api::within(Arc::new(commands), TOKEN.to_owned(), Arc::new(around));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (stop, stopped) = oneshot::channel();
        let serve = api.clone().serve(listener, async {
            let _ = stopped.await;
        });
        let served = tokio::spawn(async { serve.await.unwrap() });
        self.net.is_at(&life, api.for_devices());
        let router = api.router();
        self.running = Some(Running {
            life,
            router,
            stop,
            served,
        });
    }

    /// Ends it as the system does. All it has open is closed when this returns.
    pub async fn stop(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        self.net.note(format!("{} stops", self.name()));
        self.net.is_gone(self.who);
        let _ = running.stop.send(());
        running.served.await.unwrap();
        for task in running.life.tasks() {
            task.await.unwrap();
        }
        running.life.ends();
    }

    /// Takes the folder as it was when it was killed.
    pub fn is_killed(&mut self, folder: tempfile::TempDir) {
        let before = std::mem::replace(&mut self.folder, folder);
        let Some(running) = self.running.take() else {
            return;
        };
        // It does what it wants in the old one, and nobody hears of it.
        let _ = running.stop.send(());
        tokio::spawn(async move {
            let _ = running.served.await;
            for task in running.life.tasks() {
                let _ = task.await;
            }
            drop((running.router, before));
        });
    }

    /// Kills it now.
    pub fn kill(&self) {
        if let Some(running) = self.running.as_ref().filter(|one| !one.life.is_over()) {
            self.net.kill(&running.life);
        }
    }

    /// A request that is under way.
    pub fn asks(
        &self,
        method: Method,
        path: String,
        opened: Option<String>,
        body: Value,
    ) -> impl Future<Output = Option<Answer>> + Send + use<> {
        let running = self.running.as_ref().filter(|one| !one.life.is_over());
        let running = running.map(|one| (Arc::clone(&one.life), one.router.clone()));
        async move {
            let (life, router) = running?;
            ask(life, router, method, path, opened, body).await
        }
    }

    pub async fn ask(&self, method: Method, path: &str, body: Value) -> Option<Answer> {
        let asked = self.asks(method, path.to_owned(), None, body);
        // One that never ends is found by what it is asked for.
        tokio::time::timeout(Duration::from_secs(120), asked)
            .await
            .unwrap_or_else(|_| panic!("{} never answers {path}", self.name()))
    }

    pub async fn get(&self, path: &str) -> Option<Answer> {
        self.ask(Method::GET, path, Value::Null).await
    }

    /// Everything its log has, as it is in the file.
    pub fn log(&self) -> Vec<Logged> {
        let mut all: Vec<Logged> = Vec::new();
        if !self.path().exists() {
            return all;
        }
        let sql = open_reader(&self.path()).unwrap();
        loop {
            let after = all.last().map_or(0, |last| last.version);
            let page = whole_after(&sql, after).unwrap();
            if page.is_empty() {
                return all;
            }
            all.extend(page);
        }
    }
}
