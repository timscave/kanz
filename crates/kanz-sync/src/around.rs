//! What is around a machine: the network, and the threads that work on its files. In the test with three
//! servers both are something else (`crates/kanz-api/tests/three`): connections that are cut, late or
//! doubled as the test says, and one thread for everything, so that a run goes the same way each time.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot;

use crate::address::Address;
use crate::states::{Event, State};

/// A connection, whatever it goes over.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// The future of a connection that is made.
pub type Connects = Pin<Box<dyn Future<Output = io::Result<Box<dyn Stream>>> + Send>>;

pub trait Around: Send + Sync + 'static {
    /// Connects to a main server, at an address that was checked.
    fn connect(&self, address: &Address) -> Connects;

    /// Has work done that may touch a file. Nothing waits for it here, and it goes on to its end.
    fn works(&self, work: Box<dyn FnOnce() + Send>) {
        tokio::task::spawn_blocking(work);
    }

    /// How often a main server that this machine took the place of is told so, until it knows.
    fn tells_every(&self) -> Duration {
        Duration::from_secs(300)
    }

    /// An event took the copy from one state to another, or left it as it is. Nothing is a machine that
    /// is no copy. Only a test listens, to count them.
    fn moved(&self, _from: Option<State>, _event: Event, _to: Option<State>) {}
}

/// The computer that Kanz runs on.
struct Computer;

impl Around for Computer {
    fn connect(&self, address: &Address) -> Connects {
        let address = address.clone();
        Box::pin(async move { Ok(Box::new(address.connect().await?) as Box<dyn Stream>) })
    }
}

/// What is around every machine outside of a test.
pub fn computer() -> Arc<dyn Around> {
    Arc::new(Computer)
}

/// Runs what may touch a file away from the threads that answer. Nothing when it ended in a panic, or the
/// server stopped before it began. It goes on to its end when nobody waits for it any more, so it may
/// never wait for the network.
pub async fn away<T: Send + 'static>(
    around: &dyn Around,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tell, told) = oneshot::channel();
    around.works(Box::new(move || {
        // Whoever asked may be gone.
        let _ = tell.send(work());
    }));
    told.await.ok()
}
