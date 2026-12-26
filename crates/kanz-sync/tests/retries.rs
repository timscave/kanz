//! R13: a write that comes with no row, since its first try had none when somebody looked. What is said
//! of it is looked for once more, whichever way it ends.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::tz::TimeZone;
use kanz_commands::queue::{Asked, Found};
use kanz_commands::sync::SyncView;
use kanz_commands::{Caller, Clock, Commands, Limits, Unopened, operation, sample};
use kanz_ops::{Code, Problem};
use kanz_store::{Follows, MainServer};
use kanz_sync::{Around, Following, Server, Wrote, computer};
use serde_json::json;
use tokio::sync::watch;

/// A copy whose main server never answers, and that has no room for an `offline.db`.
#[derive(Clone)]
struct Here {
    commands: Arc<Commands>,
    /// Whether its files cannot be read.
    is_broken: Arc<AtomicBool>,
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
            is_broken: Arc::default(),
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

    async fn replace<T: Send + 'static>(
        &self,
        _: impl FnOnce(Commands) -> (T, Result<Commands, Box<Unopened>>) + Send + 'static,
    ) -> Result<T, Problem> {
        unreachable!("nothing takes its place")
    }

    async fn go_offline(&self) -> Result<bool, Problem> {
        Err(Problem::new(
            Code::DiskFull,
            "The disk of this computer is full, so nothing was changed.",
        ))
    }

    async fn show_what_waits(&self) -> Result<bool, Problem> {
        self.go_offline().await
    }

    async fn come_back(&self) -> Result<(), Problem> {
        unreachable!("no other file is served")
    }

    fn is_offline(&self) -> bool {
        false
    }

    fn clock(&self) -> &Clock {
        self.commands.clock()
    }

    fn around(&self) -> Arc<dyn Around> {
        computer()
    }

    fn tell(&self, _: &SyncView) {}

    fn changed_its_role(&self) {}
}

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
