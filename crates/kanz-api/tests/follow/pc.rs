//! A computer with Kanz on it: a folder, and a server that is started and stopped. Its budget is not
//! kept by the test, since the server may replace it.

use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use kanz_api::Api;
use kanz_commands::{Clock, Commands, Limits, new_device_token, restore, sample, token_hash};
use kanz_relay::Relay;
use kanz_store::{Logged, copy_file, open_reader, whole_after};
use kanz_sync::promote::{Promoted, Promotion, Yes, promote};
use kanz_sync::{Address, Around, Connects};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// 15 December 2026, at 09:12.
pub const NOW: i64 = 1_797_325_920;

pub const TOKEN: &str = "the-token-of-this-launch";

pub struct Pc {
    pub folder: tempfile::TempDir,
    pub clock: Arc<Clock>,
    running: Option<Running>,
}

/// The computer that the tests run on. It tells an old main server more often, since no test waits for five
/// minutes.
struct Hurried;

impl Around for Hurried {
    fn connect(&self, address: &Address) -> Connects {
        kanz_sync::computer().connect(address)
    }

    fn tells_every(&self) -> Duration {
        Duration::from_millis(200)
    }
}

struct Running {
    runtime: Runtime,
    api: Api,
    url: String,
    network: SocketAddr,
    stop: oneshot::Sender<()>,
    served: Vec<JoinHandle<()>>,
}

/// Writes one file into another that Kanz has open, which stays as long as it was. `cp` makes it empty first, and
/// a read in that very moment ends the program with SIGBUS, since the file is mapped. Here all the tests end then.
pub fn write_over(from: &Path, path: &Path) {
    let from = std::fs::read(from).unwrap();
    let mut to = std::fs::File::options();
    let to = to.write(true).create(true).truncate(false).open(path);
    to.unwrap().write_all(&from).unwrap();
}

pub fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(60)));
    config.build().into()
}

/// The status, `Kanz-Opened` and the answer of the machine at `url`, for as long as it answers.
pub fn hear(url: &str, method: &str, path: &str, body: &Value) -> (u16, String, Value) {
    let request = ureq::http::Request::builder()
        .method(method)
        .uri(format!("{url}{path}"))
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("content-type", "application/json");
    let body = if body.is_null() {
        Vec::new()
    } else {
        body.to_string().into_bytes()
    };
    let mut answer = agent().run(request.body(body).unwrap()).unwrap();
    let opened = answer.headers().get("kanz-opened");
    let opened = opened.map_or(String::new(), |one| one.to_str().unwrap().to_owned());
    let text = answer.body_mut().with_config().limit(100_000_000);
    let text = text.read_to_string().unwrap();
    let answer_as = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (answer.status().as_u16(), opened, answer_as)
}

/// Waits until something is so. It says what when it never is.
pub fn until(what: &str, mut is_so: impl FnMut() -> bool) -> Duration {
    let begun = Instant::now();
    while !is_so() {
        assert!(begun.elapsed() < Duration::from_secs(20), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
    begun.elapsed()
}

/// Everything the log of a budget has, as it is in the file.
pub fn log_of(path: &Path) -> Vec<String> {
    let sql = open_reader(path).unwrap();
    let mut all: Vec<Logged> = Vec::new();
    loop {
        let after = all.last().map_or(0, |last| last.version);
        let page = whole_after(&sql, after).unwrap();
        if page.is_empty() {
            break;
        }
        all.extend(page);
    }
    all.iter()
        .map(|one| serde_json::to_string(one).unwrap())
        .collect()
}

impl Pc {
    /// One with this data folder.
    pub fn on(folder: tempfile::TempDir) -> Self {
        let clock = Arc::new(Clock::fixed(TimeZone::UTC, NOW));
        let mut pc = Self {
            folder,
            clock,
            running: None,
        };
        pc.start();
        pc
    }

    /// One where Kanz was never opened.
    pub fn empty() -> Self {
        Self::on(tempfile::tempdir().unwrap())
    }

    pub fn with_the_sample() -> Self {
        let folder = tempfile::tempdir().unwrap();
        drop(sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap());
        Self::on(folder)
    }

    /// One with a small budget of its own.
    pub fn with_another() -> Self {
        let pc = Self::empty();
        pc.set_up("Cash");
        pc
    }

    /// Starts a budget with one account and one category.
    pub fn set_up(&self, account: &str) {
        let start = json!({"currency": "MAD", "account": {"name": account, "balance": 10_000}});
        let mut all = vec![("/v1/start", start)];
        for (what, name) in [("group", "Daily"), ("category", "Groceries")] {
            let mut add = json!({"action": "add", "what": what, "name": name});
            if what == "category" {
                add["group"] = json!("Daily");
            }
            all.push(("/v1/setup", add));
        }
        for (path, body) in all {
            let (status, answer) = self.ask("POST", path, &body);
            assert_eq!(status, 200, "{answer}");
        }
    }

    pub fn start(&mut self) {
        let commands = Commands::open(&self.budget(), Arc::clone(&self.clock), Limits::default());
        let commands = commands.unwrap();
        // As `kanz serve` does.
        let _ = commands.make_what_waits();
        let runtime = Runtime::new().unwrap();
        let api = Api::within(Arc::new(commands), TOKEN.to_owned(), Arc::new(Hurried));
        let listen = || runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let (here, network) = (listen(), listen());
        let url = format!("http://{}", here.local_addr().unwrap());
        let at = network.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let serve = api.clone().serve(here, async {
            let _ = stopped.await;
        });
        let served = vec![
            runtime.spawn(async { serve.await.unwrap() }),
            runtime.spawn(api.clone().serve_devices(network)),
        ];
        self.running = Some(Running {
            runtime,
            api,
            url,
            network: at,
            stop,
            served,
        });
    }

    /// Stops it as the system does.
    pub fn stop(&mut self) {
        let running = self.running.take().unwrap();
        let _ = running.stop.send(());
        for one in running.served {
            running.runtime.block_on(one).unwrap();
        }
        drop(running.api);
    }

    /// Backs its budget up and restores that at once, so the budget is what it was and counts one more.
    pub fn restores_itself(&mut self) {
        let backup = self.file("of-now.db");
        copy_file(&self.budget(), &backup).unwrap();
        self.stop();
        restore(&self.budget(), &backup, self.clock.now()).unwrap();
        std::fs::remove_file(backup).unwrap();
        self.start();
    }

    /// Makes this copy the main server, as `kanz promote` does with both yeses.
    pub fn is_promoted(&mut self) -> Promoted {
        if self.running.is_some() {
            self.stop();
        }
        let commands = Commands::open(&self.budget(), Arc::clone(&self.clock), Limits::default());
        let yes = Yes {
            yes: true,
            even_if_it_answers: true,
        };
        let done =
            Runtime::new()
                .unwrap()
                .block_on(promote(&commands.unwrap(), Arc::new(Hurried), yes));
        self.start();
        match done.unwrap() {
            Promotion::Done(promoted) => promoted,
            Promotion::Asks(_, problem) => panic!("{problem:?}"),
        }
    }

    /// How many times the budget was replaced, as `queue.db` knows it, and the most that it heard of.
    pub fn counts(&self) -> (i64, i64) {
        let queue = open_reader(&self.file("queue.db")).unwrap();
        let counts = "SELECT replaced, seen FROM machine";
        let row = queue.query_row(counts, [], |row| Ok((row.get(0)?, row.get(1)?)));
        row.unwrap()
    }

    fn running(&self) -> &Running {
        self.running.as_ref().unwrap()
    }

    /// Where the owner reaches it.
    pub fn here(&self) -> String {
        self.running().url.clone()
    }

    /// Where its devices reach it.
    pub fn network(&self) -> SocketAddr {
        self.running().network
    }

    pub fn budget(&self) -> PathBuf {
        self.file("kanz.db")
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn hear(&self, method: &str, path: &str, body: &Value) -> (u16, String, Value) {
        hear(&self.running().url, method, path, body)
    }

    /// `Kanz-Opened` of the budget that is served.
    pub fn opened(&self) -> String {
        self.hear("GET", "/v1/overview", &Value::Null).1
    }

    pub fn ask(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let (status, _, answer) = self.hear(method, path, body);
        (status, answer)
    }

    pub fn get(&self, path: &str) -> Value {
        let (status, answer) = self.ask("GET", path, &Value::Null);
        assert_eq!(status, 200, "GET {path}: {answer}");
        answer
    }

    /// Makes a change.
    pub fn assign(&self, add: i64) -> Value {
        let (status, answer) = self.ask(
            "POST",
            "/v1/assign",
            &json!({"category": "Groceries", "add": add}),
        );
        assert_eq!(status, 200, "{answer}");
        answer
    }

    pub fn sync(&self) -> Value {
        self.get("/v1/sync")
    }

    /// Has it try now. How it is after that.
    pub fn sync_now(&self) -> Value {
        let (status, answer) = self.ask("POST", "/v1/sync/now", &Value::Null);
        assert_eq!(status, 200, "{answer}");
        answer
    }

    /// The version of the budget that is served.
    pub fn version(&self) -> u64 {
        self.get("/v1/snapshot")["version"].as_u64().unwrap()
    }

    /// Waits until its last changes are in `kanz.db` itself. They are only in the log for 2 seconds at most,
    /// and an older file that has the very bytes of this one cannot be known for that long.
    pub fn has_put_them_in(&self) {
        let version = self.version();
        let file = format!("file:{}?immutable=1", self.budget().display());
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
        until("the changes are in the file", || {
            let last = "SELECT max(version) FROM applications";
            let alone = Connection::open_with_flags(&file, flags)
                .and_then(|file| file.query_row(last, [], |row| row.get::<_, i64>(0)));
            alone.is_ok_and(|alone| alone.unsigned_abs() == version)
        });
    }

    /// The state, and the reason when a person has to look.
    pub fn state(&self) -> String {
        let sync = self.sync();
        let text = |name: &str| sync[name].as_str().unwrap_or_default().to_owned();
        format!("{} {}", text("state"), text("reason"))
            .trim()
            .to_owned()
    }

    /// Waits until it has all of another one. It says how long that took.
    pub fn gets_all_of(&self, main: &Self) -> Duration {
        let version = main.version();
        until("it has everything", || self.version() == version)
    }

    /// Lets a device in that comes to this address. The file that `kanz devices add` would write.
    pub fn device_for(&self, address: SocketAddr) -> PathBuf {
        let token = new_device_token();
        let added = json!({"name": "Laptop", "token_hash": token_hash(&token)});
        let (status, answer) = self.ask("POST", "/v1/admin/devices", &added);
        assert_eq!(status, 200, "{answer}");
        let file = self.file(&format!("device-{}.kanz", answer["device"]));
        // `kanz devices add` tells it to nobody else.
        let written = json!({
            "kanz": "device", "name": "Laptop", "address": format!("http://{address}"),
            "token": token,
        });
        std::fs::write(&file, written.to_string()).unwrap();
        file
    }

    pub fn connect_with(&self, file: &Path, replace: bool) -> (u16, Value) {
        self.ask(
            "PUT",
            "/v1/sync/main",
            &json!({"file": file, "replace": replace}),
        )
    }

    /// Makes this one a copy of another one, through a relay.
    pub fn follow(&self, main: &Self) -> Relay {
        let relay = Relay::start(main.network()).unwrap();
        let file = main.device_for(relay.address());
        let (status, answer) = self.connect_with(&file, false);
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer["sync"]["state"], "connected", "{answer}");
        relay
    }

    /// The names in a folder of it.
    pub fn names(&self, folder: &str) -> Vec<String> {
        let Ok(all) = std::fs::read_dir(self.file(folder)) else {
            return Vec::new();
        };
        let mut all: Vec<_> = all
            .map(|one| one.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    }

    /// Everything its log has, as it is in the file.
    pub fn log(&self) -> Vec<String> {
        log_of(&self.budget())
    }

    /// That it adds up and has what another one has.
    pub fn is_like(&self, other: &Self) {
        self.adds_up();
        let (here, there) = (self.log(), other.log());
        assert_eq!(here.len(), there.len());
        for (here, there) in here.iter().zip(&there) {
            assert_eq!(here, there);
        }
    }

    /// `kanz check`.
    pub fn adds_up(&self) {
        let (status, checked) = self.ask("POST", "/v1/admin/check", &Value::Null);
        assert_eq!(status, 200, "{checked}");
        assert_eq!(checked["fine"], true, "{checked}");
    }

    /// The names of `/v1/events` from now on, with their data.
    pub fn events(&self) -> impl Iterator<Item = (String, Value)> + use<> {
        let answer = agent()
            .get(format!("{}/v1/events", self.running().url))
            .header("authorization", format!("Bearer {TOKEN}"))
            .call()
            .unwrap();
        assert_eq!(answer.status(), 200);
        let mut lines = BufReader::new(answer.into_body().into_reader()).lines();
        std::iter::from_fn(move || {
            let mut name = String::new();
            loop {
                let line = lines.next()?.ok()?;
                match line.split_once(": ") {
                    Some(("event", event)) => event.clone_into(&mut name),
                    Some(("data", data)) => {
                        return Some((name, serde_json::from_str(data).unwrap()));
                    }
                    _ => {}
                }
            }
        })
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        if self.running.is_some() && !std::thread::panicking() {
            self.stop();
        }
    }
}
