//! Where the tests cut the work on the files in two. A debug build ends at the step that
//! `KANZ_END_AT` names, as if it was killed there: nothing is closed and nothing is told. A test with
//! more than one server in it hears of each step instead. A release has none of this.

#[cfg(debug_assertions)]
use std::cell::RefCell;

use rusqlite::Connection;

use crate::Result;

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

/// Those that only a machine comes to that is a copy, or becomes or was one. The two in the middle of a
/// commit are for every machine: there SQLite has begun its `-journal`, and the file is as it was.
pub const STEPS_OF_A_COPY: [&str; 9] = [
    "the budget came",
    "in the middle of closing the budget",
    "in the middle of opening the budget",
    "the queue is copied",
    "the copy of the queue has no token",
    "the queue is kept",
    "the machine is a copy",
    "the machine is no copy",
    "the last version is in queue.db",
];

/// Those of a change on its way from a copy to its main server, in their order. The change is saved on
/// the main server between the second and the third.
pub const STEPS_OF_A_CHANGE: [&str; 6] = [
    "the change is queued",
    "the change is marked as sent",
    "the change of a device is saved",
    "the answer came",
    "the log is in kanz.db",
    "the row is saved",
];

/// A change that waited is not going to be made. A test in the same process looks at the budget just then,
/// to see for itself that this is right. No test ends the program here.
pub const STEPS_OF_AN_END: [&str; 2] = ["it had nothing to do", "it is set aside"];

/// What a person chose about a change that was set aside is on the disk: it is in the queue again, or left out.
pub const STEPS_OF_A_CHOICE: [&str; 2] = ["it is kept", "it is left out"];

/// Those of a copy that becomes the main server, in their order. The count is in both files between the
/// second and the third, which comes for each change that waited. The others of those are in
/// [`STEPS_OF_A_CHANGE`].
pub const STEPS_OF_A_PROMOTION: [&str; 3] = [
    "the copy is backed up",
    "the machine is the main server",
    "the change that waited is saved",
];

/// Those of a copy that works without its main server, in their order: a new `offline.db`, a change that is
/// made on it, and the way back.
pub const STEPS_OFFLINE: [&str; 5] = [
    "offline.db is copied",
    "the numbers are given",
    "offline.db is made",
    "the change is in offline.db",
    "offline.db is left",
];

/// Those of a copy whose `kanz.db` is lost, and whose `offline.db` is kept for that.
pub const STEPS_OF_A_LOSS: [&str; 2] = ["offline.db is one file", "the whole budget is kept"];

/// What was written is committed, so it is in the log, and nobody has looked at the file since. A test has
/// something happen to the file just then. No test ends the program here.
pub const STEPS_OF_A_COMMIT: [&str; 1] = ["it is committed"];

/// Somebody has looked at the file, to see whether it is at rest. A test writes to it each time, so that it
/// never is. No test ends the program here.
pub const STEPS_OF_A_LOOK: [&str; 1] = ["the file was looked at"];

/// Comes to a step in the next commit of a connection, once SQLite has begun it. With no name it does
/// not any more.
pub(crate) fn step_in_the_commit(sql: &mut Connection, name: Option<&'static str>) -> Result<()> {
    #[cfg(debug_assertions)]
    sql.commit_hook(name.map(|name| {
        move || {
            step(name);
            // It goes on.
            false
        }
    }))?;
    #[cfg(not(debug_assertions))]
    let _ = (sql, name);
    Ok(())
}

/// What hears of each step.
pub type Hears = Box<dyn Fn(&str)>;

#[cfg(debug_assertions)]
thread_local! {
    static HEARS: RefCell<Option<Hears>> = const { RefCell::new(None) };
}

/// Has something hear of each step that the work on this thread comes to, before it goes on.
#[cfg(debug_assertions)]
pub fn at_each_step(hears: Option<Hears>) {
    HEARS.with_borrow_mut(|now| *now = hears);
}

/// The work comes to a step. The crates above this one have some of their own.
pub fn step(name: &str) {
    debug_assert!(
        [
            &STEPS[..],
            &STEPS_OF_A_COPY,
            &STEPS_OF_A_CHANGE,
            &STEPS_OF_AN_END,
            &STEPS_OF_A_CHOICE,
            &STEPS_OF_A_COMMIT,
            &STEPS_OF_A_LOOK,
            &STEPS_OF_A_LOSS,
            &STEPS_OF_A_PROMOTION,
            &STEPS_OFFLINE
        ]
        .iter()
        .any(|steps| steps.contains(&name)),
        "{name} is no step"
    );
    #[cfg(debug_assertions)]
    if std::env::var_os("KANZ_END_AT").is_some_and(|at| at == name) {
        std::process::exit(9);
    }
    #[cfg(debug_assertions)]
    HEARS.with_borrow(|hears| {
        if let Some(hears) = hears {
            hears(name);
        }
    });
}
