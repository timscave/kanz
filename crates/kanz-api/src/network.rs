//! The address on a private network, for the owner's own devices.
//!
//! Everyone on that network reaches it, so a connection is worth little until a device has shown its
//! token on it: it has a few seconds, it makes room for the next one, and a refusal ends it.

use std::convert::Infallible;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::Request;
use axum::http::header::ALLOW;
use hyper::server::conn::http1;
use hyper::service::{Service, service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use kanz_commands::Commands;
use kanz_core::Id;
use kanz_ops::{Code, Problem};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::task::JoinSet;

use crate::State;
use crate::address::is_private;
use crate::connections::{Connections, Shown};
use crate::tries::Tries;

/// How long a connection may last on which no device has shown its token.
const STRANGER: Duration = Duration::from_secs(5);
/// How long one of a device may wait for its next request.
const UNUSED: Duration = Duration::from_secs(120);
/// How long what was asked may take once the server stops. One that is updated has 5 seconds.
const STOPPING: Duration = Duration::from_secs(3);
/// The most that is kept of a request before its body.
const HEAD: usize = 32 * 1024;
/// How often it is looked whether the admin log is due a line.
const LOOK: Duration = Duration::from_secs(60);

/// How much the devices may have in work at once. A connection that ends does not end what it asked
/// for, so the connections do not hold that. The threads that do it are shared with this computer's
/// own listener, and there are 512.
const WORK: usize = 16;

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Who is at the network address.
pub(crate) struct Network {
    connections: Mutex<Connections>,
    tries: Mutex<Tries>,
    work: Arc<Semaphore>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            connections: Mutex::default(),
            tries: Mutex::default(),
            work: Arc::new(Semaphore::new(WORK)),
        }
    }
}

/// The connection a request came by. The loop below puts it in each request.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Peer {
    from: IpAddr,
    number: u64,
}

impl Network {
    /// A place for the work of one request, until it is dropped. Without one the request is refused,
    /// and nothing of it waits here.
    pub(crate) fn place(&self) -> Result<OwnedSemaphorePermit, Problem> {
        Arc::clone(&self.work).try_acquire_owned().map_err(|_| {
            Problem::new(Code::Busy, "Your devices ask for too much at once.")
                .next("Nothing was done. Try again in a moment.")
        })
    }

    /// Closes what a device has open as soon as it is revoked in this budget.
    pub(crate) fn follow(self: &Arc<Self>, commands: &Commands) {
        let network = Arc::clone(self);
        // An app that is revoked has nothing here.
        commands.when_revoked(move |one| held(&network.connections).cut(one));
    }

    /// A device has shown its token on a connection, which is closed from now on when that device is
    /// revoked. The first time it has to be asked again whether the token still counts.
    pub(crate) fn is_of(&self, peer: Peer, device: Id) -> Shown {
        held(&self.connections).is_of(peer.number, device)
    }

    fn lines(&self) -> Vec<String> {
        held(&self.tries).lines(Instant::now())
    }
}

/// Writes in the admin log what is due.
async fn write(state: State, lines: Vec<String>) {
    for line in lines {
        let file = state.file.to_read();
        // A disk that is full must not end anything here.
        let _ = file.run(move |commands| commands.log_network(&line)).await;
    }
}

/// Notes a request without the token of a device, and returns once it may have its refusal.
pub(crate) async fn refused(state: &State, peer: Peer) {
    held(&state.network.connections).refused(peer.number);
    let wait = held(&state.network.tries).wrong(peer.from, Instant::now());
    let lines = state.network.lines();
    if !lines.is_empty() {
        // Apart, so that no stranger waits for the file either.
        tokio::spawn(write(state.clone(), lines));
    }
    tokio::time::sleep(wait).await;
}

/// Takes a connection out of the count, however it ends.
struct Leaves(Arc<Network>, u64);

impl Drop for Leaves {
    fn drop(&mut self) {
        held(&self.0.connections).leave(self.1);
    }
}

/// Answers one connection. Whatever ends this closes it, and what it was being answered.
async fn answer(
    state: State,
    router: Router,
    stream: TcpStream,
    peer: Peer,
    closed: oneshot::Receiver<()>,
) {
    let _leaves = Leaves(Arc::clone(&state.network), peer.number);
    let router = TowerToHyperService::new(router);
    let service = service_fn(move |mut request: hyper::Request<_>| {
        request.extensions_mut().insert(peer);
        let answer = router.call(request);
        async move {
            let mut answer = answer.await?;
            // It would say which paths there are, also to somebody without a token.
            answer.headers_mut().remove(ALLOW);
            Ok::<_, Infallible>(answer)
        }
    });
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(UNUSED)
        .max_buf_size(HEAD)
        .serve_connection(TokioIo::new(stream), service);
    let mut connection = pin!(connection);
    let is_a_stranger_for_too_long = async {
        tokio::time::sleep(STRANGER).await;
        if !held(&state.network.connections).is_a_strangers(peer.number) {
            std::future::pending::<()>().await;
        }
    };
    let mut stopped = state.stopped.clone();
    tokio::select! {
        // In this order: nothing more is sent once it has to be closed.
        biased;
        _ = closed => return,
        _ = connection.as_mut() => return,
        () = is_a_stranger_for_too_long => return,
        _ = stopped.wait_for(|stopped| *stopped) => {}
    }
    connection.as_mut().graceful_shutdown();
    let _ = tokio::time::timeout(STOPPING, connection).await;
}

/// Answers the owner's devices until the server stops, and then what they have asked already.
pub(crate) async fn serve(state: State, router: Router, listener: TcpListener) {
    let mut stopped = state.stopped.clone();
    let mut answered = JoinSet::new();
    let mut look = tokio::time::interval(LOOK);
    // Apart, since a long write would hold up those who come.
    let tell = |answered: &mut JoinSet<()>| {
        let lines = state.network.lines();
        if !lines.is_empty() {
            answered.spawn(write(state.clone(), lines));
        }
    };
    loop {
        let accepted = tokio::select! {
            _ = stopped.wait_for(|stopped| *stopped) => break,
            Some(_) = answered.join_next() => continue,
            _ = look.tick() => {
                tell(&mut answered);
                continue;
            }
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((stream, from)) if is_private(from.ip()) => {
                let _ = stream.set_nodelay(true);
                let from = from.ip();
                let (number, closed) = held(&state.network.connections).enter(from);
                let peer = Peer { from, number };
                let (state, router) = (state.clone(), router.clone());
                answered.spawn(answer(state, router, stream, peer, closed));
            }
            // It came through a hole in the network, such as an open port of a router, and gets no
            // answer. The owner learns of the hole.
            Ok((_, from)) => {
                held(&state.network.tries).outside(from.ip());
                tell(&mut answered);
            }
            // It left before it was answered.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::ConnectionAborted
                        | ErrorKind::ConnectionRefused
                        | ErrorKind::ConnectionReset
                ) => {}
            // Such as no more files that this process may open. It passes.
            Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    }
    drop(listener);
    while answered.join_next().await.is_some() {}
}

/// The connection of a request at the network address.
pub(crate) fn peer(request: &Request) -> Option<Peer> {
    request.extensions().get().copied()
}
