//! What became of a change that was not made. Its row in `queue.db` says why, and nobody has to believe
//! that: it is held against the budget as it was just then.

use std::collections::BTreeSet;
use std::path::Path;

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Clock, Commands, Limits, Now};
use kanz_core::{Change, Date, Entity, Id};
use kanz_ops::{Code, Problem};
use kanz_store::{Logged, LoggedRow, open_reader};
use serde_json::{Value, json};

use crate::already::instead;
use crate::ledger::{Asked, record};
use crate::machine::{Knows, log_of};
use crate::net::folder;

/// Why a change was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// The budget was already as it would have left it (R27).
    NothingToDo,
    /// Somebody else changed what it replaces (R24).
    Changed,
    Refused,
    /// The history that it was made for was replaced, so its numbers mean nothing any more (R44).
    Unreadable,
}

impl Why {
    /// As a row has it.
    pub fn of(why: Option<&str>) -> Self {
        match why {
            None => Self::NothingToDo,
            Some("changed") => Self::Changed,
            Some("refused") => Self::Refused,
            Some(_) => Self::Unreadable,
        }
    }
}

/// Whether the budget that is about to take the place of the one of a machine has another history: it does
/// not have the last version that the machine had.
pub fn is_another_history(folder: &Path) -> bool {
    let budget = folder.join("kanz.db");
    let last = |path: &Path, says: &str| -> Option<String> {
        let sql = open_reader(path).ok()?;
        sql.query_row(says, [], |row| row.get(0)).ok()?
    };
    let stamp = match budget.exists() {
        true => last(
            &budget,
            "SELECT stamp FROM applications ORDER BY version DESC LIMIT 1",
        ),
        false => None,
    };
    // Its file may be lost.
    let stamp = stamp.or_else(|| last(&folder.join("queue.db"), "SELECT stamp FROM machine"));
    let Some(stamp) = stamp else { return true };
    let sql = open_reader(&kanz_store::new_file(&budget)).unwrap();
    let has = "SELECT count(*) FROM applications WHERE stamp = ?1";
    sql.query_row(has, [stamp], |row| row.get::<_, i64>(0))
        .unwrap()
        == 0
}

/// The changes that lost their numbers on a machine since somebody looked.
pub fn without_numbers(folder: &Path, known: &mut BTreeSet<End>) -> Vec<String> {
    let sql = open_reader(&folder.join("queue.db")).unwrap();
    let says = "SELECT key, id FROM queue WHERE state = 'conflict' AND why = 'unreadable'";
    let mut rows = sql.prepare(says).unwrap();
    let rows = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?, Why::Unreadable)));
    let rows = rows.unwrap().map(Result::unwrap);
    let new = rows.filter(|one: &End| known.insert(one.clone()));
    new.map(|(key, ..)| key).collect()
}

/// The last version of the budget in a folder, and 0 when there is none that can be read.
pub fn version_of(folder: &Path) -> u64 {
    let read = || {
        let sql = open_reader(&folder.join("kanz.db")).ok()?;
        let says = "SELECT max(version) FROM applications";
        sql.query_row(says, [], |row| row.get::<_, Option<i64>>(0))
            .ok()?
    };
    read()
        .and_then(|version| u64::try_from(version).ok())
        .unwrap_or(0)
}

/// Whether the budget in a folder has a version with this stamp.
pub fn has_the_stamp(folder: &Path, stamp: &str) -> bool {
    keys(&folder.join("kanz.db"), "SELECT stamp FROM applications").contains(stamp)
}

/// What a machine had when another budget took the place of the one there.
#[derive(Default)]
pub struct Had {
    pub is_copy: bool,
    /// When that was.
    pub at: Option<u32>,
    /// The keys of the changes in its budget, and of those in its queue.
    pub made: BTreeSet<String>,
    pub queued: BTreeSet<String>,
}

pub fn what_is_on(folder: &Path) -> Had {
    let budget = folder.join("kanz.db");
    let made = "SELECT idempotency_key FROM applications WHERE idempotency_key IS NOT NULL";
    let made = match budget.exists() {
        true => keys(&budget, made),
        false => BTreeSet::new(),
    };
    let queue = folder.join("queue.db");
    Had {
        at: None,
        is_copy: Knows::read(&queue).is_some_and(|knows| knows.is_copy()),
        made,
        queued: keys(&queue, "SELECT key FROM queue"),
    }
}

/// Nothing when the file cannot be read.
fn keys(path: &Path, says: &str) -> BTreeSet<String> {
    let read = || {
        let sql = open_reader(path).ok()?;
        let mut sql = sql.prepare(says).ok()?;
        let all = sql.query_map([], |row| row.get(0)).ok()?;
        all.collect::<Result<BTreeSet<String>, _>>().ok()
    };
    read().unwrap_or_default()
}

/// A change that was not made, and the budget that it was compared with.
pub struct Ended {
    pub key: String,
    pub who: usize,
    pub why: Why,
    /// The version it was made on.
    based_on: u64,
    made_on: String,
    /// The exact input, when it is still there.
    input: Value,
    /// The records it replaced when it was made, and none that it only added to (R23).
    replaces: BTreeSet<String>,
    /// The changes that the same machine sent itself.
    own: BTreeSet<String>,
    made_at: i64,
    /// The day it was at the main server that said so.
    there: Option<Date>,
    /// Whether that one had another version than the one that the change was compared with, before it
    /// answered and after.
    is_at_another_version: bool,
    budget: tempfile::TempDir,
}

/// The end of a row: its key, its number and why. A number is never used again. One row can end twice: it
/// was set aside, and then its history was replaced.
pub type End = (String, i64, Why);

fn copied(from: &Path) -> tempfile::TempDir {
    let folder = folder();
    kanz_store::copy_file(from, &folder.path().join("kanz.db")).unwrap();
    folder
}

impl Ended {
    /// The rows of a machine that ended since somebody looked, without their change being made.
    pub fn new_ones(from: &Path, who: usize, known: &mut BTreeSet<End>) -> Vec<Self> {
        let sql = open_reader(&from.join("queue.db")).unwrap();
        let own = "SELECT key FROM queue WHERE state IN ('sent', 'saved')";
        let mut own = sql.prepare(own).unwrap();
        let own = own.query_map([], |row| row.get(0)).unwrap();
        let own: BTreeSet<String> = own.map(Result::unwrap).collect();
        let says = "SELECT id, key, why, based_on, made_on, input, touches, made_at FROM queue
             WHERE state = 'conflict' OR (state = 'saved' AND version IS NULL)";
        let mut rows = sql.prepare(says).unwrap();
        let rows = rows.query_map([], |row| {
            let (why, input): (Option<String>, Option<String>) = (row.get(2)?, row.get(5)?);
            let (based_on, touches): (i64, String) = (row.get(3)?, row.get(6)?);
            let why = Why::of(why.as_deref());
            let input = input.map_or(Value::Null, |text| serde_json::from_str(&text).unwrap());
            let touches: Vec<Vec<Value>> = serde_json::from_str(&touches).unwrap();
            let replaces = touches
                .iter()
                .filter(|one| one.last() == Some(&json!("replaces")));
            let id: i64 = row.get(0)?;
            Ok((
                id,
                Self {
                    key: row.get(1)?,
                    who,
                    why,
                    based_on: u64::try_from(based_on).unwrap(),
                    made_on: row.get(4)?,
                    input,
                    replaces: replaces.map(|one| named(one)).collect(),
                    own: own.clone(),
                    made_at: row.get(7)?,
                    there: None,
                    is_at_another_version: false,
                    budget: folder(),
                },
            ))
        });
        let mut new = Vec::new();
        for (id, one) in rows.unwrap().map(Result::unwrap) {
            if known.insert((one.key.clone(), id, one.why)) {
                let budget = copied(&from.join("kanz.db"));
                new.push(Self { budget, ..one });
            }
        }
        new
    }

    /// What a main server said of a change that came to it when it had version `before`. Nothing when it has
    /// saved something since: nobody knows what it was compared with.
    pub fn by_a_main_server(
        from: &Path,
        who: usize,
        today: Date,
        body: &Value,
        code: Code,
        before: u64,
    ) -> Option<Self> {
        let (based_on, made_at) = (body["based_on"].as_u64()?, body["made_at"].as_i64()?);
        if version_of(from) != before {
            return None;
        }
        Some(Self {
            key: body["idempotency_key"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            who,
            why: match code {
                Code::NothingToDo => Why::NothingToDo,
                _ => Why::Refused,
            },
            based_on,
            made_on: body["made_on"].as_str().unwrap_or_default().to_owned(),
            input: body.clone(),
            replaces: BTreeSet::new(),
            own: BTreeSet::new(),
            made_at,
            there: Some(today),
            is_at_another_version: before != based_on,
            budget: copied(&from.join("kanz.db")),
        })
    }

    /// What somebody was told at once: that there is nothing to do. Nothing when the budget cannot be read.
    pub fn at_once(from: &Path, who: usize, now: Now, asked: &Asked) -> Option<Self> {
        let budget = folder();
        kanz_store::copy_file(&from.join("kanz.db"), &budget.path().join("kanz.db")).ok()?;
        Some(Self {
            key: asked.full.clone(),
            who,
            why: Why::NothingToDo,
            based_on: 0,
            made_on: now.today.to_string(),
            input: Value::Null,
            replaces: BTreeSet::new(),
            own: BTreeSet::new(),
            made_at: now.at,
            there: None,
            is_at_another_version: false,
            budget,
        })
    }

    /// Whether it was made on a day that has not come yet at the main server, or before the budget began. Two
    /// days apart are no wonder.
    fn is_of_a_wrong_day(&self) -> bool {
        let made_on: Option<Date> = self.made_on.parse().ok();
        let (Some(there), Some(made_on)) = (self.there, made_on) else {
            return false;
        };
        let sql = open_reader(&self.budget.path().join("kanz.db")).unwrap();
        let began = "SELECT date(at, 'unixepoch') FROM applications ORDER BY version LIMIT 1";
        let began: String = sql.query_row(began, [], |row| row.get(0)).unwrap();
        let began: Date = began.parse().unwrap();
        made_on > there.plus_days(2).unwrap() || began > made_on.plus_days(2).unwrap()
    }

    /// What the change would do to that budget.
    fn would(&self, asked: &Asked) -> Result<Value, Problem> {
        let clock = Clock::fixed(TimeZone::UTC, self.made_at);
        let path = self.budget.path().join("kanz.db");
        let commands = Commands::open(&path, clock, Limits::default()).unwrap();
        // The exact input is gone when nothing was left to do.
        let mut input = match self.input.is_null() {
            true => asked.body.clone(),
            false => self.input.clone(),
        };
        let fields = input.as_object_mut().unwrap();
        for of_the_way in [
            "idempotency_key",
            "reason",
            "based_on",
            "made_at",
            "made_on",
        ] {
            fields.remove(of_the_way);
        }
        fields.insert("dry_run".to_owned(), json!(true));
        fields.insert("patch".to_owned(), json!(true));
        commands.call(asked.name, input, Caller::OWNER)
    }

    /// The records that it would replace. What it only adds to is in nobody's way (R23).
    fn would_replace(&self, asked: &Asked) -> BTreeSet<String> {
        let Ok(done) = self.would(asked) else {
            return BTreeSet::new();
        };
        let patch: Vec<Change> = serde_json::from_value(done["patch"].clone()).unwrap();
        let given = |field: &str| !self.input[field].is_null();
        let sets = asked.name == "assign" && (given("amount") || given("like"));
        let replaces = |change: &&Change| match change {
            Change::Assignment(_) => sets,
            Change::Account(delta) => delta.before.is_some(),
            Change::Group(delta) => delta.before.is_some(),
            Change::Category(delta) => delta.before.is_some(),
            Change::Transaction(delta) => delta.before.is_some(),
            _ => true,
        };
        patch
            .iter()
            .filter(replaces)
            .map(name_of_a_change)
            .collect()
    }

    /// The account whose transactions it is worked out from.
    fn worked_out_from(&self, asked: &Asked) -> Option<Id> {
        let adjusts = asked.name == "reconcile" && self.input["adjust"] == json!(true);
        self.input["account"].as_i64().filter(|_| adjusts)
    }

    /// What is wrong about it.
    pub fn is_wrong(&self, asked: &Asked) -> Option<String> {
        let path = self.budget.path().join("kanz.db");
        if self.is_at_another_version && !self.is_of_a_wrong_day() {
            return Some(format!(
                "was compared with version {} and refused with {:?} at another one, where only `stale` is right",
                self.based_on, self.why
            ));
        }
        match self.why {
            Why::NothingToDo => {
                let month = self.made_on.get(..7).unwrap_or_default();
                let sql = open_reader(&path).unwrap();
                let has = match instead(asked, &sql, month) {
                    Some(has) => has?,
                    // It is not known here, so the budget is asked once more.
                    None => self.would(asked).ok()?["did"].to_string(),
                };
                Some(format!("had something to do: {has}"))
            }
            Why::Changed => {
                let log = log_of(&path).unwrap();
                // What the budget does by itself is in nobody's way, and neither is what this machine sent.
                let is_later = |one: &&Logged| {
                    let is_own = one.key.as_ref().is_some_and(|key| self.own.contains(key));
                    one.version > self.based_on && !one.change.automatic && !is_own
                };
                let mut rows = log.iter().filter(is_later).flat_map(|one| &one.rows);
                // What it replaced when it was made, and what it would replace now (R24).
                let now = self.would_replace(asked);
                let account = self.worked_out_from(asked);
                let is_in_it = |row: &LoggedRow| match row.change().unwrap() {
                    Change::Transaction(delta) => {
                        let mut sides = delta.before.iter().chain(&delta.after);
                        account.is_some() && sides.any(|one| Some(one.account) == account)
                    }
                    _ => false,
                };
                let is_it = |row: &LoggedRow| {
                    let name = name_of(row);
                    self.replaces.contains(&name) || now.contains(&name) || is_in_it(row)
                };
                let is_true = rows.any(is_it);
                (!is_true).then(|| {
                    format!(
                        "was set aside as changed, and since version {} nobody else did anything to {:?} or {now:?}",
                        self.based_on, self.replaces
                    )
                })
            }
            Why::Refused if self.is_of_a_wrong_day() => None,
            Why::Refused => {
                let done = self.would(asked).ok()?;
                Some(format!("was refused, and could be done: {}", done["did"]))
            }
            Why::Unreadable => Some("cannot be read".to_owned()),
        }
    }
}

fn name_of_a_change(change: &Change) -> String {
    let word = json!(change.entity());
    match change {
        Change::Assignment(delta) => {
            let one = delta.after.as_ref().or(delta.before.as_ref()).unwrap();
            format!("{word} {} {}", json!(one.category), json!(one.month))
        }
        _ => format!("{word} {}", change.id()),
    }
}

/// A record as `touches` has it.
fn named(touch: &[Value]) -> String {
    match touch {
        [entity, category, month, _] => format!("{entity} {category} {month}"),
        [entity, record, ..] => format!("{entity} {record}"),
        _ => String::new(),
    }
}

/// The same for a row of the log.
fn name_of(row: &LoggedRow) -> String {
    let (entity, id, assigned) = record(row);
    let word = json!(entity);
    match entity {
        Entity::Assignment => format!("{word} {assigned}"),
        _ => format!("{word} {id}"),
    }
}
