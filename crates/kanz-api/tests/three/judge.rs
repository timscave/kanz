//! What became of a change that was not made. Its row in `queue.db` says why, and nobody has to believe
//! that: it is held against the budget as it was just then.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Clock, Commands, Limits, Now};
use kanz_core::{Change, Date, Entity, Id};
use kanz_ops::{Code, Problem};
use kanz_store::{
    Logged, LoggedRow, Numbers, OFFLINE_FILE, REAL_NUMBERS_END, offline_file, open_reader,
};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::already::instead;
use crate::ledger::{Asked, Made, Maker, record, replaced};
use crate::machine::{Knows, has, log_of, what_can_be_read};
use crate::net::{MADE_UP, folder};
use crate::settles::Front;
use crate::unknown::holds_nothing;

/// Why a change was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// The budget was already as it would have left it (R27).
    NothingToDo,
    /// Somebody else changed what it replaces (R24).
    Changed,
    Refused,
    /// It needs another one that is not made (R29).
    Waits,
    /// It was made in a history that was replaced, and nobody else has it (R44).
    OnlyHere,
    /// The history that it was made for was replaced, so its numbers mean nothing any more (R44). Or what it is
    /// about was made by a change that a person dropped.
    Unreadable,
}

impl Why {
    /// As a row has it.
    pub fn of(why: Option<&str>) -> Self {
        match why {
            None => Self::NothingToDo,
            Some("changed") => Self::Changed,
            Some("refused") => Self::Refused,
            Some("waits") => Self::Waits,
            Some("only_here") => Self::OnlyHere,
            Some(_) => Self::Unreadable,
        }
    }
}

/// Whether the budget that is about to take the place of the one of a machine has another history: it does
/// not have the last version that the machine had.
fn is_another_history(folder: &Path) -> bool {
    let budget = folder.join("kanz.db");
    let last = |path: &Path, says: &str| -> Option<String> {
        let sql = open_reader(path).ok()?;
        sql.query_row(says, [], |row| row.get(0)).ok()?
    };
    let of_the_file = match budget.exists() {
        true => last(
            &budget,
            "SELECT stamp FROM applications ORDER BY version DESC LIMIT 1",
        ),
        false => None,
    };
    // Its file may be lost, or an older one (R10).
    let of_the_queue = last(&folder.join("queue.db"), "SELECT stamp FROM machine");
    let sql = open_reader(&kanz_store::new_file(&budget)).unwrap();
    let has = |stamp: &String| {
        let has = "SELECT count(*) FROM applications WHERE stamp = ?1";
        sql.query_row(has, [stamp], |row| row.get::<_, i64>(0))
            .unwrap()
            > 0
    };
    let had = [of_the_file, of_the_queue];
    let mut had = had.iter().flatten().peekable();
    had.peek().is_none() || !had.all(has)
}

/// Each change that is in no budget of a machine, or that lost its numbers, and whether it has its input.
fn in_the_list(queue: &Connection) -> Vec<(End, bool)> {
    let says = "SELECT key, id, why, input IS NOT NULL FROM queue WHERE state = 'conflict'
         OR (state = 'dropped' AND why = 'unreadable' AND problem IS NULL)";
    let mut rows = queue.prepare(says).unwrap();
    let rows = rows.query_map([], |row| {
        let why: Option<String> = row.get(2)?;
        let end: End = (row.get(0)?, row.get(1)?, Why::of(why.as_deref()));
        Ok((end, row.get::<_, bool>(3)?))
    });
    rows.unwrap().map(Result::unwrap).collect()
}

/// What a machine has in its list since its history was replaced, and what is wrong about that. `known` are the
/// ends that were looked at before. It is held against the two budget files, as they were just before.
pub fn of_another_history(
    folder: &Path,
    had: &Had,
    known: &mut BTreeSet<End>,
) -> (Vec<(String, Why)>, Option<String>) {
    let sql = open_reader(&folder.join("queue.db")).unwrap();
    let rows = in_the_list(&sql);
    let mut wrong = None;
    let mut new = Vec::new();
    let is_restored = had.came == Came::Backup;
    for ((key, id, why), has_input) in rows {
        let end = (key.clone(), id, why);
        if !known.insert(end.clone()) || had.aside.contains(&end) {
            continue;
        }
        let what = match why {
            Why::OnlyHere if is_restored => Some("comes back after a backup, and nobody asked"),
            Why::OnlyHere if had.there.contains(&key) => {
                Some("is only here, and the budget has it")
            }
            Why::OnlyHere if !had.made.contains(&key) => Some("is only here, and was not here"),
            Why::Unreadable if had.came == Came::Same => {
                Some("lost its numbers, and the budget that came has all of it")
            }
            // The file that was here says what each number stood for.
            Why::Unreadable if had.says_what_was_meant && has_input => {
                Some("lost its numbers, and the file that was here says what they meant")
            }
            Why::Waits if !waits_for_nothing(&sql, id).0.is_empty() => {
                Some("waits for something that it does not need")
            }
            _ => None,
        };
        wrong = wrong.or(what.map(|what| format!("{key} {what}")));
        new.push((key, why));
    }
    if had.came == Came::Another {
        // Nothing that only the old budget had is lost without a word.
        let has_a_row = "SELECT 1 FROM queue WHERE key = ?1 AND version IS NULL";
        let mut has_a_row = sql.prepare(has_a_row).unwrap();
        let mut only_here = had.made.difference(&had.there);
        let lost = only_here.find(|key| !has_a_row.exists([key]).unwrap());
        wrong = wrong.or(lost.map(|key| format!("{key} was only here, and is not in the list")));
    }
    (new, wrong)
}

/// The key and the number of every row in the queue of a machine.
pub fn rows_in(folder: &Path) -> Vec<(String, i64)> {
    let sql = open_reader(&folder.join("queue.db")).unwrap();
    let mut rows = sql.prepare("SELECT key, id FROM queue").unwrap();
    let rows = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    rows.unwrap().map(Result::unwrap).collect()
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

/// Whether a copy had a later version than its `kanz.db` has, as when somebody put an older one there.
pub fn had_more_than_its_file(folder: &Path) -> bool {
    let sql = open_reader(&folder.join("queue.db")).unwrap();
    let last = "SELECT max(coalesce((SELECT max(based_on) FROM queue WHERE state IN ('queued', 'sent')), 0),
             coalesce((SELECT version FROM machine), 0))";
    let last: i64 = sql.query_row(last, [], |row| row.get(0)).unwrap();
    u64::try_from(last).unwrap() > version_of(folder)
}

/// The budget file that a machine shows, its last version, and which file of that name it is. An `offline.db`
/// is there only while it is shown, and each one begins with the same versions.
pub fn shown_by(folder: &Path) -> (&'static str, u64, u64) {
    let budget = folder.join("kanz.db");
    let which = |file| std::fs::metadata(folder.join(file)).map_or(0, |one| one.ino());
    let more = has(&offline_file(&budget)).map(|(_, more)| more);
    match more {
        Some(more) => {
            let version = more.version.unwrap_or(0);
            (OFFLINE_FILE, version, which(OFFLINE_FILE))
        }
        None => ("kanz.db", version_of(folder), which("kanz.db")),
    }
}

/// Whether the budget in a folder has a version with this stamp.
pub fn has_the_stamp(folder: &Path, stamp: &str) -> bool {
    keys(&folder.join("kanz.db"), "SELECT stamp FROM applications").contains(stamp)
}

/// Which history a machine is about to get.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Came {
    /// It has all of the one that is here.
    #[default]
    Same,
    /// It has not, and comes from a main server.
    Another,
    /// Somebody restores a backup.
    Backup,
    /// It is of another budget.
    Budget,
}

/// What a machine had when another budget took the place of the one there.
#[derive(Default)]
pub struct Had {
    pub came: Came,
    /// The keys of the changes in the budget that comes.
    pub there: BTreeSet<String>,
    /// Whether the file here can be read and has the last version that the machine knew of.
    pub says_what_was_meant: bool,
    /// What was in its list already.
    pub aside: BTreeSet<End>,
    pub is_copy: bool,
    /// When that was.
    pub at: Option<u32>,
    /// The keys of the changes in its budget, and of those in its queue.
    pub made: BTreeSet<String>,
    pub queued: BTreeSet<String>,
}

/// The same with what is about to take its place.
pub fn what_is_replaced(folder: &Path, is_restored: bool) -> Had {
    let budget = folder.join("kanz.db");
    let new = kanz_store::new_file(&budget);
    let text = |path: &Path, says: &str| -> Option<String> {
        let sql = open_reader(path).ok()?;
        sql.query_row(says, [], |row| row.get(0)).ok()?
    };
    let machine = folder.join("queue.db");
    let same_budget =
        text(&machine, "SELECT budget FROM machine") == text(&new, "SELECT identity FROM budget");
    let last = text(&machine, "SELECT stamp FROM machine");
    let had = what_is_on(folder);
    let made = "SELECT idempotency_key FROM applications WHERE idempotency_key IS NOT NULL";
    Had {
        came: match (same_budget, is_restored) {
            (false, _) => Came::Budget,
            (true, true) => Came::Backup,
            (true, false) if is_another_history(folder) => Came::Another,
            (true, false) => Came::Same,
        },
        aside: open_reader(&machine).map_or_else(
            |_| BTreeSet::new(),
            |queue| {
                in_the_list(&queue)
                    .into_iter()
                    .map(|(end, _)| end)
                    .collect()
            },
        ),
        there: keys(&new, made),
        says_what_was_meant: budget.exists()
            && log_of(&budget)
                .is_some_and(|log| last.is_none_or(|last| log.iter().any(|one| one.stamp == last))),
        ..had
    }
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
        is_copy: Knows::read(&queue).is_some_and(|knows| knows.is_copy()),
        made,
        queued: keys(&queue, "SELECT key FROM queue"),
        ..Had::default()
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
    /// What the refusal said, if it was one.
    code: Option<Code>,
    /// The network said it in the place of a main server, three times (R17).
    is_made_up: bool,
    /// The version it was made on.
    based_on: u64,
    made_on: String,
    /// The exact input, when it is still there.
    input: Value,
    /// The records it replaced when it was made, and none that it only added to (R23).
    replaces: BTreeSet<String>,
    /// What was in front of whoever made it, or kept it last (R25).
    front: Front,
    /// The changes that the same machine sent itself.
    own: BTreeSet<String>,
    /// The groups and categories of somebody else that count as one that this machine made (R28), and that
    /// nobody here had seen when this change was made.
    others: BTreeSet<Id>,
    made_at: i64,
    /// The day it was at the main server that said so.
    pub there: Option<Date>,
    /// Whether that one had another version than the one that the change was compared with, before it
    /// answered and after.
    is_at_another_version: bool,
    /// Whether the `kanz.db` that it was compared with was older than the one it was made on. Then nobody can
    /// tell yet.
    is_on_an_older_file: bool,
    /// The numbers in the budget for the temporary ones that it does not have.
    numbers: BTreeMap<Id, Id>,
    /// Whether it is about something that is in no budget and that nothing in the queue is going to make, or may
    /// make once a person has chosen.
    is_about_nothing: bool,
    /// Those that it waits for and does not need, as far as somebody else can see.
    waits_for_nothing: Vec<i64>,
    /// Whether it waits for the one that made what it is about.
    pub is_about_what_waits: bool,
    budget: tempfile::TempDir,
}

/// The end of a row: its key, its number and why. A number is never used again. One row can end twice: it
/// was set aside, and then its history was replaced.
pub type End = (String, i64, Why);

/// Nothing when it cannot be read.
fn copied(from: &Path) -> Option<tempfile::TempDir> {
    let folder = folder();
    let copied = kanz_store::copy_file(from, &folder.path().join("kanz.db"));
    if copied.is_err() {
        holds_nothing("the budget that a change was compared with cannot be read any more");
    }
    copied.ok().map(|()| folder)
}

/// The numbers that a budget has for the temporary ones that are not in it. What each was given for is in
/// `queue.db`: a row keeps its temporary numbers, also when the change before it was saved long ago. Which number
/// that has by now is read from the log of the budget, and not from the pairs that the machine noted.
fn numbers(budget: &Path, queue: &Connection) -> BTreeMap<Id, Id> {
    let (Some((_, here)), Some(log)) = (has(budget), log_of(budget)) else {
        return BTreeMap::new();
    };
    // These are in no log: nobody made what they were given for. The ledger looks at what they stand for.
    let counted = "SELECT temporary, real FROM numbers WHERE since IS NOT NULL";
    let mut counted = queue.prepare(counted).unwrap();
    let counted = counted.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    let counted: BTreeMap<Id, Id> = counted.unwrap().map(Result::unwrap).collect();
    let made = Made::of(&log);
    let says = "SELECT temporary, key, kind, place FROM numbers WHERE kind <> 'version'";
    let mut given = queue.prepare(says).unwrap();
    let given = given.query_map([], |row| {
        let (kind, place): (String, i64) = (row.get(2)?, row.get(3)?);
        let maker = Maker {
            key: row.get(1)?,
            // A change has no kind.
            what: serde_json::from_value(json!(kind)).ok(),
            place: usize::try_from(place).unwrap(),
        };
        Ok((row.get(0)?, maker))
    });
    let given = given.unwrap().map(Result::unwrap);
    given
        .filter(|(temporary, _)| !here.made.contains_key(temporary))
        .filter_map(|(temporary, maker)| Some((temporary, made.number_of(&maker)?)))
        .chain(counted)
        .collect()
}

/// The records that an application replaced, by their names.
fn replaced_by(one: &Logged) -> BTreeSet<String> {
    let all = replaced(one, false).into_iter();
    all.map(|(entity, id, which)| match entity {
        Entity::Assignment => format!("{} {which}", json!(entity)),
        _ => format!("{} {id}", json!(entity)),
    })
    .collect()
}

/// Whether something is about a group or a category: it is that one, or it is in it.
fn is_about(value: &Value, id: Id) -> bool {
    match value {
        Value::Array(all) => all.iter().any(|one| is_about(one, id)),
        Value::Object(fields) => fields.iter().any(|(name, value)| {
            let is_one = ["category", "group"].contains(&&**name) && value.as_i64() == Some(id);
            is_one || is_about(value, id)
        }),
        _ => false,
    }
}

/// Gives every temporary number in a value the one that a budget has for it.
fn with_the_numbers(value: &mut Value, numbers: &BTreeMap<Id, Id>) {
    match value {
        Value::Number(number) => {
            let real = number.as_i64().and_then(|number| numbers.get(&number));
            if let Some(real) = real {
                *value = json!(real);
            }
        }
        Value::Array(all) => all
            .iter_mut()
            .for_each(|one| with_the_numbers(one, numbers)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|one| with_the_numbers(one, numbers)),
        _ => {}
    }
}

/// Those of the changes that one waits for which are to be made themselves, or which it has nothing to do with:
/// it uses no number that they made, and neither of the two replaces what the other one touches (R29).
///
/// And whether it uses a number that one of them made.
fn waits_for_nothing(queue: &Connection, id: i64) -> (Vec<i64>, bool) {
    let row = |id: i64| -> (String, String, Value, Vec<Vec<Value>>, String) {
        let says = "SELECT key, state, coalesce(input, 'null'), touches, waits_for FROM queue WHERE id = ?1";
        queue
            .query_row(says, [id], |row| {
                let (input, touches): (String, String) = (row.get(2)?, row.get(3)?);
                let read = (serde_json::from_str(&input), serde_json::from_str(&touches));
                let (input, touches) = (read.0.unwrap(), read.1.unwrap());
                Ok((row.get(0)?, row.get(1)?, input, touches, row.get(4)?))
            })
            .unwrap()
    };
    let made_by = |number: &Id, key: &String| {
        let says = "SELECT 1 FROM numbers WHERE temporary = ?1 AND key = ?2";
        let mut made = queue.prepare(says).unwrap();
        made.exists(rusqlite::params![number, key]).unwrap()
    };
    // A record is known by its real number to one change and by its temporary one to another.
    let real = |touch: &Vec<Value>| {
        let mut touch = Value::Array(touch.clone());
        let mut numbers = BTreeMap::new();
        for number in temporary(&touch) {
            let says = "SELECT real FROM numbers WHERE temporary = ?1";
            let real: Option<Id> = queue.query_row(says, [number], |row| row.get(0)).unwrap();
            numbers.extend(real.map(|real| (number, real)));
        }
        with_the_numbers(&mut touch, &numbers);
        let touch = touch.as_array().unwrap().clone();
        (named(&touch), touch.last() == Some(&json!("replaces")))
    };
    let (_, _, input, touches, waits_for) = row(id);
    let (uses, touches): (_, Vec<_>) = (temporary(&input), touches.iter().map(real).collect());
    let waits_for: Vec<i64> = serde_json::from_str(&waits_for).unwrap();
    let made_it = |other: &i64| uses.iter().any(|number| made_by(number, &row(*other).0));
    let is_about_it = waits_for.iter().any(made_it);
    let needs = |other: &i64| {
        let (key, state, _, others, _) = row(*other);
        let others: Vec<_> = others.iter().map(real).collect();
        let is_one = |one: &(String, bool)| {
            let mut same = others.iter().filter(|other| other.0 == one.0);
            same.any(|other| other.1 || one.1)
        };
        let is_needed = uses.iter().any(|number| made_by(number, &key));
        ["conflict", "dropped"].contains(&&*state) && (is_needed || touches.iter().any(is_one))
    };
    let mut nothing = waits_for;
    nothing.retain(|other| !needs(other));
    (nothing, is_about_it)
}

/// The temporary numbers in a value.
fn temporary(value: &Value) -> Vec<Id> {
    match value {
        Value::Number(number) => {
            let number = number.as_i64().filter(|number| *number > REAL_NUMBERS_END);
            number.into_iter().collect()
        }
        Value::Array(all) => all.iter().flat_map(temporary).collect(),
        Value::Object(fields) => fields.values().flat_map(temporary).collect(),
        _ => Vec::new(),
    }
}

impl Ended {
    /// The rows of a machine that ended since somebody looked, without their change being made. `file` is the
    /// budget that they were compared with.
    pub fn new_ones(
        from: &Path,
        file: &str,
        who: usize,
        known: &mut BTreeSet<End>,
        fronts: &BTreeMap<String, Front>,
    ) -> Vec<Self> {
        let ended = "state = 'conflict' OR (state = 'saved' AND version IS NULL)";
        Self::rows(from, file, who, ended, |one| known.insert(one), fronts)
    }

    /// The rows that wait, each as if it had nothing to do in the budget in `file`.
    pub fn waiting(
        from: &Path,
        file: &str,
        who: usize,
        is_it: impl FnMut(End) -> bool,
    ) -> Vec<Self> {
        Self::rows(
            from,
            file,
            who,
            "state IN ('queued', 'sent')",
            is_it,
            &BTreeMap::new(),
        )
    }

    fn rows(
        from: &Path,
        file: &str,
        who: usize,
        which: &str,
        mut is_it: impl FnMut(End) -> bool,
        fronts: &BTreeMap<String, Front>,
    ) -> Vec<Self> {
        let sql = open_reader(&from.join("queue.db")).unwrap();
        let own = "SELECT key FROM queue WHERE state IN ('sent', 'saved')";
        let mut own = sql.prepare(own).unwrap();
        let own = own.query_map([], |row| row.get(0)).unwrap();
        let own: BTreeSet<String> = own.map(Result::unwrap).collect();
        let says = "SELECT id, key, why, based_on, made_on, input, touches, made_at, problem FROM queue WHERE";
        let mut rows = sql.prepare(&format!("{says} {which}")).unwrap();
        let rows = rows.query_map([], |row| {
            let (why, input): (Option<String>, Option<String>) = (row.get(2)?, row.get(5)?);
            let (based_on, touches): (i64, String) = (row.get(3)?, row.get(6)?);
            let why = Why::of(why.as_deref());
            let (waits_for_nothing, is_about_what_waits) = match why {
                Why::Waits => waits_for_nothing(&sql, row.get(0)?),
                _ => (Vec::new(), false),
            };
            let input = input.map(|text| serde_json::from_str(&text).unwrap());
            let refused: Option<String> = row.get(8)?;
            let refused: Option<Problem> = refused.map(|text| serde_json::from_str(&text).unwrap());
            let mut touches: Vec<Vec<Value>> = serde_json::from_str(&touches).unwrap();
            touches.retain(|one| one.last() == Some(&json!("replaces")));
            let (id, key): (i64, String) = (row.get(0)?, row.get(1)?);
            let front = fronts.get(&key).cloned().unwrap_or_default();
            Ok((
                id,
                Self {
                    input: input.unwrap_or_else(|| front.exact.clone()),
                    front,
                    key,
                    who,
                    why,
                    is_made_up: refused
                        .as_ref()
                        .is_some_and(|problem| problem.message.contains(MADE_UP)),
                    code: refused.map(|problem| problem.code),
                    based_on: u64::try_from(based_on).unwrap(),
                    made_on: row.get(4)?,
                    replaces: BTreeSet::new(),
                    own: own.clone(),
                    others: BTreeSet::new(),
                    made_at: row.get(7)?,
                    there: None,
                    is_at_another_version: false,
                    is_on_an_older_file: false,
                    numbers: BTreeMap::new(),
                    is_about_nothing: false,
                    waits_for_nothing,
                    is_about_what_waits,
                    budget: folder(),
                },
                touches,
            ))
        });
        let is_copy = Knows::read(&from.join("queue.db")).is_some_and(|knows| knows.is_copy());
        let mut new = Vec::new();
        for (id, one, touches) in rows.unwrap().map(Result::unwrap) {
            if is_it((one.key.clone(), id, one.why))
                && let Some(budget) = copied(&from.join(file))
            {
                let one = Self {
                    budget,
                    // Once it follows nobody, what it has is the budget, and nothing more comes.
                    is_on_an_older_file: is_copy && version_of(from) < one.based_on,
                    ..one
                };
                new.push(one.in_its_numbers(touches, &sql));
            }
        }
        new
    }

    /// The same in the numbers of the budget that it was compared with.
    fn in_its_numbers(mut self, touches: Vec<Vec<Value>>, queue: &Connection) -> Self {
        let budget = self.budget.path().join("kanz.db");
        self.numbers = numbers(&budget, queue);
        let mut uses = temporary(&self.input);
        uses.extend(touches.iter().flatten().flat_map(temporary));
        let new = "SELECT real FROM numbers WHERE temporary = ?1 AND since > ?2";
        let mut new = queue.prepare(new).unwrap();
        let based_on = i64::try_from(self.based_on).unwrap();
        self.others = uses
            .iter()
            .filter_map(|number| new.query_row([*number, based_on], |row| row.get(0)).ok())
            .collect();
        with_the_numbers(&mut self.input, &self.numbers);
        for touch in touches {
            let mut touch = Value::Array(touch);
            with_the_numbers(&mut touch, &self.numbers);
            self.replaces.insert(named(touch.as_array().unwrap()));
        }
        let (_, here) = has(&budget).unwrap_or_default();
        let is_made = "SELECT 1 FROM numbers n JOIN queue q ON q.key = n.key WHERE n.temporary = ?1
             AND (q.state IN ('queued', 'sent', 'conflict') OR q.version IS NOT NULL)";
        let is_made = |number: &Id| queue.prepare(is_made).unwrap().exists([number]).unwrap();
        let mut left = temporary(&self.input);
        left.retain(|number| !here.made.contains_key(number));
        self.is_about_nothing = !left.iter().all(is_made);
        self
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
        // A copy says both of every change (R19, R26).
        let (based_on, made_at) = (body["based_on"].as_u64(), body["made_at"].as_i64());
        let (based_on, made_at) = (based_on.unwrap(), made_at.unwrap());
        if version_of(from) != before {
            holds_nothing("a main server had another version by the time that it was looked at");
            return None;
        }
        let budget = copied(&from.join("kanz.db"))?;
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
            code: Some(code),
            is_made_up: false,
            based_on,
            made_on: body["made_on"].as_str().unwrap_or_default().to_owned(),
            input: body.clone(),
            replaces: BTreeSet::new(),
            front: Front::default(),
            own: BTreeSet::new(),
            others: BTreeSet::new(),
            made_at,
            there: Some(today),
            is_at_another_version: before != based_on,
            is_on_an_older_file: false,
            numbers: BTreeMap::new(),
            is_about_nothing: false,
            waits_for_nothing: Vec::new(),
            is_about_what_waits: false,
            budget,
        })
    }

    /// What somebody was told at once of the budget that is shown: that there is nothing to do, or why it cannot
    /// be done. Nothing when that budget cannot be read.
    pub fn at_once(from: &Path, who: usize, now: Now, asked: &Asked, code: Code) -> Option<Self> {
        let budget = folder();
        let to = budget.path().join("kanz.db");
        kanz_store::copy_file(&from.join(shown_by(from).0), &to).ok()?;
        let queue = open_reader(&from.join("queue.db")).ok()?;
        Some(Self {
            key: asked.full.clone(),
            who,
            why: match code {
                Code::NothingToDo => Why::NothingToDo,
                _ => Why::Refused,
            },
            code: Some(code),
            is_made_up: false,
            based_on: 0,
            made_on: now.today.to_string(),
            input: Value::Null,
            replaces: BTreeSet::new(),
            front: Front::default(),
            own: BTreeSet::new(),
            others: BTreeSet::new(),
            made_at: now.at,
            there: None,
            is_at_another_version: false,
            is_on_an_older_file: false,
            numbers: numbers(&to, &queue),
            is_about_nothing: false,
            waits_for_nothing: Vec::new(),
            is_about_what_waits: false,
            budget,
        })
    }

    /// Whether it was made on a day that has not come yet at the main server, or before the budget began. Two
    /// days apart are no wonder.
    fn is_of_a_wrong_day(&self) -> bool {
        self.there
            .is_some_and(|there| self.is_of_a_wrong_day_at(there))
    }

    /// The same for a machine that has this day.
    pub fn is_of_a_wrong_day_at(&self, there: Date) -> bool {
        let Ok(made_on) = self.made_on.parse::<Date>() else {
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
        // The day it was where it was made, which can be of another month.
        if let Ok(day) = self.made_on.parse() {
            clock.set(day, 12, 0);
        }
        let path = self.budget.path().join("kanz.db");
        let commands = Commands::open(&path, clock, Limits::default()).unwrap();
        // The exact input is gone when nothing was left to do.
        let mut input = match self.input.is_null() {
            true => asked.input.clone(),
            false => self.input.clone(),
        };
        with_the_numbers(&mut input, &self.numbers);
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

    /// The budget says no as well. It may do so for another reason, and then the first one is not held.
    fn is_said_too(&self, code: Code) {
        let said = match self.why {
            Why::NothingToDo => Some(Code::NothingToDo),
            _ => self.code,
        };
        if said != Some(code) {
            let said = said.map_or("nothing".to_owned(), |said| format!("{said:?}"));
            holds_nothing(format!("it was {said}, and the budget says {code:?}"));
        }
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
        if self.is_on_an_older_file {
            return Some(format!(
                "was made on version {}, and ended with {:?} on a file that is older",
                self.based_on, self.why
            ));
        }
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
                let log = what_can_be_read(&path);
                let has = match instead(asked, &self.numbers, &log, &sql, month) {
                    Some(has) => has?,
                    // It is not known here, so the budget is asked once more.
                    None => match self.would(asked) {
                        Ok(done) => done["did"].to_string(),
                        Err(problem) => {
                            self.is_said_too(problem.code);
                            return None;
                        }
                    },
                };
                Some(format!("had something to do: {has}"))
            }
            Why::Changed => {
                let log = log_of(&path).unwrap();
                // What the budget does by itself is in nobody's way, and neither is what was in front of whoever
                // made it, or kept it last (R25). Those who made what only an `offline.db` has had that too.
                let is_new_to_them = |one: &&Logged| {
                    let is_there = one.version < Numbers::TEMPORARY.version;
                    is_there && !one.change.automatic && !self.front.still_has(one.key.as_deref())
                };
                // What was done to something before an earlier change of this machine replaced it, that change
                // was put over. They had it in front of them, so they knew.
                let is_covered = |one: &Logged, name: &String| {
                    log.iter().any(|own| {
                        let is_own = own.key.as_ref().is_some_and(|key| self.own.contains(key));
                        let is_known = is_own && self.front.still_has(own.key.as_deref());
                        own.version > one.version && is_known && replaced_by(own).contains(name)
                    })
                };
                // R28: they had seen nothing of what is about a category that only counts as theirs.
                let is_later = |one: &Logged, row: &LoggedRow| {
                    let about = |id: &Id| {
                        let sides = row.before.iter().chain(&row.after);
                        let mut sides = sides.map(|side| serde_json::from_str(side.get()).unwrap());
                        let is_one = matches!(row.entity, Entity::Group | Entity::Category);
                        let is_it = is_one && record(row).1 == *id;
                        is_it || sides.any(|side: Value| is_about(&side, *id))
                    };
                    one.version > self.based_on || self.others.iter().any(about)
                };
                let mut rows = (log.iter().filter(is_new_to_them))
                    .flat_map(|one| one.rows.iter().map(move |row| (one, row)))
                    .filter(|(one, row)| is_later(one, row));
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
                // An undo takes with it what was done later to what it takes back, whatever that was (R24).
                let takes_all = self.input["choice"] == json!("undo_later");
                let all: Vec<_> = self.replaces.union(&now).collect();
                let goes_with_it = |row: &LoggedRow| {
                    let is_there = |id: Id| {
                        let of = |word| all.contains(&&format!("{} {id}", json!(word)));
                        of(Entity::Group) || of(Entity::Category) || of(Entity::Account)
                    };
                    let sides = row.before.iter().chain(&row.after);
                    let sides = sides.map(|side| serde_json::from_str(side.get()).unwrap());
                    let mut about = sides.flat_map(|side: Value| {
                        ["group", "category", "account"].map(|field| side[field].as_i64())
                    });
                    takes_all && about.any(|id| id.is_some_and(is_there))
                };
                let is_it = |(one, row): (&Logged, &LoggedRow)| {
                    let name = name_of(row);
                    // The change that covers it may have done more by then than its maker had seen (R24).
                    let is_known = self.replaces.contains(&name) && is_covered(one, &name);
                    let is_its = self.replaces.contains(&name) || now.contains(&name);
                    (is_its && !is_known) || is_in_it(row) || goes_with_it(row)
                };
                let is_true = rows.any(is_it);
                (!is_true).then(|| {
                    format!(
                        "was set aside as changed, and since version {} nobody did anything to {:?} or {now:?} \
                         that was not in front of whoever made it",
                        self.based_on, self.replaces
                    )
                })
            }
            Why::Refused if self.is_made_up => {
                holds_nothing("the network refused a change in the place of its main server");
                None
            }
            Why::Refused if self.is_of_a_wrong_day() => {
                holds_nothing("a change of a wrong day was refused");
                None
            }
            Why::Refused => match self.would(asked) {
                Ok(done) => Some(format!("was refused, and could be done: {}", done["did"])),
                Err(problem) => {
                    self.is_said_too(problem.code);
                    None
                }
            },
            Why::Waits if self.waits_for_nothing.is_empty() => None,
            Why::Waits => Some(format!(
                "waits for {:?}, and does not need them",
                self.waits_for_nothing
            )),
            // That was looked at when the history was replaced.
            Why::OnlyHere => None,
            Why::Unreadable if self.is_about_nothing => None,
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
pub fn named(touch: &[Value]) -> String {
    match touch {
        [entity, category, month, _] => format!("{entity} {category} {month}"),
        [entity, record, ..] => format!("{entity} {record}"),
        _ => String::new(),
    }
}

/// The same for a row of the log.
fn name_of(row: &LoggedRow) -> String {
    name_of_record(&record(row))
}

pub fn name_of_record((entity, id, assigned): &(Entity, Id, String)) -> String {
    let word = json!(entity);
    match entity {
        Entity::Assignment => format!("{word} {assigned}"),
        _ => format!("{word} {id}"),
    }
}
