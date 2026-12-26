//! `kanz serve`: one server for a data directory, until it is asked to stop.

use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use kanz_api::Api;
use kanz_api::client::Address;
use kanz_commands::admin::write_private;
use kanz_commands::{Clock, Commands, Limits, new_token};
use kanz_core::Date;
use kanz_ops::Problem;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::signal::unix::{SignalKind, signal};

use crate::network;
use crate::place::{Lock, Place, known};
use crate::program;
use crate::settings;
use crate::stop::{Stop, failed};

/// How long a server that was started for an assistant stays without anyone asking.
const UNUSED: Duration = Duration::from_secs(600);

/// How often the service looks whether the budget is free.
const AGAIN: Duration = Duration::from_millis(200);

/// The computer's clock, on the day of `KANZ_TODAY` when that is set.
pub(crate) fn clock() -> Result<Clock, Problem> {
    let Some(today) = std::env::var_os("KANZ_TODAY").filter(|today| !today.is_empty()) else {
        return Ok(Clock::system());
    };
    let date: Option<Date> = today.to_str().and_then(|today| today.parse().ok());
    date.map(Clock::on)
        .ok_or_else(|| Problem::invalid("KANZ_TODAY is not a date like 2026-12-15."))
}

/// A budget this process has, and the address it can be reached at.
pub(crate) struct Opened {
    pub(crate) api: Api,
    pub(crate) listener: TcpListener,
    pub(crate) address: Address,
    pub(crate) lock: Lock,
}

pub(crate) fn runtime() -> Result<Runtime, Problem> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| failed("The server cannot start", error))
}

/// Opens the budget, and an address only this computer reaches. Port 0 is any that is free.
pub(crate) fn open(
    place: &Place,
    lock: Lock,
    limits: Limits,
    port: u16,
    runtime: &Runtime,
) -> Result<Opened, Problem> {
    let commands = Commands::open(&place.budget(), clock()?, limits)?;
    // R43, before anybody is answered. What cannot be made now is still in the queue. A log has nothing
    // of what is in it.
    if commands.make_what_waits().is_err() {
        eprintln!("A change that is queued here could not be made. The next start tries it again.");
    }
    let token = new_token();
    let at = |error| failed(format!("Port {port} cannot be used"), error);
    let listener = runtime
        .block_on(TcpListener::bind(("127.0.0.1", port)))
        .map_err(at)?;
    let port = listener.local_addr().map_err(at)?.port();
    Ok(Opened {
        api: Api::new(Arc::new(commands), token.clone()),
        listener,
        address: Address {
            pid: std::process::id(),
            port,
            url: format!("http://127.0.0.1:{port}"),
            token,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            folder: known(place.folder()),
            network: None,
        },
        lock,
    })
}

/// Writes `server.json`: how this computer reaches the server, and whether the owner's others can.
fn write(file: &Path, address: &Address) -> Result<(), Problem> {
    let written = serde_json::to_string(address)
        .map_err(|error| failed("The address cannot be written", error))?;
    write_private(file, &written)
        .map_err(|error| failed(format!("{} cannot be written", file.display()), error))
}

/// Ends when the system asks this process to.
fn asked_to_stop() -> std::io::Result<impl Future<Output = ()> + Send> {
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut hangup = signal(SignalKind::hangup())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
            _ = hangup.recv() => {}
        }
    })
}

/// How a server is asked to run.
pub(crate) struct Asked {
    /// The port on this computer.
    pub(crate) port: u16,
    /// Where devices reach it. Without one, `kanz.toml` may have it.
    pub(crate) network: Option<SocketAddr>,
    pub(crate) quit_when_unused: bool,
    /// Whether systemd runs it, and how often it then looks for an update of its program.
    pub(crate) as_service: Option<Duration>,
}

/// Takes the budget once nobody has it. The service comes back by itself, so it does not give up.
fn wait_for(place: &Place) -> Result<Lock, Stop> {
    let mut said = false;
    loop {
        if let Some(lock) = place.try_lock()? {
            return Ok(lock);
        }
        if !said {
            println!("Another Kanz has the budget. This one waits for it.");
            said = true;
        }
        std::thread::sleep(AGAIN);
    }
}

/// Ends when an update put a newer Kanz in the place of this program and nobody uses this one. Nobody
/// may be at this computer to start it again.
async fn updated(api: Api, every: Duration) {
    let is_there = || async {
        let looked = tokio::task::spawn_blocking(program::is_updated).await;
        matches!(looked, Ok(true))
    };
    loop {
        tokio::time::sleep(every).await;
        if is_there().await {
            // This may take days, and the file may be gone or an older one again by then.
            // A copy that follows the log all day comes back by itself, so it does not count.
            api.unused_except_by_copies_for(every).await;
            if is_there().await {
                return;
            }
        }
    }
}

pub(crate) fn serve(place: &Place, asked_for: &Asked) -> Result<(), Stop> {
    if asked_for.as_service.is_some() {
        // It was installed for a budget. Without one the disk may not be there yet, and an empty budget
        // would take its place.
        place.needs_a_budget()?;
    } else {
        place.make()?;
    }
    let lock = match asked_for.as_service {
        Some(_) => wait_for(place)?,
        None => place.lock()?,
    };
    let runtime = runtime()?;
    // Before the file is there: whoever reads it may ask to stop at once.
    let asked = runtime
        .block_on(async { asked_to_stop() })
        .map_err(|error| failed("The signals cannot be followed", error))?;
    let settings = settings::read(place)?;
    let network = asked_for.network.or(settings.network);
    // The address that was named comes first. The port on this computer is any that is free, and could
    // be that very one when both are at 127.0.0.1.
    let network = network.map(|at| (at, runtime.block_on(TcpListener::bind(at))));
    let mut opened = open(place, lock, settings.limits, asked_for.port, &runtime)?;
    opened.address.network = network
        .as_ref()
        .map(|(at, tried)| network::state(*at, tried));
    let unused = opened.api.unused_by_anyone_for(UNUSED);
    let quit_when_unused = asked_for.quit_when_unused;
    let every = asked_for.as_service;
    let update = updated(opened.api.clone(), every.unwrap_or_default());
    let is_updated = Arc::new(AtomicBool::new(false));
    let until = {
        let is_updated = is_updated.clone();
        async move {
            tokio::select! {
                () = asked => {}
                () = unused, if quit_when_unused => {}
                () = update, if every.is_some() => is_updated.store(true, Ordering::Relaxed),
            }
        }
    };
    let file = place.address_file();
    write(&file, &opened.address)?;
    println!(
        "Kanz has the budget in {} at {}. Ctrl C stops it.",
        place.folder().display(),
        opened.address.url
    );
    let devices = network.map(|(at, tried)| {
        let (file, address) = (file.clone(), opened.address.clone());
        runtime.spawn(network::serve(
            opened.api.clone(),
            at,
            tried,
            move |state| {
                let network = Some(state.clone());
                // Without it the file goes on to say that it is not open, which harms nobody.
                let _ = write(
                    &file,
                    &Address {
                        network,
                        ..address.clone()
                    },
                );
            },
        ))
    });
    let served = runtime.block_on(opened.api.serve(opened.listener, until));
    if let Some(devices) = devices {
        let _ = runtime.block_on(devices);
    }
    let _ = std::fs::remove_file(&file);
    // What was being written ends before another server may have the file.
    drop(runtime);
    drop(opened.lock);
    served.map_err(|error| failed("The server stopped", error))?;
    if is_updated.load(Ordering::Relaxed) {
        // As a failure, since systemd starts it again only then.
        return Err(
            Problem::refused("Kanz was updated. systemd starts the new version now.").into(),
        );
    }
    Ok(())
}
