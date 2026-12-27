//! A computer with Kanz on it, which starts, stops and is killed while the others go on.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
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
use kanz_ops::Problem;
use kanz_store::{Logged, Numbers, offline_file, open_reader, whole_after};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::judge::{Why, named};
use crate::ledger::More;
use crate::net::{ByTurns, Computer, Life, Looker, NAMES, Net, What, as_one, folder};
use crate::steps::{MAIN, OTHER};
use crate::world::BLOCKED_ENDS;

/// 15 December 2026, at 09:12 in London.
const NOW: i64 = 1_797_325_920;

const TOKEN: &str = "the-token-of-this-launch";

/// The answer to a request: the status, `Kanz-Opened` and the body.
#[derive(Clone, Debug)]
pub struct Answer {
    /// When it came: see [`Net::tick`].
    pub at: u32,
    pub status: u16,
    pub opened: String,
    /// The history of the budget that it is of. `Kanz-Opened` has it, but for a first answer that was found in
    /// `kanz.db` (R51): then it has the one that the request came to, and that may have been left since.
    pub history: String,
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
        at: 0,
        status,
        history: opened.split('-').next().unwrap().to_owned(),
        opened,
        body,
    })
}

/// A request that is under way, to a machine that runs.
fn asks(
    net: &Arc<Net>,
    at: Option<(Arc<Life>, Router)>,
    method: Method,
    path: String,
    opened: Option<String>,
    body: Value,
) -> ByTurns<Option<Answer>> {
    let now = Arc::clone(net);
    ByTurns::new(net, async move {
        let (life, router) = at?;
        let (net, who) = (now, life.who);
        let before = net.has_shown(who);
        let what = match body["idempotency_key"].as_str() {
            Some(key) => What::Write(key.to_owned()),
            None if path == "/v1/snapshot" => What::Look,
            None => What::Else,
        };
        let _asks = net.is_asked(who, what);
        let what = format!("{method} {path}");
        let queue = life.folder.join("queue.db");
        let mut answer = ask(life, router, method, path, opened, body).await?;
        if answer.opened.ends_with("-before") {
            answer.history = Knows::read(&queue)?.history;
        }
        answer.at = net.tick();
        net.shows(who, &before, &what, &answer);
        Some(answer)
    })
}

/// The two files of a data folder.
type Files = Vec<(String, Vec<u8>)>;

/// Two main servers with a small budget each: two accounts, a loan, three categories. The same numbers
/// stand for other records in the two. Every run starts from a copy of them.
static BUDGETS: LazyLock<[Files; 2]> = LazyLock::new(|| {
    let first = ["Current", "Cash", "Daily", "Food", "Fun", "Debt", "Car"];
    let other = ["Purse", "Joint", "Trip", "Hotel", "Train", "Bills", "House"];
    [made(first), made(other)]
});

fn made([current, cash, daily, food, fun, debt, car]: [&str; 7]) -> Files {
    use serde_json::json;
    let folder = folder();
    let path = folder.path().join("kanz.db");
    let clock = Clock::fixed(TimeZone::UTC, NOW - 20 * 86_400);
    let commands = Commands::open(&path, clock, Limits::default()).unwrap();
    let setup = |input: Value| ("manage_setup", input);
    for (name, input) in [
        (
            "start_budget",
            json!({"currency": "MAD", "account": {"name": current, "balance": 10_000}}),
        ),
        setup(
            json!({"action": "add", "what": "account", "kind": "cash", "name": cash, "balance": 500}),
        ),
        setup(json!({"action": "add", "what": "group", "name": daily})),
        setup(json!({"action": "add", "what": "category", "name": food, "group": daily})),
        setup(json!({"action": "add", "what": "category", "name": fun, "group": daily})),
        setup(json!({"action": "add", "what": "category", "name": debt, "group": daily})),
        setup(
            json!({"action": "add", "what": "account", "name": car, "balance": 5_000,
            "loan": {"kind": "interest", "rate": 6.5, "payment": 200, "category": debt}}),
        ),
        ("assign", json!({"category": food, "amount": 800})),
        (
            "add_transaction",
            json!({"amount": 120, "account": current, "title": "Shop", "category": food}),
        ),
    ] {
        let made = commands.call(name, input.clone(), kanz_commands::Caller::OWNER);
        made.unwrap_or_else(|problem| panic!("{name} {input}: {problem}"));
    }
    drop(commands);
    let read = |name: &str| {
        let bytes = std::fs::read(folder.path().join(name)).unwrap();
        (name.to_owned(), bytes)
    };
    ["kanz.db", "queue.db"].map(read).into()
}

/// A change that waits in `queue.db`, or waited there.
#[derive(Clone, Debug)]
pub struct Row {
    /// Goes up with each one that is queued.
    pub id: i64,
    pub state: String,
    pub based_on: u64,
    /// The records that it replaces, by their names.
    pub replaces: BTreeSet<String>,
    /// The version it has in the budget.
    version: Option<i64>,
    /// Why it is a conflict.
    why: Option<String>,
    /// Whether it still has what was asked.
    has_input: bool,
}

/// What a row says of a change that is not in the budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    /// It was not made, and why.
    NotMade(Why),
    /// A person left it out.
    LeftOut,
    /// It was in the budget once.
    WasThere,
    /// It is not over.
    Waits,
}

impl Row {
    pub fn says(&self) -> Says {
        match (&*self.state, self.version) {
            ("saved", None) | ("conflict", _) => Says::NotMade(Why::of(self.why.as_deref())),
            // A backup took it away (R45). Nobody can keep it from here.
            ("dropped", None) if !self.has_input => Says::WasThere,
            ("dropped", None) => Says::LeftOut,
            ("saved", Some(_)) | ("dropped", _) => Says::WasThere,
            _ => Says::Waits,
        }
    }

    pub fn is_left_out(&self) -> bool {
        self.says() == Says::LeftOut
    }

    /// The budget was already as it would have left it.
    pub fn had_nothing_to_do(&self) -> bool {
        self.state == "saved" && self.version.is_none()
    }

    /// Whether it is still going to be made.
    pub fn waits(&self) -> bool {
        matches!(self.state.as_str(), "queued" | "sent")
    }
}

/// What `queue.db` of a machine says.
#[derive(Clone, Debug)]
pub struct Knows {
    /// What its keys begin with.
    pub name: String,
    /// Which budget is here.
    pub budget: Option<String>,
    /// The first part of `Kanz-Opened`.
    pub history: String,
    /// How often the budget here was replaced, and the most that this machine heard of.
    pub replaced: i64,
    pub seen: i64,
    pub main: Option<String>,
    pub queue: BTreeMap<String, Row>,
}

impl Knows {
    pub fn is_copy(&self) -> bool {
        self.main.is_some()
    }

    pub fn read(path: &Path) -> Option<Self> {
        let sql = open_reader(path).ok()?;
        let read = |table: &str| {
            let what = "name, budget, history, replaced, seen, main_address";
            sql.query_row(&format!("SELECT {what} FROM {table}"), [], |row| {
                Ok(Self {
                    name: row.get(0)?,
                    budget: row.get(1)?,
                    history: row.get(2)?,
                    replaced: row.get(3)?,
                    seen: row.get(4)?,
                    main: row.get(5)?,
                    queue: BTreeMap::new(),
                })
            })
            .ok()
        };
        // It may be hidden from the machine just now.
        let mut knows = read("machine").or_else(|| read("hidden_machine"))?;
        let mut rows = sql
            .prepare("SELECT key, state, based_on, version, why, id, touches, input IS NOT NULL FROM queue")
            .unwrap();
        let rows = rows.query_map([], |row| {
            let based_on: i64 = row.get(2)?;
            let state = row.get(1)?;
            let based_on = u64::try_from(based_on).unwrap();
            let (version, why) = (row.get(3)?, row.get(4)?);
            let touches: String = row.get(6)?;
            let touches: Vec<Vec<Value>> = serde_json::from_str(&touches).unwrap();
            let replaces = |one: &&Vec<Value>| one.last() == Some(&Value::from("replaces"));
            let row_of_it = Row {
                replaces: touches
                    .iter()
                    .filter(replaces)
                    .map(|one| named(one))
                    .collect(),
                id: row.get(5)?,
                state,
                based_on,
                version,
                why,
                has_input: row.get(7)?,
            };
            Ok((row.get(0)?, row_of_it))
        });
        knows.queue = rows.unwrap().collect::<Result<_, _>>().unwrap();
        Some(knows)
    }
}

impl Machine {
    pub fn new(net: &Arc<Net>, who: usize) -> Self {
        let folder = folder();
        let budget = match who {
            MAIN => &BUDGETS[0][..],
            OTHER => &BUDGETS[1],
            _ => &[],
        };
        for (name, bytes) in budget {
            std::fs::write(folder.path().join(name), bytes).unwrap();
        }
        // One is ahead of the main server and the other behind, so that it is another day there now
        // and then.
        let zone = TimeZone::fixed(offset([0, 9, -10, 1][who]));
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

    /// The clock on the wall goes wrong.
    pub fn is_wrong_by(&mut self, days: i16) {
        self.shift += i64::from(days) * 86_400;
        self.looks_at_the_clock();
    }

    /// Another computer in its place, with an empty folder.
    pub fn is_new(&mut self) {
        assert!(self.running.is_none());
        self.folder = folder();
    }

    pub fn knows(&self) -> Option<Knows> {
        Knows::read(&self.path().with_file_name("queue.db"))
    }

    /// What the table of who it is is called, while the machine must not find it.
    pub fn is_hidden(&self) -> Option<String> {
        let sql = open_reader(&self.path().with_file_name("queue.db")).ok()?;
        let says =
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name = 'hidden_machine'";
        sql.query_row(says, [], |row| row.get(0)).ok()
    }

    /// The lists of changes that were kept with a budget that another one took the place of.
    pub fn lists(&self) -> BTreeSet<PathBuf> {
        let is_one = |path: &PathBuf| path.to_string_lossy().ends_with(".queue.db");
        self.kept().filter(is_one).collect()
    }

    fn kept(&self) -> impl Iterator<Item = PathBuf> + use<> {
        let all = std::fs::read_dir(self.folder.path().join("backups"));
        all.into_iter().flatten().flatten().map(|one| one.path())
    }

    /// The backups and the budgets that were replaced, the newest first.
    pub fn backups(&self) -> Vec<PathBuf> {
        let is_one = |path: &PathBuf| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.ends_with(".db") && !name.ends_with(".queue.db")
        };
        // One that has what cannot be read is of no use to anybody.
        let can_be_read = |path: &PathBuf| log_of(path).is_some();
        let mut all: Vec<_> = self.kept().filter(is_one).filter(can_be_read).collect();
        all.sort();
        all.reverse();
        all
    }

    /// Restores a backup, as the command does while the server is off. Nothing when it was killed
    /// meanwhile.
    pub fn restores(&self, backup: &Path) -> Option<Result<(), Problem>> {
        assert!(self.running.is_none());
        self.looks_at_the_clock();
        let life = Life::new(self.who, self.folder.path(), &self.clock);
        life.restores.store(true, Ordering::Relaxed);
        let now = self.clock.now();
        let restored = as_one(&life, || kanz_commands::restore(&self.path(), backup, now));
        (!life.is_over()).then(|| restored.map(drop))
    }

    /// As `kanz promote` does on the files. Whom it has to tell is told once it runs again.
    /// The disk may fail as `queue.db` is to say what was made of what waited.
    pub fn takes_over(&self, fails: bool) -> Result<(), Problem> {
        assert!(self.running.is_none());
        self.looks_at_the_clock();
        let life = Life::new(self.who, self.folder.path(), &self.clock);
        as_one(&life, || {
            let commands = Commands::open(&self.path(), Arc::clone(&self.clock), Limits::default());
            let commands = commands.unwrap_or_else(|problem| panic!("{}: {problem}", self.name()));
            if fails {
                let queue = rusqlite::Connection::open(self.path().with_file_name("queue.db"));
                queue.unwrap().execute_batch(BLOCKED_ENDS).unwrap();
            }
            commands.take_over(0, "Became the main server").map(drop)
        })
    }

    pub fn name(&self) -> &'static str {
        NAMES[self.who]
    }

    pub fn path(&self) -> PathBuf {
        self.folder.path().join("kanz.db")
    }

    /// The budget file that is shown with this version: only an `offline.db` has a temporary one (R20).
    pub fn file_of(&self, version: u64) -> PathBuf {
        match version < Numbers::TEMPORARY.version {
            true => self.path(),
            false => offline_file(&self.path()),
        }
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
        let life = Life::new(self.who, self.folder.path(), &self.clock);
        self.net.note(format!("{} starts", self.name()));
        let commands = as_one(&life, || {
            let commands = Commands::open(&self.path(), Arc::clone(&self.clock), Limits::default());
            let commands = commands.unwrap_or_else(|problem| panic!("{}: {problem}", self.name()));
            commands.make_what_waits().unwrap();
            self.net.breaks(&self.path().with_file_name("queue.db"));
            commands
        });
        if life.is_over() {
            // It was killed while it opened its files. The folder is another one by now.
            return;
        }
        let around = Computer::new(&self.net, &life);
        // It makes an `offline.db` of what waits, and can set some of that aside.
        let api = as_one(&life, || {
            Api::within(Arc::new(commands), TOKEN.to_owned(), Arc::new(around))
        });
        if life.is_over() {
            return;
        }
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
        // One piece of work can bring the next one, such as the budget that takes the place of this one.
        let mut idle = 0;
        while idle < 100 {
            let tasks = running.life.tasks();
            idle = if tasks.is_empty() { idle + 1 } else { 0 };
            for task in tasks {
                task.await.unwrap();
            }
            tokio::task::yield_now().await;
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
    ) -> ByTurns<Option<Answer>> {
        asks(&self.net, self.at(), method, path, opened, body)
    }

    /// Its life, and what answers there.
    fn at(&self) -> Option<(Arc<Life>, Router)> {
        let running = self.running.as_ref().filter(|one| !one.life.is_over());
        running.map(|one| (Arc::clone(&one.life), one.router.clone()))
    }

    /// Looks at the budget each time that it is called, up to the end of this life.
    pub fn looker(&self) -> Looker {
        let (net, at) = (Arc::clone(&self.net), self.at());
        Box::new(move || {
            let path = "/v1/snapshot".to_owned();
            asks(&net, at.clone(), Method::GET, path, None, Value::Null)
        })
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

    /// The stamps of its log, the first one being that of version 1.
    pub fn stamps(&self) -> Vec<String> {
        self.texts("SELECT stamp FROM applications ORDER BY version")
    }

    /// The keys in its log.
    pub fn keys(&self) -> BTreeSet<String> {
        let keys = "SELECT idempotency_key FROM applications WHERE idempotency_key IS NOT NULL";
        self.texts(keys).into_iter().collect()
    }

    /// Nothing when the budget is not there or cannot be read.
    fn texts(&self, says: &str) -> Vec<String> {
        let read = || {
            let sql = open_reader(&self.path()).ok()?;
            let mut sql = sql.prepare(says).ok()?;
            let all = sql.query_map([], |row| row.get(0)).ok()?;
            all.collect::<Result<Vec<_>, _>>().ok()
        };
        match self.path().exists() {
            true => read().unwrap_or_default(),
            false => Vec::new(),
        }
    }

    /// Everything its log has, as it is in the file.
    pub fn log(&self) -> Vec<Logged> {
        match self.path().exists() {
            true => log_of(&self.path()).unwrap(),
            false => Vec::new(),
        }
    }
}

/// Nothing when something in it cannot be read.
pub fn log_of(path: &Path) -> Option<Vec<Logged>> {
    let mut all: Vec<Logged> = Vec::new();
    let sql = open_reader(path).ok()?;
    loop {
        let after = all.last().map_or(0, |last| last.version);
        let page = whole_after(&sql, after).ok()?;
        if page.is_empty() {
            return Some(all);
        }
        all.extend(page);
    }
}

/// The same without the changes that cannot be read. Nobody knows what one of these made.
pub fn what_can_be_read(path: &Path) -> Vec<Logged> {
    let sql = open_reader(path).unwrap();
    let versions = "SELECT version FROM applications ORDER BY version";
    let mut versions = sql.prepare(versions).unwrap();
    let versions = versions.query_map([], |row| row.get::<_, i64>(0)).unwrap();
    let mut all: Vec<Logged> = Vec::new();
    for version in versions.map(|one| u64::try_from(one.unwrap()).unwrap()) {
        if all.last().is_none_or(|last| last.version < version) {
            all.extend(whole_after(&sql, version - 1).unwrap_or_default());
        }
    }
    all
}

/// The stamps in a budget file, up to the version that the main server has given last, and what an `offline.db` has
/// more. Nothing when something in it cannot be read.
pub fn has(path: &Path) -> Option<(Vec<String>, More)> {
    let sql = open_reader(path).ok()?;
    let real = "SELECT stamp FROM applications WHERE version < ?1 ORDER BY version";
    let first = i64::try_from(Numbers::TEMPORARY.version).unwrap();
    let mut stamps = sql.prepare(real).ok()?;
    let stamps = stamps.query_map([first], |row| row.get(0)).ok()?;
    let stamps = stamps.collect::<Result<Vec<_>, _>>().ok()?;
    let mut more = More::default();
    // One that cannot be read any more says nothing of what it made, and those after it do.
    let (mut after, all) = (0, stamps.len() as u64);
    while after < all {
        let page = whole_after(&sql, after).unwrap_or_default();
        let real = page.iter().take_while(|one| one.version <= all);
        real.for_each(|one| more.knows(one));
        after = page.last().map_or(after + 1, |last| last.version);
    }
    let mut last = Numbers::TEMPORARY.version - 1;
    loop {
        let page = whole_after(&sql, last).ok()?;
        for one in &page {
            last = one.version;
            more.adds(one);
        }
        if page.is_empty() {
            return Some((stamps, more));
        }
    }
}
