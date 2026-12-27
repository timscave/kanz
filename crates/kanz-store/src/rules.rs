//! A rule of `docs/architecture/sync.md` that a test can leave out, on its own thread and for as long
//! as it wants, to see that it would notice. Nothing but a call from a test does so, and a release has
//! none of this: `a_release_leaves_no_rule_out` in `crates/kanz-api/tests/timing.rs` does not compile
//! otherwise.

use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// R10: a version that is not the next one is refused.
    NextVersion,
    /// R14: a change that the budget has is over, also when that budget is about to go.
    MadeIsOver,
}

thread_local! {
    static LEFT_OUT: Cell<Option<Rule>> = const { Cell::new(None) };
}

/// Leaves a rule out on this thread. With nothing all of them hold again.
pub fn leave_out(rule: Option<Rule>) {
    LEFT_OUT.set(rule);
}

pub fn is_left_out(rule: Rule) -> bool {
    LEFT_OUT.get() == Some(rule)
}
