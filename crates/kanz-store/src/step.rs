//! Where the tests cut the work on the files in two. A debug build ends at the step that
//! `KANZ_END_AT` names, as if it was killed there: nothing is closed and nothing is told. A release
//! has none of this.

/// Every step between two that are each whole or not there. A test ends the program at each.
pub const STEPS: [&str; 13] = [
    "queue.db is empty",
    "queue.db is made",
    "the old numbers are free",
    "the old apps are in queue.db",
    "the file is backed up",
    "the budget is migrated",
    "the count is in queue.db",
    "kanz.new.db is copied",
    "kanz.new.db is ready",
    "the replacement is decided",
    "the old log is kept",
    "the old file is kept",
    "the new file is in its place",
];

pub(crate) fn step(name: &str) {
    debug_assert!(STEPS.contains(&name), "{name} is no step");
    #[cfg(debug_assertions)]
    if std::env::var_os("KANZ_END_AT").is_some_and(|at| at == name) {
        std::process::exit(9);
    }
}
