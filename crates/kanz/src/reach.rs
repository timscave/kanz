//! How a command reaches the budget: through the server that has it, or through one that lives as
//! long as the command. Either way it goes through the routes, so there is one way in.

use std::cmp::Ordering;
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use kanz_api::client::{Address, AtNetwork, Client};
use kanz_ops::{Code, Problem};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use semver::Version;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::place::{Lock, Place};
use crate::program;
use crate::server;
use crate::service;
use crate::settings;
use crate::stop::{Stop, exit, failed};

/// How long a server that is starting may take to answer.
const STARTING: Duration = Duration::from_secs(10);
/// How long an older server may take to finish what it was asked, as in the desktop shell. After that
/// it is ended by force: what it was writing is one transaction, so it is not made at all.
const STOPPING: Duration = Duration::from_secs(5);
/// How long the system may take to end it by force.
const KILLED: Duration = Duration::from_secs(1);
/// How many older servers are replaced before giving up.
const REPLACED: u32 = 3;
/// How often it is looked for.
const LOOK: Duration = Duration::from_millis(20);

/// The budget, for one command.
pub(crate) struct Near {
    pub(crate) client: Client,
    /// Where devices reach the server that has it.
    pub(crate) network: Option<AtNetwork>,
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
    /// Whether a server has it that goes on after this command.
    pub(crate) fn has_a_server(&self) -> bool {
        self.own.is_none()
    }

    pub(crate) fn reach(place: &Place) -> Result<Self, Stop> {
        Self::reach_with(place, Place::needs_a_budget)
    }

    /// Also where Kanz was never opened: for a budget that comes from elsewhere.
    pub(crate) fn reach_or_make(place: &Place) -> Result<Self, Stop> {
        Self::reach_with(place, Place::make)
    }

    /// `is_ready` is asked before this process has the budget itself.
    fn reach_with(
        place: &Place,
        is_ready: impl Fn(&Place) -> Result<(), Problem>,
    ) -> Result<Self, Stop> {
        let begun = Instant::now();
        let lock = loop {
            if let Some(address) = place.server() {
                // One that ran stays one that runs: an older one gets a server in its place.
                let address = match age(&address.version) {
                    Ordering::Equal => address,
                    Ordering::Greater => return Err(newer(&address).into()),
                    Ordering::Less => server_or_start(place)?,
                };
                return Ok(Self {
                    network: address.network.clone(),
                    client: client(address),
                    own: None,
                });
            }
            is_ready(place)?;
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
        // Never the address on a network: this is over in a moment.
        let limits = settings::read(place)?.limits;
        let opened = server::open(place, lock, limits, 0, &runtime)?;
        let (stop, stopped) = oneshot::channel();
        let served = runtime.spawn(opened.api.answer(opened.listener, async {
            let _ = stopped.await;
        }));
        Ok(Self {
            client: client(opened.address),
            network: None,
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
    Command::new(program::find()?)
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

/// What a server of that version is to this one. Versions are compared as numbers: 0.10.0 is newer
/// than 0.9.0. One that cannot be read is not known to be older, so its server is left alone.
pub(crate) fn age(version: &str) -> Ordering {
    compare(version, env!("CARGO_PKG_VERSION"))
}

pub(crate) fn compare(one: &str, other: &str) -> Ordering {
    match (Version::parse(one), Version::parse(other)) {
        (Ok(one), Ok(other)) => one.cmp_precedence(&other),
        _ => Ordering::Equal,
    }
}

pub(crate) fn newer(address: &Address) -> Problem {
    let own = env!("CARGO_PKG_VERSION");
    Problem::new(
        Code::Refused,
        format!(
            "Kanz {} has the budget, and this is the older {own}.",
            address.version
        ),
    )
    .next("Update this one. If you did already, start again what was open during the update.")
}

fn out_of_reach(old: &Address) -> Problem {
    Problem::new(
        Code::Refused,
        format!(
            "The older Kanz {} has the budget, and it cannot be stopped from here.",
            old.version
        ),
    )
    .next("Stop it where it runs, such as in its container. Then try again.")
}

/// Makes way for a server of this version: the only place where a server that something else started
/// is stopped. Whoever calls it starts the new one, or finds the one that another process started
/// in the meantime. The service is started again by systemd, and is the new one itself: `true` then.
fn replace(place: &Place, old: &Address) -> Result<bool, Problem> {
    if service::bring(place)? {
        return Ok(true);
    }
    // Looked for first: one that nothing can take the place of goes on.
    program::find()?;
    end(place, old).map(|()| false)
}

/// Asks a server to stop, and ends it by force when it takes too long.
pub(crate) fn end(place: &Place, old: &Address) -> Result<(), Problem> {
    let stays = |error: Errno| {
        let (version, pid) = (&old.version, old.pid);
        failed(
            format!("Kanz {version} has the budget and does not stop, process {pid}"),
            error,
        )
    };
    let pid = i32::try_from(old.pid).ok().and_then(Pid::from_raw);
    let process = match pid.map(|pid| pidfd_open(pid, PidfdFlags::empty())) {
        None | Some(Err(Errno::SRCH)) => None,
        Some(opened) => Some(opened.map_err(stays)?),
    };
    // Looked at once the process is held, so a number that became another's gets no signal.
    let Some(process) = process.filter(|_| place.is_open_in(old.pid)) else {
        // It ended in the meantime, or its number means something else here.
        // No test holds the first of these: it would have to end between two lines.
        return match place.server() {
            Some(now) if now == *old => Err(out_of_reach(old)),
            _ => Ok(()),
        };
    };
    for (signal, patience) in [(Signal::TERM, STOPPING), (Signal::KILL, KILLED)] {
        match pidfd_send_signal(&process, signal) {
            Err(Errno::SRCH) => return Ok(()),
            sent => sent.map_err(stays)?,
        }
        if ended(&process, patience).map_err(stays)? {
            return Ok(());
        }
    }
    Err(stays(Errno::TIMEDOUT))
}

/// Waits for a process to end. The system lets go of its lock then.
pub(crate) fn ended(process: &OwnedFd, patience: Duration) -> Result<bool, Errno> {
    let begun = Instant::now();
    loop {
        let left = patience.saturating_sub(begun.elapsed());
        let left = Timespec::try_from(left).map_err(|_| Errno::INVAL)?;
        match poll(&mut [PollFd::new(process, PollFlags::IN)], Some(&left)) {
            Err(Errno::INTR) => {}
            ready => return ready.map(|ready| ready > 0),
        }
    }
}

/// The server that has the budget, started in the background when there is none, and in the place of
/// one of an older version. It stops by itself once nobody has asked it anything for a while.
pub(crate) fn server_or_start(place: &Place) -> Result<Address, Problem> {
    let mut begun = Instant::now();
    let mut replaced = 0;
    let mut started: Option<Child> = None;
    // Whether the service was asked for, and is waited for before anything else is started.
    let (mut asked, mut waits) = (false, false);
    let found = loop {
        if let Some(address) = place.server() {
            match age(&address.version) {
                Ordering::Equal => break Ok(Some(address)),
                Ordering::Greater => break Err(newer(&address)),
                // Something starts it again each time.
                Ordering::Less if replaced == REPLACED => break Ok(None),
                Ordering::Less => {
                    waits = replace(place, &address)?;
                    asked |= waits;
                    replaced += 1;
                    // The old one took its own time to stop.
                    begun = Instant::now();
                }
            }
        }
        if begun.elapsed() > STARTING {
            if !waits {
                break Ok(None);
            }
            // The service does not come. The budget can be used all the same.
            waits = false;
            begun = Instant::now();
        }
        match started.as_mut().map(Child::try_wait) {
            None if waits => {}
            None if !asked => {
                place.needs_a_budget()?;
                asked = true;
                waits = service::bring(place)?;
            }
            None => {
                started = Some(start(place)?);
            }
            // Another one has the budget: it will answer, or it is on its way out.
            Some(Ok(Some(ended))) if ended.code() == Some(exit::IN_USE.into()) => {
                started = Some(start(place)?);
            }
            Some(Ok(Some(_))) => break Ok(None),
            Some(_) => {}
        }
        std::thread::sleep(LOOK);
    };
    if let Some(mut started) = started {
        // It is this process's child: it is waited for, so that it does not stay as a dead one.
        std::thread::spawn(move || started.wait());
    }
    found?.ok_or_else(|| {
        Problem::new(Code::Internal, "The server did not start.").next("kanz serve says why.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        let own = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
        let of = |major, minor, patch| age(&Version::new(major, minor, patch).to_string());
        assert_eq!(of(own.major, own.minor, own.patch), Ordering::Equal);
        assert_eq!(of(own.major, own.minor + 10, 0), Ordering::Greater);
        assert_eq!(of(own.major, own.minor, own.patch + 10), Ordering::Greater);
        assert_eq!(of(0, 0, 10), Ordering::Less);
        assert_eq!(age(&format!("{own}-rc.1")), Ordering::Less);
        assert_eq!(age("of another kind"), Ordering::Equal);
        let parse = |text| Version::parse(text).unwrap();
        assert!(parse("0.10.0") > parse("0.9.0"));
    }
}
