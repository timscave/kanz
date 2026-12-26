//! The address on a private network, for the owner's own devices.
//!
//! Everyone on that network reaches it, so a connection is worth little until a device has shown its
//! token on it: it has a few seconds, it makes room for the next one, and a refusal ends it.

use std::convert::Infallible;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::Request;
use axum::http::header::ALLOW;
use hyper::server::conn::http1;
use hyper::service::{Service, service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use kanz_core::Id;
use kanz_sync::{Stream, is_private};
use rustix::net::sockopt::set_tcp_user_timeout;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot, watch};
use tokio::task::JoinSet;

use crate::State;
use crate::connections::{Connections, Shown};
use crate::places::Places;
use crate::tries::Tries;

/// How long a connection may last on which no device has shown its token. It is for what the other end
/// sends: what was asked by then gets its answer, however long that takes here.
const STRANGER: Duration = Duration::from_secs(5);
/// How long one of a device may wait for its next request.
const UNUSED: Duration = Duration::from_secs(120);
/// How long what was asked may take once the server stops. One that is updated has 5 seconds.
const STOPPING: Duration = Duration::from_secs(3);
/// How long an answer may lie here that the other machine does not take: it is gone, or it stopped
/// reading. A download would keep its place for work and its room on the disk until then.
const NOT_TAKEN: Duration = Duration::from_secs(30);
/// The most that is kept of a request before its body.
const HEAD: usize = 32 * 1024;
/// How often it is looked whether the admin log is due a line.
const LOOK: Duration = Duration::from_secs(60);

/// How many logs may be read at once. They all wake up for each change that is saved, so they have
/// places of their own: neither they nor the requests can take those of the other.
const LOGS: usize = 4;

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Who is at the network address.
pub(crate) struct Network {
    connections: Mutex<Connections>,
    tries: Mutex<Tries>,
    pub(crate) places: Arc<Places>,
    logs: Arc<Semaphore>,
    /// Changes when this machine hears that another one took its place.
    replaced: watch::Sender<()>,
    /// The last version of the history that could not be read, so that each is noted once.
    unread: Mutex<Option<u64>>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            connections: Mutex::default(),
            tries: Mutex::default(),
            places: Arc::default(),
            logs: Arc::new(Semaphore::new(LOGS)),
            replaced: watch::Sender::new(()),
            unread: Mutex::default(),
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
    /// Somebody comes in. The second ends when the connection has to be closed.
    pub(crate) fn enter(&self, from: IpAddr) -> (Peer, oneshot::Receiver<()>) {
        let (number, closed) = held(&self.connections).enter(from);
        (Peer { from, number }, closed)
    }

    pub(crate) fn leave(&self, peer: Peer) {
        held(&self.connections).leave(peer.number);
    }

    /// A place to read the next part of a log. It goes on by itself, so it can wait for its turn.
    pub(crate) async fn place_for_a_log(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.logs).acquire_owned().await.ok()
    }

    /// Ends every log that is sent. The copies then ask what is so.
    pub(crate) fn is_replaced(&self) {
        self.replaced.send_replace(());
    }

    /// Whether this is the first time that this version of the history could not be read.
    pub(crate) fn is_news(&self, version: u64) -> bool {
        held(&self.unread).replace(version) != Some(version)
    }

    pub(crate) fn replaced(&self) -> watch::Receiver<()> {
        self.replaced.subscribe()
    }

    /// Closes what a device has open. An app has nothing here.
    pub(crate) fn cut(&self, device: Id) {
        held(&self.connections).cut(device);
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
        // A disk that is full must not end anything here.
        if let Ok(file) = state.host.file.to_read().await {
            let _ = file.run(move |commands| commands.log_network(&line)).await;
        }
    }
}

/// Notes a request without the token of a device, and returns once it may have its refusal.
pub(crate) async fn refused(state: &State, peer: Peer) {
    held(&state.host.network.connections).refused(peer.number);
    let wait = held(&state.host.network.tries).wrong(peer.from, Instant::now());
    let lines = state.host.network.lines();
    if !lines.is_empty() {
        // Apart, so that no stranger waits for the file either.
        tokio::spawn(write(state.clone(), lines));
    }
    tokio::time::sleep(wait).await;
}

/// The same for a request that came while no budget can be opened. Whose token it has cannot be known.
pub(crate) async fn unopened(state: &State, peer: Peer) {
    held(&state.host.network.connections).refused(peer.number);
    let wait = held(&state.host.network.tries).slow(peer.from, Instant::now());
    tokio::time::sleep(wait).await;
}

/// Takes a connection out of the count, however it ends.
struct Leaves(Arc<Network>, Peer);

impl Drop for Leaves {
    fn drop(&mut self) {
        self.0.leave(self.1);
    }
}

/// Has the system close a connection once nothing that was sent on it was taken for this long.
fn ends_unread(stream: &TcpStream, after: Duration) {
    let after = u32::try_from(after.as_millis()).unwrap_or(u32::MAX);
    let _ = set_tcp_user_timeout(stream, after);
}

/// Answers one connection. Whatever ends this closes it, and what it was being answered.
async fn answer(
    state: State,
    router: Router,
    stream: impl Stream,
    peer: Peer,
    closed: oneshot::Receiver<()>,
) {
    let _leaves = Leaves(Arc::clone(&state.host.network), peer);
    let router = TowerToHyperService::new(router);
    // One at a time on a connection.
    let is_asked = Arc::new(AtomicBool::new(false));
    let asked = Arc::clone(&is_asked);
    let service = service_fn(move |mut request: hyper::Request<_>| {
        request.extensions_mut().insert(peer);
        let answer = router.call(request);
        let asked = Arc::clone(&asked);
        asked.store(true, Ordering::Relaxed);
        async move {
            let answer = answer.await;
            asked.store(false, Ordering::Relaxed);
            let mut answer = answer?;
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
        loop {
            tokio::time::sleep(STRANGER).await;
            if !held(&state.host.network.connections).is_a_strangers(peer.number) {
                std::future::pending::<()>().await;
            }
            if !is_asked.load(Ordering::Relaxed) {
                return;
            }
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

/// Answers one connection of a device that came by something else than the listener.
pub(crate) async fn answer_one(state: State, router: Router, stream: impl Stream, from: IpAddr) {
    let (peer, closed) = state.host.network.enter(from);
    answer(state, router, stream, peer, closed).await;
}

/// Answers the owner's devices until the server stops, and then what they have asked already.
pub(crate) async fn serve(state: State, router: Router, listener: TcpListener) {
    let mut stopped = state.stopped.clone();
    let mut answered = JoinSet::new();
    let mut look = tokio::time::interval(LOOK);
    // Apart, since a long write would hold up those who come.
    let tell = |answered: &mut JoinSet<()>| {
        let lines = state.host.network.lines();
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
                ends_unread(&stream, NOT_TAKEN);
                let (peer, closed) = state.host.network.enter(from.ip());
                let (state, router) = (state.clone(), router.clone());
                answered.spawn(answer(state, router, stream, peer, closed));
            }
            // It came through a hole in the network, such as an open port of a router, and gets no
            // answer. The owner learns of the hole.
            Ok((_, from)) => {
                held(&state.host.network.tries).outside(from.ip());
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

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt;

    use super::*;

    #[tokio::test]
    async fn a_connection_whose_other_end_stopped_reading_is_closed() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        // It stays open and takes nothing.
        let _reader = TcpStream::connect(at).await.unwrap();
        let (mut writer, _) = listener.accept().await.unwrap();
        ends_unread(&writer, Duration::from_millis(700));
        let writes = async {
            let part = vec![0; 1 << 20];
            while writer.write_all(&part).await.is_ok() {}
        };
        let ended = tokio::time::timeout(Duration::from_secs(20), writes).await;
        ended.expect("it waits for ever");
    }
}
