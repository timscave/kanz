//! How a command reaches the budget: through the server that has it, or through one that lives as
//! long as the command. Either way it goes through the routes, so there is one way in.

use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use kanz_api::client::{Address, Client};
use kanz_ops::Problem;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::place::{Lock, Place};
use crate::server;
use crate::stop::{Stop, exit, failed};

/// How long a server that is starting may take to answer.
const STARTING: Duration = Duration::from_secs(10);
/// How often it is looked for.
const LOOK: Duration = Duration::from_millis(20);

/// The budget, for one command.
pub(crate) struct Near {
    pub(crate) client: Client,
    own: Option<Own>,
}

/// The server of this command.
struct Own {
    runtime: Runtime,
    stop: oneshot::Sender<()>,
    served: JoinHandle<std::io::Result<()>>,
    lock: Lock,
}

fn client(address: Address) -> Client {
    Client::new(address.url, address.token, "cli")
}

impl Near {
    pub(crate) fn reach(place: &Place) -> Result<Self, Stop> {
        let begun = Instant::now();
        let lock = loop {
            if let Some(address) = place.server() {
                return Ok(Self {
                    client: client(address),
                    own: None,
                });
            }
            place.needs_a_budget()?;
            if let Some(lock) = place.try_lock()? {
                break lock;
            }
            // Something has it and does not answer: a server that starts or stops, or a command.
            if begun.elapsed() > STARTING {
                break place.lock()?;
            }
            std::thread::sleep(LOOK);
        };
        let runtime = server::runtime()?;
        let opened = server::open(place, lock, 0, &runtime)?;
        let (stop, stopped) = oneshot::channel();
        let served = runtime.spawn(opened.api.answer(opened.listener, async {
            let _ = stopped.await;
        }));
        Ok(Self {
            client: client(opened.address),
            own: Some(Own {
                runtime,
                stop,
                served,
                lock: opened.lock,
            }),
        })
    }
}

impl Drop for Near {
    fn drop(&mut self) {
        if let Some(own) = self.own.take() {
            let _ = own.stop.send(());
            let _ = own.runtime.block_on(own.served);
            drop(own.runtime);
            drop(own.lock);
        }
    }
}

/// Starts a server that outlives this process.
fn start(place: &Place) -> Result<Child, Problem> {
    let program = std::env::current_exe().map_err(|error| failed("kanz is not found", error))?;
    Command::new(program)
        .args(["serve", "--quit-when-unused", "--data-dir"])
        .arg(place.folder())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // What stops the assistant does not stop the server under it.
        .process_group(0)
        .spawn()
        .map_err(|error| failed("The server cannot start", error))
}

/// The server that has the budget, started in the background when there is none. It stops by itself
/// once nobody has asked it anything for a while.
pub(crate) fn server_or_start(place: &Place) -> Result<Address, Problem> {
    if let Some(address) = place.server() {
        return Ok(address);
    }
    place.needs_a_budget()?;
    let mut started = start(place)?;
    let begun = Instant::now();
    let found = loop {
        if let Some(address) = place.server() {
            break Some(address);
        }
        if let Ok(Some(ended)) = started.try_wait() {
            // Another one has the budget: it will answer, or it is on its way out.
            if ended.code() != Some(exit::IN_USE.into()) {
                break None;
            }
            started = start(place)?;
        }
        if begun.elapsed() > STARTING {
            break None;
        }
        std::thread::sleep(LOOK);
    };
    // It is this process's child: it is waited for, so that it does not stay as a dead one.
    std::thread::spawn(move || started.wait());
    found.ok_or_else(|| {
        Problem::new(kanz_ops::Code::Internal, "The server did not start.")
            .next("kanz serve says why.")
    })
}
