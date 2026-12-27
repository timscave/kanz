//! A copy whose main server never answers, and that finds no room for an `offline.db`: what it says of itself,
//! and what whoever makes a change is told.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kanz_commands::queue::{Asked, Found};
use kanz_commands::sync::{Ask, SyncView};
use kanz_commands::{Caller, Clock, Commands, Limits, Unopened, Who, operation, sample};
use kanz_ops::{Code, Problem};
use kanz_store::{Follows, MainServer};
use kanz_sync::{Around, Asker, Following, Server, Wrote, computer};
use serde_json::{Value, json};
use tokio::sync::watch;

/// A copy whose main server never answers. An `offline.db` is only said to be made here.
#[derive(Clone)]
struct Here {
    commands: Arc<Commands>,
    /// Whether an `offline.db` finds no room. There is room for something small all the same.
    is_full: Arc<AtomicBool>,
    is_offline: Arc<AtomicBool>,
    /// How many files were served before the one that is served now. That is its name here.
    file: Arc<AtomicUsize>,
    /// Whether that one is damaged.
    is_damaged: Arc<AtomicBool>,
    /// Whether its files cannot be read.
    is_broken: Arc<AtomicBool>,
    /// How often one was to be made.
    tries: Arc<AtomicUsize>,
    /// The states that were told, one after the other.
    told: Arc<Mutex<Vec<String>>>,
}

impl Here {
    fn new(folder: &Path) -> Self {
        let path = folder.join("kanz.db");
        drop(sample::seed(&path, TimeZone::UTC).unwrap());
        let clock = Clock::fixed(TimeZone::UTC, 1_797_325_920);
        let commands = Commands::open(&path, clock, Limits::default()).unwrap();
        let follows = Follows {
            main: MainServer {
                address: "http://127.0.0.1:1".to_owned(),
                token: "the token of the device".to_owned(),
            },
            last: commands.holds().unwrap().last,
        };
        assert!(commands.follow_main(&follows, 0, "Connected").unwrap());
        Self {
            commands: Arc::new(commands),
            is_full: Arc::new(AtomicBool::new(true)),
            is_offline: Arc::default(),
            file: Arc::default(),
            is_damaged: Arc::default(),
            is_broken: Arc::default(),
            tries: Arc::default(),
            told: Arc::default(),
        }
    }

    fn asks(&self, key: &str) -> Asked {
        Asked {
            history: self.commands.history().to_owned(),
            operation: operation("assign").unwrap(),
            input: json!({"category": "Groceries", "add": 1, "idempotency_key": key}),
            caller: Caller::OWNER,
        }
    }

    fn told(&self) -> Vec<String> {
        self.told.lock().unwrap().clone()
    }
}

impl Server for Here {
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Commands) -> Result<T, Problem> + Send + 'static,
    ) -> Result<T, Problem> {
        if self.is_broken.load(Ordering::SeqCst) {
            return Err(Problem::new(Code::Internal, "The disk cannot be read."));
        }
        work(&self.commands)
    }

    async fn run_as_served<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Commands) -> Result<T, Problem> + Send + 'static,
    ) -> Result<(T, String), Problem> {
        Ok((self.run(work).await?, String::new()))
    }

    async fn replace<T: Send + 'static>(
        &self,
        _: impl FnOnce(Commands) -> (T, Result<Commands, Box<Unopened>>) + Send + 'static,
    ) -> Result<T, Problem> {
        unreachable!("nothing takes its place")
    }

    async fn go_offline(&self) -> Result<bool, Problem> {
        self.tries.fetch_add(1, Ordering::SeqCst);
        if self.is_full.load(Ordering::SeqCst) {
            return Err(Problem::new(
                Code::DiskFull,
                "The disk of this computer is full, so nothing was changed.",
            ));
        }
        Ok(!self.is_offline.swap(true, Ordering::SeqCst))
    }

    async fn show_what_waits(&self) -> Result<bool, Problem> {
        if self.is_damaged.swap(false, Ordering::SeqCst) {
            self.file.fetch_add(1, Ordering::SeqCst);
            return Ok(true);
        }
        match self.is_offline() || !self.commands.has_what_waits()? {
            true => Ok(false),
            false => self.go_offline().await,
        }
    }

    async fn come_back(&self) -> Result<(), Problem> {
        unreachable!("it never has everything")
    }

    fn is_offline(&self) -> bool {
        self.is_offline.load(Ordering::SeqCst)
    }

    fn serves(&self, opened: &str) -> bool {
        self.file.load(Ordering::SeqCst).to_string() == opened
    }

    fn clock(&self) -> &Clock {
        self.commands.clock()
    }

    fn around(&self) -> Arc<dyn Around> {
        computer()
    }

    fn tell(&self, view: &SyncView) {
        let view = serde_json::to_value(view).unwrap();
        let text = |name: &str| view[name].as_str().unwrap_or_default().to_owned();
        let state = format!("{} {}", text("state"), text("reason"));
        let mut told = self.told.lock().unwrap();
        if told.last() != Some(&state) {
            told.push(state);
        }
    }

    fn changed_its_role(&self) {}
}

fn by() -> Asker {
    Asker {
        who: Who::Owner,
        history: String::new(),
    }
}

/// `able` is said once this machine could write what it has to. A little room on a disk that is too full for the
/// file is not that, and nobody sees the state jump with each try.
#[tokio::test(flavor = "multi_thread")]
async fn a_disk_that_is_full_is_so_until_the_file_could_be_made() {
    let folder = tempfile::tempdir().unwrap();
    let here = Here::new(folder.path());
    let Ok(Some(Found::Queued(row))) = here.commands.queue(&here.asks("first"), None) else {
        panic!("it is not queued");
    };
    let (_stop, stopped) = watch::channel(false);
    let following = Following::start(here.clone(), true, stopped);
    let try_now = async || {
        following
            .call(Ask::SyncNow, Value::Null, by())
            .await
            .unwrap()
            .0
    };
    for tries in 1..=4 {
        let sync = try_now().await;
        assert_eq!(sync["reason"], "disk_full", "{sync}");
        assert_eq!(sync["queued"], 1);
        assert!(
            here.tries.load(Ordering::SeqCst) <= tries + 1,
            "at each try"
        );
    }
    let full = "needs_attention disk_full".to_owned();
    assert_eq!(here.told().last(), Some(&full));
    let jumps = here.told().iter().filter(|one| **one == full).count();
    assert_eq!(jumps, 1, "{:?}", here.told());

    // Whoever asks meanwhile is told what is true of their change.
    let told = following.write(here.asks("first"), Some(row)).await;
    assert_eq!(told.unwrap(), Wrote::Queued(row));
    let new = following.write(here.asks("new"), None).await.unwrap_err();
    assert_eq!(new.code, Code::DiskFull);

    here.is_full.store(false, Ordering::SeqCst);
    let sync = try_now().await;
    assert_eq!(
        (&sync["state"], &sync["reason"]),
        (&json!("offline"), &Value::Null)
    );
    assert!(here.is_offline());
    assert_eq!(
        following.write(here.asks("new"), None).await.unwrap(),
        Wrote::Again
    );
}

/// A change that was made here is all it takes. The main server need not answer for that.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_that_was_made_ends_what_kept_this_computer_from_it() {
    let folder = tempfile::tempdir().unwrap();
    let here = Here::new(folder.path());
    let (_stop, stopped) = watch::channel(false);
    let following = Following::start(here.clone(), true, stopped);
    let new = following.write(here.asks("new"), None).await.unwrap_err();
    assert_eq!(new.code, Code::DiskFull);
    let how = async || {
        following
            .call(Ask::GetSync, Value::Null, by())
            .await
            .unwrap()
            .0
    };
    assert_eq!(how().await["reason"], "disk_full");
    following.made();
    let begun = std::time::Instant::now();
    while how().await["state"] != "offline" {
        assert!(begun.elapsed().as_secs() < 20, "{}", how().await);
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

/// Several requests find at the same moment that the `offline.db` is damaged. It is made again for the first of them,
/// and nobody is told to look after a disk that is fine. What fails on the file that is there then is something else.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_is_gone_calls_for_nobody() {
    let folder = tempfile::tempdir().unwrap();
    let here = Here::new(folder.path());
    here.is_offline.store(true, Ordering::SeqCst);
    let (_stop, stopped) = watch::channel(false);
    let following = Following::start(here.clone(), true, stopped);
    // Whatever was said before it is heard before it.
    let try_now = async || {
        let now = following.call(Ask::SyncNow, Value::Null, by());
        now.await.unwrap().0
    };
    assert_eq!(try_now().await["state"], "offline");
    here.is_damaged.store(true, Ordering::SeqCst);
    let damaged = Problem::new(Code::Internal, "The budget file is damaged.");
    for _ in 0..3 {
        following.failed(&damaged, "0");
    }
    assert_eq!(try_now().await["state"], "offline");
    assert_eq!(here.file.load(Ordering::SeqCst), 1);
    assert_eq!(here.told(), ["offline "]);

    following.failed(&damaged, "1");
    assert_eq!(try_now().await["reason"], "unable");
}

/// R13: a write that comes with no row, since its first try had none when somebody looked. What is said of it is
/// looked for once more, whichever way it ends.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_hears_that_nothing_was_changed_when_it_is_queued() {
    let folder = tempfile::tempdir().unwrap();
    let here = Here::new(folder.path());
    let Ok(Some(Found::Queued(row))) = here.commands.queue(&here.asks("first"), None) else {
        panic!("it is not queued");
    };
    let (stop, stopped) = watch::channel(false);
    let following = Following::start(here.clone(), true, stopped);

    // Without a connection.
    let told = following.write(here.asks("first"), None).await;
    assert_eq!(told.unwrap(), Wrote::Queued(row));
    let new = following.write(here.asks("new"), None).await.unwrap_err();
    assert!(new.message.ends_with("so nothing was changed."), "{new}");
    let mut other = here.asks("first");
    other.input["add"] = json!(2);
    following.write(other, None).await.unwrap_err();

    // As the server stops, and nobody takes it any more.
    stop.send(true).unwrap();
    following.ended().await;
    let told = following.write(here.asks("first"), None).await;
    assert_eq!(told.unwrap(), Wrote::Queued(row));
    let new = following.write(here.asks("new"), None).await.unwrap_err();
    assert_eq!(new.message, "Kanz stopped in the middle of it.");
    assert_eq!(here.commands.machine().waiting().unwrap().len(), 1);

    // Nobody knows.
    here.is_broken.store(true, Ordering::SeqCst);
    let told = following.write(here.asks("first"), None).await.unwrap_err();
    assert_eq!(told.message, "The disk cannot be read.");
}
