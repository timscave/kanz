//! When the server was last of use to someone, for one that was started only to answer a few calls.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

pub(crate) struct Idle {
    start: Instant,
    /// Milliseconds after the start.
    last: AtomicI64,
}

impl Idle {
    pub(crate) fn new() -> Self {
        Self {
            start: Instant::now(),
            last: AtomicI64::new(0),
        }
    }

    pub(crate) fn asked(&self) {
        let now = i64::try_from(self.start.elapsed().as_millis()).unwrap_or(i64::MAX);
        self.last.store(now, Ordering::Relaxed);
    }

    pub(crate) fn since(&self) -> Duration {
        let last = Duration::from_millis(self.last.load(Ordering::Relaxed).unsigned_abs());
        self.start.elapsed().saturating_sub(last)
    }
}
