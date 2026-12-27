//! What a main server answers another machine that has a copy of its budget: who it is, the whole
//! file, and the log (`docs/architecture/sync.md`). These are for a server, so they are no operations
//! and no assistant has them.

use kanz_core::Date;
use kanz_ops::{Code, Problem};
use kanz_store::{
    FILE_VERSION, Last, Logged, Standing, ToSend, has_room, log, to_send, whole_after,
};
use serde::{Deserialize, Serialize};

use crate::commands::held;
use crate::{Commands, problem};

/// The number of the data format: of the inputs of the writes, and of the record of the log (R36).
/// It goes up when either changes, and then the queue gets a step that brings an input from the
/// number before to this one (R38). It has nothing to do with the version of Kanz or of the file.
///
/// `docs/data-format.json` has what each number stands for, and the test `data_format` holds the two
/// together.
pub const DATA_FORMAT: i64 = 1;

/// No budget is replaced this often. A count that is further above is wrong, and would stop the main
/// server for good.
const MOST_ABOVE: i64 = 1000;

/// Whether a budget can have been replaced so often, when it was `known` times before. The count of a
/// budget that is not known here is `known` as 0.
pub fn is_possible(count: i64, known: i64) -> bool {
    count >= 0 && count <= known.saturating_add(MOST_ABOVE)
}

/// What has to be free for a main server to say that it can take changes.
pub const ROOM: u64 = 1 << 20;

/// The largest body of a request, for every server of Kanz. A copy puts no change into its queue that would
/// be larger on its way: the main server would never take it.
pub const LARGEST_BODY: usize = 2 << 20;

/// The refusal of a change that is larger than [`LARGEST_BODY`].
pub fn too_large() -> Problem {
    Problem::new(
        Code::InvalidInput,
        "This change is larger than the main server takes.",
    )
    .next("Make it shorter, or make it in parts.")
}

/// What a copy says of itself with each request. Nothing where it said nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopySays {
    /// `Kanz-Budget`: the identity of its budget.
    pub budget: Option<String>,
    /// `Kanz-Format`: its data format.
    pub format: Option<i64>,
    /// `Kanz-Replaced`: the replacement count it knows.
    pub replaced: Option<i64>,
    /// `Kanz-Joins`: whether a person makes a main server a copy of this one. Its own count is no reason to
    /// stop then, and this one goes above it (R41).
    pub joins: bool,
}

/// What a main server says of itself. It only ever gets more fields, so that two versions of Kanz
/// understand each other here before they know that they do not elsewhere (R9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The identity of the budget.
    pub budget: String,
    /// The name of this machine.
    pub name: String,
    pub replaced: i64,
    /// The highest count that another machine told it, 0 for none. Nothing from a version that does not say it.
    #[serde(default)]
    pub heard: Option<i64>,
    /// Whether it is the main server, as far as it knows.
    pub current: bool,
    /// Whether the history here begins with the one of the copy (R6).
    pub known: bool,
    /// 0 for a budget that was not started.
    pub version: u64,
    pub format: i64,
    /// The version of the budget file.
    pub file: usize,
    /// The version of Kanz.
    pub kanz: String,
    /// The clock here.
    pub at: i64,
    pub today: Date,
}

/// The next of the log, as much as goes into one page.
#[derive(Debug)]
pub enum LogPart {
    /// The oldest first. None when there is no more yet.
    Next(Vec<Logged>),
    /// The next change is in the file and cannot be read, now or later.
    Damaged(Problem),
}

fn is_main(standing: &Standing) -> bool {
    !standing.is_copy && !standing.was_replaced()
}

fn replaced() -> Problem {
    Problem::new(
        Code::Replaced,
        "The main server has changed: another computer took its place, or its budget was put back to \
         an earlier day.",
    )
    .next("Connect to the computer that is the main server now.")
}

impl Commands {
    /// What `queue.db` says of this machine now.
    pub fn standing(&self) -> Result<Standing, Problem> {
        self.machine().standing().map_err(problem)
    }

    /// Keeps a higher replacement count for the budget here. Anything else about it is left. `told`
    /// is called when this machine is no main server from now on, or is one with another count.
    fn hear(&self, says: &CopySays, told: impl FnOnce()) -> Result<(), Problem> {
        let (Some(budget), Some(count)) = (&says.budget, says.replaced) else {
            return Ok(());
        };
        if budget != self.identity() {
            return Ok(());
        }
        let mut store = says.joins.then(|| self.opened()).transpose()?;
        let machine = held(&self.machine);
        let before = machine.standing().map_err(problem)?;
        if count <= before.count() || !is_possible(count, before.replaced) {
            return Ok(());
        }
        if let Some(store) = store.as_mut().filter(|_| is_main(&before)) {
            let did = "Stayed the main server: another one is about to be its copy";
            let at = self.clock().now().at;
            machine.raise(store, count, at, did).map_err(problem)?;
            self.read_role(&machine)?;
            told();
            return Ok(());
        }
        machine.heard_of(count).map_err(problem)?;
        self.read_role(&machine)?;
        if is_main(&before) {
            told();
        }
        Ok(())
    }

    /// Refuses a request of a copy that this machine is not the main server for. The first of these
    /// that is so is the answer, and what comes after it is not looked at. A request that says
    /// nothing is of no copy.
    pub fn fits(&self, says: &CopySays, told: impl FnOnce()) -> Result<(), Problem> {
        if *says == CopySays::default() {
            return Ok(());
        }
        if says
            .budget
            .as_deref()
            .is_some_and(|one| one != self.identity())
        {
            return Err(
                Problem::new(Code::OtherBudget, "The main server has another budget.")
                    .next("Correct the address, or connect again and choose which budget to keep."),
            );
        }
        if says.format.is_some_and(|format| format != DATA_FORMAT) {
            return Err(Problem::new(
                Code::OtherFormat,
                "The two machines have versions of Kanz that do not understand each other.",
            )
            .next("Update Kanz on the machine that is behind."));
        }
        let standing = self.standing()?;
        if let Some(count) = says.replaced {
            if says.budget.is_none() {
                return Err(Problem::invalid(
                    "Kanz-Replaced is the count of a budget, and Kanz-Budget does not say of which.",
                ));
            }
            if !is_possible(count, standing.replaced) {
                return Err(Problem::invalid(format!(
                    "The budget was replaced {} times, and never {count} times.",
                    standing.replaced
                )));
            }
            self.hear(says, told)?;
            if count != standing.replaced {
                return Err(replaced());
            }
        }
        if is_main(&standing) {
            Ok(())
        } else {
            Err(replaced())
        }
    }

    /// Refuses what only a main server gives.
    pub fn is_main_server(&self) -> Result<(), Problem> {
        if is_main(&self.standing()?) {
            Ok(())
        } else {
            Err(replaced())
        }
    }

    /// Who this is. `had` is what the copy had: the last version of its budget file, and a later one that it knows
    /// of when that file is an older one. Nothing when it never had a budget. No header is a reason to refuse it:
    /// this is how a copy finds out what is wrong.
    pub fn hello<'a>(
        &self,
        says: &CopySays,
        had: impl IntoIterator<Item = &'a Last> + Clone,
        told: impl FnOnce(),
    ) -> Result<Hello, Problem> {
        self.hear(says, told)?;
        let folder = self.path().parent().unwrap_or(std::path::Path::new("."));
        if !has_room(folder, ROOM).map_err(problem)? {
            return Err(crate::error::full());
        }
        let standing = self.standing()?;
        // Nobody can have the version of an `offline.db`.
        let (version, known) = self.confirmed().reading(|reading| {
            let known = has_all(reading.sql, had.clone())?;
            Ok((reading.context.budget.version, known))
        })?;
        let now = self.clock().now();
        Ok(Hello {
            budget: self.identity().to_owned(),
            current: is_main(&standing),
            name: standing.name,
            replaced: standing.replaced,
            heard: Some(standing.heard),
            known,
            version,
            format: DATA_FORMAT,
            file: FILE_VERSION,
            kanz: env!("CARGO_PKG_VERSION").to_owned(),
            at: now.at,
            today: now.today,
        })
    }

    /// Refuses to send the log to a copy whose history is not the beginning of this one. `had` is as for hello.
    /// `name` is the name of the machine that follows, where it said it.
    pub fn may_follow<'a>(
        &self,
        had: impl IntoIterator<Item = &'a Last> + Clone,
        name: Option<&str>,
    ) -> Result<(), Problem> {
        self.is_main_server()?;
        if !self.reading(|reading| has_all(reading.sql, had.clone()))? {
            return Err(replaced());
        }
        if let Some(name) = name {
            // The one that this machine took the place of has nothing left to hear.
            self.machine().is_followed_by(name).map_err(problem)?;
        }
        Ok(())
    }

    /// The log after a version. What it has is on the disk (R8).
    pub fn log_after(&self, version: u64) -> Result<LogPart, Problem> {
        self.reading(|reading| match whole_after(reading.sql, version) {
            Ok(page) => Ok(LogPart::Next(page)),
            Err(error) if error.is_damage() => Ok(LogPart::Damaged(
                Problem::new(Code::Internal, format!("{error}."))
                    .next("Run kanz check on the main server."),
            )),
            Err(error) => Err(problem(error)),
        })
    }

    /// The whole budget, for a machine that has none or another history. One is made at a time.
    pub fn file_to_send(&self) -> Result<ToSend, Problem> {
        self.is_main_server()?;
        let _alone = held(&self.sending);
        self.read_in_place(|| to_send(self.path()).map_err(problem))
    }
}

/// Whether the history here has each of these versions.
fn has_all<'a>(
    sql: &rusqlite::Connection,
    had: impl IntoIterator<Item = &'a Last>,
) -> Result<bool, Problem> {
    for one in had {
        if !begins_with(sql, one)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn begins_with(sql: &rusqlite::Connection, last: &Last) -> Result<bool, Problem> {
    let here = log::origin(sql, last.version).map_err(problem)?;
    Ok(here.is_some_and(|here| here.stamp == last.stamp))
}
