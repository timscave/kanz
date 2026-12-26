//! Work on the files, which may take a while.

use std::cell::Cell;

thread_local! {
    static HERE: Cell<bool> = const { Cell::new(false) };
}

/// From now on what is asked for on this thread is done on it, at once. For a test whose runtime has this
/// one thread and that has to go the same way each time: two threads never end in the same order twice.
pub fn stay_here() {
    HERE.set(true);
}

/// Runs what may touch a file away from the threads that answer. Nothing when it ended in a panic, or the
/// server stopped before it began. It goes on to its end when nobody waits for it any more, so it may never
/// wait for the network.
pub async fn away<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    if HERE.get() {
        return Some(work());
    }
    tokio::task::spawn_blocking(work).await.ok()
}
