//! What the test did not hold, because it did not know something. A check that goes home without a word looks
//! like one that is content. So each of them says here why it held nothing, and the runs count that.

use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    /// Of the run on this thread.
    static ALL: RefCell<BTreeMap<String, u32>> = const { RefCell::new(BTreeMap::new()) };
}

/// A check holds nothing this time.
pub fn holds_nothing(why: impl Into<String>) {
    ALL.with_borrow_mut(|all| *all.entry(why.into()).or_default() += 1);
}

/// All of it since the last time.
pub fn taken() -> BTreeMap<String, u32> {
    ALL.take()
}
