//! What is between a copy and its main server. It is the network, and in the test with three servers
//! something that cuts, waits and doubles as the test says (`crates/kanz-api/tests/three`).

use std::io;
use std::pin::Pin;
use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::address::Address;
use crate::states::{Event, State};

/// A connection, whatever it goes over.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// The future of a connection that is made.
pub type Connects = Pin<Box<dyn Future<Output = io::Result<Box<dyn Stream>>> + Send>>;

/// How a copy gets to a main server.
pub trait Link: Send + Sync + 'static {
    /// Connects to an address that was checked.
    fn connect(&self, address: &Address) -> Connects;

    /// An event took the copy from one state to another, or left it in the same. Nothing is a machine that
    /// is no copy. Only a test that counts the moves listens.
    fn moved(&self, _from: Option<State>, _event: Event, _to: Option<State>) {}
}

/// The network.
struct Network;

impl Link for Network {
    fn connect(&self, address: &Address) -> Connects {
        let address = address.clone();
        Box::pin(async move { Ok(Box::new(address.connect().await?) as Box<dyn Stream>) })
    }
}

/// The link of every machine outside of a test.
pub fn network() -> Arc<dyn Link> {
    Arc::new(Network)
}
