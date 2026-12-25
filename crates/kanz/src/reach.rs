//! How a command reaches the budget: through the server that has it, or through one that lives as
//! long as the command. Either way it goes through the routes, so there is one way in.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use kanz_api::client::{Address, Client};
use kanz_ops::{Code, Problem};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use semver::Version;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::place::{Lock, Place};
use crate::server;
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
                // One that ran stays one that runs: an older one gets a server in its place.
                let address = match age(&address.version) {
                    Ordering::Equal => address,
                    Ordering::Greater => return Err(newer(&address).into()),
                    Ordering::Less => server_or_start(place)?,
                };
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

/// The path a program was started from, when its file is no longer the one there: Linux says so after
/// the path.
fn replaced(program: &Path) -> Option<&Path> {
    let path = program.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
    Some(Path::new(OsStr::from_bytes(path)))
}

/// The binary to start a server from. An update may have put another file in the place of this
/// program since it started, as under an assistant that stays open for days. That one is used when
/// it is of this version. A server of another version would be of no use here, so none is started.
fn program() -> Result<PathBuf, Problem> {
    let own = std::env::current_exe().map_err(|error| failed("kanz is not found", error))?;
    let replaced = replaced(&own);
    let path = replaced.unwrap_or(&own);
    // Without a word from Linux too: the files of an AppImage go away with their mount.
    if !path.exists() {
        return Err(gone(path));
    }
    if replaced.is_some() {
        let version = version_of(path)?;
        if version != env!("CARGO_PKG_VERSION") {
            return Err(updated(&version));
        }
    }
    Ok(path.to_owned())
}

/// What the binary at `path` says of its version. It opens no budget for that.
fn version_of(path: &Path) -> Result<String, Problem> {
    let said = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    said.ok()
        .filter(|said| said.status.success())
        .and_then(|said| String::from_utf8(said.stdout).ok())
        .and_then(|said| Some(said.trim().strip_prefix("kanz ")?.to_owned()))
        .ok_or_else(|| {
            Problem::new(
                Code::Refused,
                format!(
                    "Kanz was replaced while this was open, and {} does not say its version.",
                    path.display()
                ),
            )
            .next(format!("Install Kanz again. {START_AGAIN}"))
        })
}

const START_AGAIN: &str = "Then start again what was open, such as the assistant.";

fn updated(version: &str) -> Problem {
    let own = env!("CARGO_PKG_VERSION");
    Problem::new(
        Code::Refused,
        format!("Kanz {version} was installed while this was open, and this is still {own}."),
    )
    .next("Start again what was open during the update, such as the assistant.")
}

fn gone(path: &Path) -> Problem {
    Problem::new(
        Code::Refused,
        format!(
            "Kanz was removed or moved while this was open: {} is no longer there.",
            path.display()
        ),
    )
    .next(format!(
        "Install Kanz again. {START_AGAIN} The files of an AppImage are there only while it is open."
    ))
}

/// Starts a server that outlives this process.
fn start(place: &Place) -> Result<Child, Problem> {
    Command::new(program()?)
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
fn age(version: &str) -> Ordering {
    let own = Version::parse(env!("CARGO_PKG_VERSION"));
    match (Version::parse(version), own) {
        (Ok(version), Ok(own)) => version.cmp_precedence(&own),
        _ => Ordering::Equal,
    }
}

fn newer(address: &Address) -> Problem {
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
/// in the meantime.
fn replace(place: &Place, old: &Address) -> Result<(), Problem> {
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
fn ended(process: &OwnedFd, patience: Duration) -> Result<bool, Errno> {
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
    let found = loop {
        if let Some(address) = place.server() {
            match age(&address.version) {
                Ordering::Equal => break Ok(Some(address)),
                Ordering::Greater => break Err(newer(&address)),
                // Something starts it again each time.
                Ordering::Less if replaced == REPLACED => break Ok(None),
                Ordering::Less => {
                    replace(place, &address)?;
                    replaced += 1;
                    // The old one took its own time to stop.
                    begun = Instant::now();
                }
            }
        }
        if begun.elapsed() > STARTING {
            break Ok(None);
        }
        match started.as_mut().map(Child::try_wait) {
            None => {
                place.needs_a_budget()?;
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
    fn a_program_that_was_replaced_is_known_by_its_path() {
        let at = |path| replaced(Path::new(path));
        assert_eq!(at("/opt/kanz"), None);
        assert_eq!(at("/opt/kanz (deleted)"), Some(Path::new("/opt/kanz")));
    }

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
