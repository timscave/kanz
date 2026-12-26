//! A debug build can leave a rule of `docs/architecture/sync.md` out, on one thread and for as long as a
//! test wants. So a test sees that it would notice. A release has none of this: every rule holds.

#[cfg(debug_assertions)]
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// R4: a machine that joins compares again what it has, when nothing can be written any more.
    ComparedAgain,
    /// R10: a version that is not the next one is refused.
    NextVersion,
    /// R24: a change rests on what it replaced when it was made, too.
    WhenItWasMade,
    /// R43: a main server makes what was sent, and not only what is queued.
    WhatWasSent,
    /// R44: a history that is replaced takes its numbers with it.
    LostNumbers,
}

#[cfg(debug_assertions)]
thread_local! {
    static LEFT_OUT: Cell<Option<Rule>> = const { Cell::new(None) };
}

/// Leaves a rule out on this thread. With nothing all of them hold again.
#[cfg(debug_assertions)]
pub fn leave_out(rule: Option<Rule>) {
    LEFT_OUT.set(rule);
}

/// Whether a rule holds.
#[cfg(debug_assertions)]
pub fn holds(rule: Rule) -> bool {
    LEFT_OUT.get() != Some(rule)
}

/// Whether a rule holds: each does.
#[cfg(not(debug_assertions))]
pub const fn holds(_: Rule) -> bool {
    true
}
