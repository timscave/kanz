//! What became of a change that was not made. Its row in `queue.db` says why, and nobody has to believe
//! that: it is held against the budget as it was just then.

use std::collections::BTreeSet;
use std::path::Path;

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Clock, Commands, Limits};
use kanz_core::Entity;
use kanz_ops::Code;
use kanz_store::{LoggedRow, open_reader};
use serde_json::{Value, json};

use crate::already::instead;
use crate::ledger::{Asked, record};
use crate::machine::log_of;
use crate::net::folder;

/// Why a change was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The budget was already as it would have left it (R27).
    NothingToDo,
    /// Somebody else changed what it replaces (R24).
    Changed,
    Refused,
    Unreadable,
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
    /// The records it touched when it was made.
    touches: BTreeSet<String>,
    /// The changes that the same machine sent itself.
    own: BTreeSet<String>,
    made_at: i64,
    budget: tempfile::TempDir,
}

/// Which row of which queue. A number is never used again.
pub type RowId = (String, i64);

fn copied(from: &Path) -> tempfile::TempDir {
    let folder = folder();
    kanz_store::copy_file(from, &folder.path().join("kanz.db")).unwrap();
    folder
}

impl Ended {
    /// The rows of a machine that ended since somebody looked, without their change being made.
    pub fn new_ones(from: &Path, who: usize, known: &mut BTreeSet<RowId>) -> Vec<Self> {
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
            let why = match why.as_deref() {
                None => Why::NothingToDo,
                Some("changed") => Why::Changed,
                Some("refused") => Why::Refused,
                Some(_) => Why::Unreadable,
            };
            let input = input.map_or(Value::Null, |text| serde_json::from_str(&text).unwrap());
            let touches: Vec<Vec<Value>> = serde_json::from_str(&touches).unwrap();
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
                    touches: touches.iter().map(|one| named(one)).collect(),
                    own: own.clone(),
                    made_at: row.get(7)?,
                    budget: folder(),
                },
            ))
        });
        let mut new = Vec::new();
        for (id, one) in rows.unwrap().map(Result::unwrap) {
            // Those of a replaced history end all together, and no budget says anything of them.
            if one.why != Why::Unreadable && known.insert((one.key.clone(), id)) {
                let budget = copied(&from.join("kanz.db"));
                new.push(Self { budget, ..one });
            }
        }
        new
    }

    /// What a main server said of a change that came to it. Nothing when its budget is another one by
    /// now than the one that the change was compared with.
    pub fn by_a_main_server(from: &Path, who: usize, body: &Value, code: Code) -> Option<Self> {
        let (based_on, made_at) = (body["based_on"].as_u64()?, body["made_at"].as_i64()?);
        let budget = copied(&from.join("kanz.db"));
        let log = log_of(&budget.path().join("kanz.db"))?;
        let is_the_same = log.last().map_or(0, |last| last.version) == based_on;
        is_the_same.then(|| Self {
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
            touches: BTreeSet::new(),
            own: BTreeSet::new(),
            made_at,
            budget,
        })
    }

    /// What is wrong about it.
    pub fn is_wrong(&self, asked: &Asked) -> Option<String> {
        let path = self.budget.path().join("kanz.db");
        match self.why {
            Why::NothingToDo => {
                let month = self.made_on.get(..7).unwrap_or_default();
                let has = instead(asked, &open_reader(&path).unwrap(), month)?;
                Some(format!("had something to do: {has}"))
            }
            Why::Changed => {
                let log = log_of(&path).unwrap();
                let is_later = |key: Option<&String>, version| {
                    version > self.based_on && key.is_none_or(|key| !self.own.contains(key))
                };
                let later = log
                    .iter()
                    .filter(|one| is_later(one.key.as_ref(), one.version));
                let mut rows = later.flat_map(|one| &one.rows);
                // What it asks for is worked out from all that is in the account.
                let is_it = |row: &LoggedRow| {
                    asked.name == "reconcile" || self.touches.contains(&name_of(row))
                };
                let is_true = rows.any(is_it);
                (!is_true).then(|| {
                    format!("was set aside as changed, and since version {} nobody else did anything to {:?}",
                        self.based_on, self.touches)
                })
            }
            Why::Refused => {
                let clock = Clock::fixed(TimeZone::UTC, self.made_at);
                let commands = Commands::open(&path, clock, Limits::default()).unwrap();
                let mut input = self.input.clone();
                let fields = input.as_object_mut()?;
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
                let done = commands.call(asked.name, input, Caller::OWNER);
                done.ok()
                    .map(|done| format!("was refused, and could be done: {}", done["did"]))
            }
            Why::Unreadable => Some("cannot be read".to_owned()),
        }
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
