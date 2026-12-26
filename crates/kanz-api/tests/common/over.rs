//! For the tests whose threads go on until a flag is set.

use std::sync::atomic::{AtomicBool, Ordering};

/// Sets the flag when it is dropped, so also when a check fails. A scope waits for its threads, and the test
/// would never end then, or say what failed.
pub struct SetsAtTheEnd<'a>(pub &'a AtomicBool);

impl Drop for SetsAtTheEnd<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}
