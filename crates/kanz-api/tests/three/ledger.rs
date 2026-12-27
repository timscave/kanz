//! What each person asked for and what they were told, and whether the budget has it at the end.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use kanz_core::{Change, Counts, Date, Entity, Id, fold};
use kanz_ops::Code;
use kanz_store::{ApplicationKind, Logged, LoggedRow, REAL_NUMBERS_END};
use serde_json::Value;

use crate::judge::{Why, name_of_record};
use crate::machine::{Answer, Knows, Row, Says};
use crate::net::NAMES;
use crate::settles::{self, Front};
use crate::unknown::holds_nothing;

/// Something that may never be so. Its name stands in "Tests" of `docs/architecture/sync.md`.
#[derive(Clone, Debug)]
pub struct Failure {
    pub rule: &'static str,
    pub what: String,
}

impl Failure {
    pub fn of(rule: &'static str, what: impl Into<String>) -> Self {
        let what = what.into();
        Self { rule, what }
    }
}

/// What the caller of a write was told.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Saved,
    Queued,
    /// The budget was already as the change would leave it.
    NothingToDo,
    /// It is in the list of conflicts, or was left out of it, and can still be made.
    Aside,
    Refused(Code, String),
    /// Nobody was told anything: the machine was killed, or whoever asked gave up.
    Nothing,
}

impl Told {
    /// Whether it says what became of the change. A machine that cannot answer just now says nothing of
    /// a change that was asked for before.
    fn says_it(&self) -> bool {
        let of_the_machine = |code: &Code| {
            matches!(
                code,
                Code::Internal | Code::DiskFull | Code::NoBudget | Code::Busy | Code::Replaced
            )
        };
        match self {
            Self::Refused(code, _) => !of_the_machine(code),
            // What becomes of it is up to a person.
            Self::Aside => false,
            Self::Saved | Self::Queued | Self::NothingToDo | Self::Nothing => true,
        }
    }

    pub fn by(answer: Option<&Answer>) -> Self {
        let Some(answer) = answer else {
            return Self::Nothing;
        };
        if answer.status == 200 {
            return match answer.body["queued"] == true {
                true => Self::Queued,
                false => Self::Saved,
            };
        }
        // R13: every sentence for a retry of such a one names it.
        let next = answer.body["next"].as_str().unwrap_or_default();
        if next.contains(" the number ") {
            return Self::Aside;
        }
        let code = serde_json::from_value(answer.body["code"].clone());
        match code.unwrap_or(Code::Internal) {
            Code::NothingToDo => Self::NothingToDo,
            code => Self::Refused(code, answer.body["message"].to_string()),
        }
    }
}

/// What a person had in front of them.
#[derive(Clone, Debug)]
pub struct Look {
    pub version: u64,
    pub opened: String,
    /// The stamps of all versions up to that one. For an `offline.db`: up to the one that it was made from.
    pub stamps: Arc<[String]>,
    pub more: Arc<More>,
}

/// What only an `offline.db` has: the changes that waited, and what they made there.
#[derive(Clone, Debug, Default)]
pub struct More {
    /// The last version. Nothing before anything was made on it.
    pub version: Option<u64>,
    pub keys: BTreeSet<String>,
    /// What has each temporary number.
    pub made: BTreeMap<Id, Maker>,
    /// The rows of the queue as it was then, by their keys. A row that goes and its key that is used again are
    /// two.
    pub rows: BTreeMap<String, i64>,
    /// The keys of all changes of its main server, and what made each real number, with its version there.
    pub known: BTreeSet<String>,
    pub real: BTreeMap<(bool, Id), (u64, Maker)>,
    /// The keys of those that waited. One that had nothing to do is not in the file, and may still be made.
    pub waited: BTreeSet<String>,
}

/// The change that made something, by its key, what it is, and its place among those of its kind. A
/// change has no kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Maker {
    pub key: String,
    pub what: Option<Entity>,
    pub place: usize,
}

impl More {
    /// One more change that is not of the `offline.db` alone. Another history gives its numbers to other things.
    pub fn knows(&mut self, one: &Logged) {
        let Some(key) = &one.key else { return };
        self.known.insert(key.clone());
        for (what, place, number) in made_by(one) {
            let key = key.clone();
            let maker = (one.version, Maker { key, what, place });
            self.real.entry((what.is_none(), number)).or_insert(maker);
        }
    }

    /// One more change of the file. What the budget did by itself has no key, and nothing can be sent that is
    /// about it (R33).
    pub fn adds(&mut self, one: &Logged) {
        self.version = Some(one.version);
        let Some(key) = &one.key else { return };
        self.keys.insert(key.clone());
        for (what, place, number) in made_by(one) {
            let key = key.clone();
            self.made.insert(number, Maker { key, what, place });
        }
    }
}

/// What a write made: the change itself, and its records, each with its place among those of its kind.
fn made_by(one: &Logged) -> Vec<(Option<Entity>, usize, Id)> {
    let changes: Vec<_> = one.rows.iter().map(|row| row.change().unwrap()).collect();
    let records = kanz_core::made(&changes).into_iter();
    let mut all: Vec<_> = (records.map(|(entity, place, id)| (Some(entity), place, id))).collect();
    if one.kind == ApplicationKind::Do {
        all.push((None, 0, one.change.id));
    }
    all
}

impl Look {
    /// The version of the main server that it was made from.
    fn from(&self) -> u64 {
        self.stamps.len() as u64
    }

    /// How many versions of a log they had seen.
    fn has_seen(&self, log: &[Logged]) -> u64 {
        let both = self.stamps.iter().zip(log);
        both.take_while(|(stamp, one)| **stamp == one.stamp).count() as u64
    }
}

/// One time that a change was asked for.
#[derive(Clone, Debug)]
pub struct Sent {
    pub at: u32,
    /// How long the run had gone on by then. The way to another machine and back takes some of that time.
    pub since: Duration,
    /// Which budget the machine had then, and which history.
    pub budget: Option<String>,
    pub history: String,
    /// The history that it came to, whatever the answer is of.
    pub came_to: String,
    /// How often the machine knew that budget to be replaced.
    pub replaced: i64,
    /// Whether the budget on that machine had the change by then.
    pub had_it: bool,
    pub is_copy: bool,
    /// The budget file that was shown, its last version, and which file of that name it was.
    pub shown: (&'static str, u64, u64),
    /// Whether it was a main server that another one had taken the place of.
    pub was_replaced: bool,
    /// The day it was there, up to the one when it was answered, and the time in seconds since 1970.
    pub day: Date,
    pub until: Option<Date>,
    pub now: i64,
    /// What was told, and when.
    pub told: Option<(u32, Told)>,
    /// The whole answer.
    pub answer: Option<Value>,
    /// Whether no row had the key when it was heard, so that only a log could know the change.
    pub is_of_the_log: bool,
    /// Whether the machine followed nobody any more when it answered, and had no row with the key. It may have
    /// been a copy when it was asked, and left before the change had its turn.
    pub is_made_alone: bool,
}

impl Sent {
    fn is_said(&self, what: &Told) -> bool {
        self.told.as_ref().is_some_and(|(_, told)| told == what)
    }

    /// The queue alone has the note of what was looked up here. The rest of the answer is in the log too.
    fn says_the_same_as(&self, first: &Self) -> bool {
        let without = |one: &Self| {
            let mut answer = one.answer.clone();
            if let Some(notes) = answer
                .as_mut()
                .and_then(|all| all.pointer_mut("/effect/notes"))
            {
                *notes = Value::Null;
            }
            answer
        };
        self.answer == first.answer || self.is_of_the_log && without(self) == without(first)
    }
}

/// How many days are between two.
pub fn days(one: Date, other: Date) -> i32 {
    (one.days_since_epoch() - other.days_since_epoch()).abs()
}

/// A change that somebody asked for.
pub struct Asked {
    /// Its key, as the one who asked gave it.
    pub key: String,
    /// The same with the name of the machine, as it is in every file.
    pub full: String,
    pub who: usize,
    pub machine: String,
    pub name: &'static str,
    pub method: axum::http::Method,
    pub path: String,
    pub body: Value,
    /// All that was asked, also what stands in the path.
    pub input: Value,
    /// The records and the changes it was made for.
    pub means: Vec<Means>,
    /// What was on the screen when it was made.
    pub screen: Look,
    /// What it says that its maker had in front of them, which can be older. Else the same.
    pub look: Look,
    /// Whether it says so at all.
    pub says_it: bool,
    pub sent: Vec<Sent>,
}

/// A number in an input, and where it stands there.
#[derive(Clone, Debug)]
pub struct Means {
    place: String,
    number: Id,
    is_change: bool,
}

/// The numbers of records and changes in an input.
pub fn named(input: &Value) -> Vec<Means> {
    fn look(value: &Value, place: String, is_one: Option<bool>, all: &mut Vec<Means>) {
        match value {
            Value::Object(fields) => {
                for (name, value) in fields {
                    let is_one = match name.as_str() {
                        "change" => Some(true),
                        "transaction" | "transactions" | "account" | "loan" | "from" | "to"
                        | "category" | "categories" | "group" | "target" | "into" => Some(false),
                        _ => None,
                    };
                    look(value, format!("{place}/{name}"), is_one, all);
                }
            }
            Value::Array(values) => {
                for (at, value) in values.iter().enumerate() {
                    look(value, format!("{place}/{at}"), is_one, all);
                }
            }
            _ => {
                if let (Some(number), Some(is_change)) = (value.as_i64(), is_one) {
                    all.push(Means {
                        place,
                        number,
                        is_change,
                    });
                }
            }
        }
    }
    let mut all = Vec::new();
    look(input, String::new(), None, &mut all);
    all
}

/// A change that a budget had on some machine and has there no more.
#[derive(Clone, Debug)]
pub struct Gone {
    pub key: String,
    pub budget: String,
    pub who: usize,
    pub at: u32,
    /// Whether it still waited on a machine then.
    pub was_waiting: bool,
    /// Whether a backup took it away. Otherwise a person left it behind when they joined.
    pub is_restored: bool,
}

/// A change that a restored backup brought back to a machine that had lost it.
#[derive(Clone, Debug)]
pub struct Back {
    pub key: String,
    pub budget: String,
    pub who: usize,
    pub at: u32,
    /// How often the budget was replaced by then, this time too.
    pub replaced: i64,
}

/// A budget at the end.
pub struct Final<'a> {
    pub budget: String,
    /// Who has it.
    pub who: usize,
    pub log: &'a [Logged],
}

#[derive(Default)]
pub struct Ledger {
    pub asked: Vec<Asked>,
    pub gone: Vec<Gone>,
    pub back: Vec<Back>,
    /// The budgets and the keys of all that was ever gone from one, also when it came back.
    pub was_gone: BTreeSet<(String, String)>,
    /// The changes that were not made, and rightly.
    pub judged: BTreeSet<(String, Why)>,
    /// Who became a copy of a main server, and when.
    pub joined: Vec<(usize, u32)>,
    /// See [`crate::net::Net::heard_days`].
    pub heard_days: Vec<(usize, u32, Date)>,
    /// Which version each change was made on that went to a queue, by its key.
    pub made_on: BTreeMap<String, u64>,
    /// What was in front of whoever made each of those, and what a person chose about it.
    pub noted: settles::Record,
}

/// A record, as it is told apart from every other one.
type Record = (Entity, Id, String);

/// The changes of a machine that had nothing to do when they were sent, or kept: their keys, the version that was
/// so at, and what they would have replaced.
type KeptForNothing = [(String, u64, BTreeSet<String>)];

pub fn record(row: &LoggedRow) -> Record {
    let change = row.change().unwrap();
    // The category and the month of an assigned amount are not said by themselves.
    let which = match row.entity {
        Entity::Assignment => {
            let side = row.after.as_ref().or(row.before.as_ref()).unwrap();
            let side: Value = serde_json::from_str(side.get()).unwrap();
            format!("{} {}", side["category"], side["month"])
        }
        _ => String::new(),
    };
    (row.entity, change.id(), which)
}

/// The records that an application replaced (R23). An undo puts an assigned amount back by its
/// difference, and that replaces none. When its maker says what they saw, it is compared with all that
/// it touches.
pub fn replaced(one: &Logged, says_it: bool) -> BTreeSet<Record> {
    let input = input(one);
    let sets = one.change.operation == "assign"
        && (!input["amount"].is_null() || !input["like"].is_null());
    let of_an_undo = says_it && one.kind != ApplicationKind::Do;
    let is_replaced = |row: &&LoggedRow| match row.entity {
        Entity::Assignment => sets || of_an_undo,
        _ => row.before.is_some(),
    };
    one.rows.iter().filter(is_replaced).map(record).collect()
}

fn input(one: &Logged) -> Value {
    let input = one.input.as_ref();
    input.map_or(Value::Null, |input| {
        serde_json::from_str(input.get()).unwrap()
    })
}

/// All that one write did. An undo that takes the later changes with it is several applications, and
/// the last one has the key.
fn whole<'a>(log: &'a [Logged], made: &Logged) -> &'a [Logged] {
    let end = log.partition_point(|one| one.version <= made.version);
    let is_part = |one: &&Logged| one.key.is_none() && one.kind != ApplicationKind::Do;
    let more = log[..end - 1].iter().rev().take_while(is_part).count();
    &log[end - 1 - more..end]
}

/// The version that made each record and each change of a log.
pub struct Made<'a> {
    records: BTreeMap<Id, u64>,
    changes: BTreeMap<Id, u64>,
    by_key: BTreeMap<&'a str, &'a Logged>,
}

impl<'a> Made<'a> {
    pub fn of(log: &'a [Logged]) -> Self {
        let by_key = log
            .iter()
            .filter_map(|one| Some((one.key.as_deref()?, one)));
        let by_key = by_key.collect();
        let (mut records, mut changes) = (BTreeMap::new(), BTreeMap::new());
        for one in log {
            changes.entry(one.change.id).or_insert(one.version);
            for row in &one.rows {
                let has_a_number = matches!(
                    row.entity,
                    Entity::Account | Entity::Group | Entity::Category | Entity::Transaction
                );
                if has_a_number {
                    let (_, id, _) = record(row);
                    records.entry(id).or_insert(one.version);
                }
            }
        }
        Self {
            records,
            changes,
            by_key,
        }
    }

    /// The number that something has here which had another one on an `offline.db`. The table in `queue.db`
    /// says so too, and nobody has to believe it.
    pub fn number_of(&self, maker: &Maker) -> Option<Id> {
        let one = self.by_key.get(&*maker.key)?;
        let all = made_by(one).into_iter();
        let mut all = all.filter(|(what, place, _)| (*what, *place) == (maker.what, maker.place));
        all.next().map(|(_, _, id)| id)
    }
}

impl Ledger {
    pub fn is_gone(&mut self, all: impl IntoIterator<Item = Gone>) {
        for one in all {
            self.was_gone.insert((one.budget.clone(), one.key.clone()));
            self.gone.push(one);
        }
    }

    /// Holds what everyone was told against a budget in the end.
    pub fn holds(&self, end: &Final<'_>, machines: &[Option<Knows>]) -> Result<(), Failure> {
        let made = Made::of(end.log);
        self.are_in_their_order(&made, end)?;
        for asked in &self.asked {
            self.is_once(asked, end)?;
            let machine = machines[asked.who].as_ref();
            let machine = machine.filter(|machine| machine.name == asked.machine);
            let row = machine.and_then(|machine| machine.queue.get(&asked.full));
            let queue = machine.iter().flat_map(|machine| &machine.queue);
            let kept = queue.filter(|(_, row)| row.had_nothing_to_do());
            let kept = kept.map(|(key, row)| (key.clone(), row.based_on, row.replaces.clone()));
            let kept_for_nothing: Vec<_> = kept.collect();
            let one = made.by_key.get(&*asked.full).copied();
            self.is_as_told(asked, one, row, end)?;
            self.is_told_the_same(asked, end)?;
            asked.is_made_by_no_other()?;
            if let Some(one) = one {
                asked.keeps_its_day(one, &self.heard_days, end.log)?;
                asked.is_of_its_history(self.noted.fronts.get(&asked.full), end)?;
                let which = (end.budget.clone(), asked.full.clone());
                let was_gone = self.was_gone.contains(&which);
                let counts_as = |maker: &Maker| self.counts_as(maker, end.log);
                asked.means_the_same(one, &made, machine, was_gone, &counts_as, end)?;
                let front = self.noted.fronts.get(&asked.full);
                // One that another machine sent is `dropped`.
                let is_own = |key: &str| {
                    let row = machine.and_then(|machine| machine.queue.get(key));
                    row.is_some_and(|row| row.state == "saved")
                };
                let made_on = self.made_on.get(&asked.full).copied();
                asked.is_noted(made_on, front, self.noted.chosen.contains(&asked.full))?;
                let is_gone = |one: &Gone| one.key == asked.full && one.who == asked.who;
                if front.is_some_and(|front| front.is_kept && front.has_seen(end.log) == 0) {
                    holds_nothing(
                        "what was seen, since a person kept the same change in another budget",
                    );
                    continue;
                }
                let went = machine.is_none() || self.gone.iter().any(is_gone);
                let kept = &kept_for_nothing;
                let own = (&is_own as &dyn Fn(&str) -> bool, &kept[..]);
                let was_chosen = self.noted.chosen.contains(&asked.full);
                asked.replaced_nothing_unseen(one, (row, went), front, own, was_chosen, end)?;
                asked.took_nothing_unseen_back(one, front, end)?;
                asked.left_nothing_out(one, made_on, &made, front, end)?;
            }
        }
        Ok(())
    }

    /// How many changes of a log were asked for by somebody who had a temporary number in front of them.
    pub fn of_temporary_numbers(&self, log: &[Logged]) -> usize {
        let is_in = |asked: &&Asked| log.iter().any(|one| one.key.as_ref() == Some(&asked.full));
        let is_of_one = |asked: &&Asked| {
            let mut means = asked.means.iter();
            means.any(|means| means.number > REAL_NUMBERS_END)
        };
        self.asked.iter().filter(is_of_one).filter(is_in).count()
    }

    fn is_once(&self, asked: &Asked, end: &Final<'_>) -> Result<(), Failure> {
        let is_it = |one: &&Logged| {
            one.kind == ApplicationKind::Do && one.change.reason.as_ref() == Some(&asked.key)
        };
        match end.log.iter().filter(is_it).count() {
            0 | 1 => Ok(()),
            times => {
                let what = format!("{asked} is in History {times} times");
                Err(Failure::of("once", what))
            }
        }
    }

    /// R13: a retry gets the first answer. When a budget lost the change in between, it is a new one.
    fn is_told_the_same(&self, asked: &Asked, end: &Final<'_>) -> Result<(), Failure> {
        let which = (end.budget.clone(), asked.full.clone());
        let is_saved = |one: &&Sent| {
            let is_here = one.budget.as_ref() == Some(&end.budget);
            is_here && matches!(one.told, Some((_, Told::Saved)))
        };
        let mut answers = asked.sent.iter().filter(is_saved);
        let first = answers.next();
        let other = first.and_then(|first| answers.find(|one| !one.says_the_same_as(first)));
        if let Some(other) = other {
            if self.was_gone.contains(&which) {
                holds_nothing("a retry got another answer, and its budget had lost the change");
                return Ok(());
            }
            let first = first.map(|first| &first.answer);
            let what = format!("{asked} got {first:?} and then {:?}", other.answer);
            return Err(Failure::of("a retry gets the first answer", what));
        }
        Ok(())
    }

    fn is_as_told(
        &self,
        asked: &Asked,
        made: Option<&Logged>,
        row: Option<&Row>,
        end: &Final<'_>,
    ) -> Result<(), Failure> {
        let is_here = |one: &&Sent| one.budget.as_ref() == Some(&end.budget);
        let sent: Vec<_> = asked.sent.iter().filter(is_here).collect();
        let of_it = |one: &&Gone| one.key == asked.full && one.budget == end.budget;
        let gone: Vec<_> = self.gone.iter().filter(of_it).collect();
        let last_gone = gone.iter().map(|one| one.at).max();
        // In the order that they were heard.
        let told = |one: &&Sent| one.told.clone().map(|(at, told)| (at, told, one.replaced));
        let mut told: Vec<_> = sent.iter().filter_map(told).collect();
        told.sort_by_key(|(at, ..)| *at);
        if made.is_some() {
            if row.is_some_and(Row::is_left_out) {
                let what = format!("{asked} was left out by a person, and was made");
                return Err(Failure::of("what is left out is not made", what));
            }
            if sent.is_empty() {
                let what = format!("{asked} was made in a budget that it was not asked for");
                return Err(Failure::of("a change is of one budget", what));
            }
            let last = told.iter().rfind(|(_, told, _)| told.says_it());
            // A backup can bring a change back that was refused after another backup took it away. A
            // copy that has not heard of that backup yet says what it knows.
            let came_back = |after: u32, replaced: i64| {
                self.back.iter().any(|one| {
                    let is_it = one.key == asked.full && one.budget == end.budget;
                    let is_news = one.at > after || one.replaced > replaced;
                    is_it && one.who == end.who && is_news
                })
            };
            let was_refused = matches!(last, Some((at, Told::Refused(..) | Told::NothingToDo, replaced))
                if !came_back(*at, *replaced));
            // Nobody ever said more than that it cannot be done now.
            let is_never = |(_, told, _): &(u32, Told, i64)| *told != Told::Aside;
            // #250: the budget cannot be opened, and that is all that is said of a change that left with the budget
            // before, or that is asked for again. Whoever asks first is told that it is queued.
            let is_of_the_file = |(_, told, _): &(u32, Told, i64)| matches!(told, Told::Refused(Code::Internal, why) if why.contains("the budget file: "));
            let has_left = gone.iter().any(|one| !one.is_restored);
            let is_known = has_left || told.len() < sent.len();
            // A person kept it since, on a machine that still had it.
            let was_chosen = self.noted.chosen.contains(&asked.full);
            if was_chosen {
                return Ok(());
            }
            if last.is_none() && is_known && !told.is_empty() && told.iter().all(is_of_the_file) {
                holds_nothing("#250: a change that is made, while its budget cannot be opened");
            } else if was_refused || (last.is_none() && told.iter().any(is_never)) {
                let what = format!("{asked} was made");
                return Err(Failure::of("refused is not made", what));
            }
            let is_taken = |one: &&&Gone| one.is_restored && one.who == end.who;
            if let Some(taken) = gone.iter().filter(is_taken).max_by_key(|one| one.at) {
                // The machine got the history of another one since, which had the change all the time.
                let has_joined = |(who, at): &(usize, u32)| *who == end.who && *at > taken.at;
                if self.joined.iter().any(has_joined) {
                    holds_nothing(
                        "what a backup took away, since the machine joined another one after it",
                    );
                    return Ok(());
                }
                let was_asked_again = sent.iter().any(|one| one.at > taken.at);
                if !was_asked_again && !taken.was_waiting {
                    let what = format!("{asked} was taken away by a backup, and is there again");
                    return Err(Failure::of("a restored backup stays", what));
                }
            }
            return Ok(());
        }
        // What was asked for before may be answered after, by a copy that had it from the log. And one
        // that has not joined again has its old budget still, with the first answer in it (R13).
        let is_before = |other: &&&Sent| last_gone.is_some_and(|gone| other.at <= gone);
        let is_the_first = |one: &Sent| {
            let mut before = sent.iter().filter(is_before);
            one.answer.is_some() && before.any(|other| other.answer == one.answer)
        };
        let after = |one: &&&Sent| {
            let is_new = !one.had_it && !is_the_first(one);
            last_gone.is_none_or(|gone| one.at > gone && is_new)
        };
        let was_told = |what: &Told| {
            let told = |one: &&Sent| one.told.as_ref().is_some_and(|(_, told)| told == what);
            sent.iter().filter(after).any(told)
        };
        if was_told(&Told::Saved) {
            let what = format!("{asked} is not there");
            return Err(Failure::of("saved is there", what));
        }
        if was_told(&Told::Queued) {
            let which = (end.budget.clone(), asked.full.clone());
            let is_so = match row.map(Row::says) {
                Some(Says::NotMade(why)) => self.judged.contains(&(asked.full.clone(), why)),
                Some(Says::LeftOut) => self.noted.left_out.contains(&asked.full),
                Some(Says::WasThere) => self.was_gone.contains(&which),
                Some(Says::Waits) | None => false,
            };
            if !is_so {
                let what = format!("{asked} is nowhere, and nothing says why. Its row: {row:?}");
                return Err(Failure::of("queued is not lost", what));
            }
        }
        Ok(())
    }
}

impl Ledger {
    /// R16: what waits on a machine is sent in its order. What was set aside in between comes back at the end of
    /// it, and what a budget lost may be asked for again.
    fn are_in_their_order(&self, made: &Made<'_>, end: &Final<'_>) -> Result<(), Failure> {
        let mut last = BTreeMap::<&str, (&str, u64)>::new();
        for key in &self.noted.order {
            let was_gone = (self.was_gone).contains(&(end.budget.clone(), key.clone()));
            let Some(one) = made.by_key.get(&**key) else {
                continue;
            };
            if was_gone || self.noted.was_aside.contains(key) {
                continue;
            }
            let machine = key.split('/').next().unwrap();
            let before = last.insert(machine, (key, one.version));
            if let Some((before, version)) = before.filter(|(_, version)| *version > one.version) {
                let what = format!(
                    "{before} was asked for before {key}, and is version {version} after {}",
                    one.version
                );
                return Err(Failure::of("they are sent in their order", what));
            }
        }
        Ok(())
    }

    /// The groups or categories that a new one can count as, which nobody made because somebody else had given
    /// that name already (R28).
    fn counts_as(&self, maker: &Maker, log: &[Logged]) -> BTreeSet<Id> {
        let asked = self.asked.iter().find(|asked| asked.full == maker.key);
        let named = asked.filter(|asked| asked.name == "manage_setup");
        let named = named.and_then(|asked| asked.input["name"].as_str());
        let (Some(name), Some(what)) = (named.map(fold), maker.what) else {
            return BTreeSet::new();
        };
        let rows = log.iter().flat_map(|one| &one.rows);
        rows.filter(|row| row.entity == what)
            .filter_map(|row| match row.change().unwrap() {
                Change::Group(delta) => delta.after.map(|one| (one.id, one.name)),
                Change::Category(delta) => delta.after.map(|one| (one.id, one.name)),
                _ => None,
            })
            .filter(|(_, has)| fold(has) == name)
            .map(|(id, _)| id)
            .collect()
    }
}

impl std::fmt::Display for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let told = self.sent.iter().map(|one| one.told.as_ref());
        let told: Vec<_> = told.map(|told| told.map(|(_, told)| told)).collect();
        write!(
            f,
            "{} of {} ({}, {}), told {told:?},",
            self.key, NAMES[self.who], self.name, self.body
        )
    }
}

impl Asked {
    /// The number that stood somewhere in what was asked.
    pub fn number_in(&self, place: &str) -> Option<Id> {
        let one = self.means.iter().find(|one| one.place == place);
        one.map(|one| one.number)
    }

    /// The number that this one has by now in the history of a budget. The number that somebody wrote may be of a
    /// history that was replaced, and be another one's since (R44). It is found by the change that made it, which
    /// the test knows, and not by what `queue.db` says: that is what is looked at. Nothing when it is not there.
    pub fn number_now(&self, place: &str, log: &[Logged]) -> Option<Id> {
        let means = self.means.iter().find(|one| one.place == place)?;
        let which = (means.is_change, means.number);
        match self.screen.more.real.get(&which) {
            Some((version, maker)) if *version > self.screen.has_seen(log) => {
                Made::of(log).number_of(maker)
            }
            _ => Some(means.number),
        }
    }

    /// R41: a main server that was told of a higher count makes no change any more.
    fn is_made_by_no_other(&self) -> Result<(), Failure> {
        let is_it = |one: &&Sent| one.was_replaced && !one.had_it && one.is_said(&Told::Saved);
        if self.sent.iter().any(|one| is_it(&one)) {
            let what = format!("{self} was saved by a main server that was replaced");
            return Err(Failure::of("one that was replaced makes nothing", what));
        }
        Ok(())
    }

    /// R19: a change keeps the day it was made on. One that would be wrong at the main server gets the
    /// day of that one.
    fn keeps_its_day(
        &self,
        made: &Logged,
        heard: &[(usize, u32, Date)],
        log: &[Logged],
    ) -> Result<(), Failure> {
        let Some(made_on) = made.made_on else {
            holds_nothing("the budget does not say on which day a change was made");
            return Ok(());
        };
        // What the copy knew of the day there from when it was asked until it was sent.
        let last = log
            .iter()
            .take_while(|one| one.version < made.version)
            .last();
        let last = last.map_or(0, |last| last.at);
        let of_the_last = Date::from_days_since_epoch(i32::try_from(last / 86_400).unwrap());
        let of_the_last = of_the_last.unwrap();
        // The clock of the copy may have gone on while the change waited for its turn, and it has not made it before
        // the last version (R19).
        let is_far = |one: &Sent| {
            let heard = heard.iter().filter(|(who, ..)| *who == self.who);
            let first = heard.clone().rfind(|(_, at, _)| *at < one.at);
            let more = heard.filter(|(_, at, _)| *at > one.at);
            let mut all = first.into_iter().chain(more);
            let after_the_last = (last > one.now).then_some(of_the_last);
            let made_on = [Some(one.day), one.until, after_the_last];
            all.any(|(.., there)| made_on.iter().flatten().any(|day| days(*day, *there) > 2))
        };
        // A clock that is behind the last version is wrong, and the change is of the day of that one.
        let is_behind = |one: &Sent| last > one.now && days(made_on, of_the_last) <= 1;
        // The day may have changed while it was on its way, and a retry may be the one that was made.
        let may_be = |one: &Sent| {
            let until = one.until.unwrap_or(one.day).max(one.day);
            (one.day..=until).contains(&made_on)
        };
        let is_fine = |one: &Sent| is_far(one) || is_behind(one) || may_be(one);
        if self.sent.iter().any(is_fine) {
            return Ok(());
        }
        let on: Vec<_> = self.sent.iter().map(|one| one.day).collect();
        let what = format!("{self} was made on {on:?}, and the budget says on {made_on}");
        Err(Failure::of("a change keeps its day", what))
    }

    /// R49: a form of another history makes nothing, not even what only adds.
    ///
    /// One that went to a queue on that budget waits there, also when another history takes its place (R44).
    fn is_of_its_history(&self, front: Option<&Front>, end: &Final<'_>) -> Result<(), Failure> {
        let history = self.look.opened.split('-').next();
        let is_fine = |one: &Sent| Some(&*one.history) == history;
        let waited_there =
            front.is_some_and(|front| front.is_kept || front.stamps.starts_with(&self.look.stamps));
        if self.says_it && !self.sent.iter().any(is_fine) && !waited_there {
            let what = format!(
                "{self} was made in the budget of {}. Its maker had another one in front of them",
                NAMES[end.who]
            );
            return Err(Failure::of("a form is of one history", what));
        }
        Ok(())
    }

    /// The number in the end of what its maker saw under this one.
    fn real(&self, number: Id, made: &Made<'_>) -> Option<Id> {
        if number <= REAL_NUMBERS_END {
            return Some(number);
        }
        made.number_of(self.screen.more.made.get(&number)?)
    }

    /// Every record it was made for is the one that its maker had in front of them, whatever number
    /// that one has now.
    fn means_the_same(
        &self,
        one: &Logged,
        made: &Made<'_>,
        machine: Option<&Knows>,
        was_gone: bool,
        counts_as: &dyn Fn(&Maker) -> BTreeSet<Id>,
        end: &Final<'_>,
    ) -> Result<(), Failure> {
        // Who asks again without a word about what they saw takes the budget as it is (R53). When the first one
        // was taken, that is the one that was made.
        let is_first = self.sent[0].is_said(&Told::Saved) || self.sent[0].is_said(&Told::Queued);
        // It gets the answer of a retry that came to the budget its machine has now (R13).
        let has_moved = |one: &Sent| one.came_to != self.sent[0].came_to;
        let is_first = is_first && !self.sent.iter().any(has_moved);
        if !self.says_it && self.sent.len() > 1 && (!is_first || was_gone) {
            if !self.means.is_empty() {
                holds_nothing(
                    "a retry that says nothing of what its maker saw may be about another record",
                );
            }
            return Ok(());
        }
        let (input, seen) = (input(one), self.screen.has_seen(end.log));
        for means in &self.means {
            let Some(now) = input.pointer(&means.place).and_then(Value::as_i64) else {
                holds_nothing(format!(
                    "a change has no number any more in {}",
                    means.place
                ));
                continue;
            };
            if means.number > REAL_NUMBERS_END {
                let maker = self.screen.more.made.get(&means.number);
                // The key of a change that was refused can be used again, and what that one makes is something else.
                // A row that is not there says nothing: a queue is emptied when its machine joins again.
                let is_the_same_row = maker.zip(machine).is_none_or(|(maker, machine)| {
                    let then = self.screen.more.rows.get(&maker.key);
                    let now = machine.queue.get(&maker.key);
                    now.is_none_or(|now| then == Some(&now.id))
                });
                let is_it = self.real(means.number, made).filter(|_| is_the_same_row);
                let is_the_same_one = maker.is_some_and(|maker| counts_as(maker).contains(&now));
                if is_it != Some(now) && !(is_it.is_none() && is_the_same_one) {
                    let what = format!(
                        "{self} was made for {} in {}, which {maker:?} made. That one is {is_it:?}, and it was \
                         done to {now}",
                        means.number, means.place
                    );
                    return Err(Failure::of("it is the record that was meant", what));
                }
                continue;
            }
            // It was made after the last version that both histories have, so it has another number here (R44).
            let which = (means.is_change, means.number);
            if let Some((version, maker)) = self.screen.more.real.get(&which)
                && *version > seen
            {
                let is_it = made.number_of(maker);
                let is_the_same_one = counts_as(maker).contains(&now);
                if is_it != Some(now) && !(is_it.is_none() && is_the_same_one) {
                    let what = format!(
                        "{self} was made for {} in {}, which {maker:?} made in another history. That one is \
                         {is_it:?}, and it was done to {now}",
                        means.number, means.place
                    );
                    return Err(Failure::of("it is the record that was meant", what));
                }
                continue;
            }
            let all = match means.is_change {
                true => &made.changes,
                false => &made.records,
            };
            let made_at = all.get(&now).copied().unwrap_or(0);
            if now != means.number || made_at > seen {
                let what = format!(
                    "{self} was made for {} in {}, and was done to {now}, which version {made_at} \
                     made. They had seen version {seen}",
                    means.number, means.place
                );
                return Err(Failure::of("it is the record that was meant", what));
            }
        }
        Ok(())
    }

    /// Whether it was only ever asked for at a main server. That one makes it at once, and it is in no
    /// queue. The machine may be a copy when somebody asks again, and its budget has the change by then.
    fn was_in_no_queue(&self) -> bool {
        // Somebody gave up before a copy had it in its queue, and asked again once that was the main server.
        let is_alone = |one: &Sent| !one.is_copy || one.is_made_alone;
        let is_made_at_once =
            |one: &Sent| is_alone(one) && !one.had_it && one.is_said(&Told::Saved);
        let mut all = self.sent.iter();
        all.clone().any(is_made_at_once) || all.all(|one| !one.is_copy || one.had_it)
    }

    /// The test itself knows which version a change was made on that went to a queue, and what was in front of
    /// its maker. Without these the three judges below would hold nothing, and nobody would hear of that.
    fn is_noted(
        &self,
        made_on: Option<u64>,
        front: Option<&Front>,
        was_chosen: bool,
    ) -> Result<(), Failure> {
        // A copy that left before it had its turn made it at once, and a person kept it when it came back.
        if self.was_in_no_queue() || was_chosen || (made_on.is_some() && front.is_some()) {
            return Ok(());
        }
        let what = format!(
            "no version noted for {self}: {made_on:?}, {}",
            front.is_some()
        );
        Err(Failure::of("the test knows what it was made on", what))
    }

    /// What its maker had not seen, whoever did it. Its row comes with whether that went with a budget that
    /// its machine left, or with the machine. `is_own` says of a change whether this machine sent it.
    fn replaced_nothing_unseen(
        &self,
        made: &Logged,
        (row, went): (Option<&Row>, bool),
        front: Option<&Front>,
        (is_own, kept_for_nothing): (&dyn Fn(&str) -> bool, &KeptForNothing),
        was_chosen: bool,
        end: &Final<'_>,
    ) -> Result<(), Failure> {
        let log = end.log;
        let seen = self.look.has_seen(log);
        let is_kept = front.is_some_and(|front| front.is_kept);
        // One who said what they saw is held to that. For one who did not and who did not wait, the
        // machine has to know what the budget was. Whoever chose it later had more in front of them.
        let seen = match (self.says_it, row, front) {
            (_, _, Some(front)) if is_kept => front.has_seen(log),
            (true, ..) => seen,
            // Whoever waited was told all that it did.
            (false, ..) if self.waited() => return Ok(()),
            // They saw another history, and its versions say nothing about this one.
            (false, ..) if seen != self.look.from() => {
                holds_nothing("what its maker had not seen, since they saw another history");
                return Ok(());
            }
            (false, Some(row), _) => row.based_on,
            (false, None, _) if self.was_in_no_queue() => return Ok(()),
            (false, None, _) if went => {
                holds_nothing("what its maker had not seen, since its row went with a budget");
                return Ok(());
            }
            (false, None, _) => {
                let what = format!("no row for {self}");
                return Err(Failure::of("the test knows what it was made on", what));
            }
        };
        let was_in_front = |key: &str| front.is_some_and(|front| front.has(Some(key)));
        let was_seen = |key: &str| match self.says_it && !is_kept {
            true => {
                let more = &self.look.more;
                let mut all = [&more.keys, &more.waited, &more.known].into_iter();
                all.any(|keys| keys.contains(key))
            }
            // The person was told of these when it was worked out again, in the history before this one.
            false => was_in_front(key) || front.is_some_and(|front| front.knew(key)),
        };
        let whole = whole(log, made);
        let first = whole.first().map_or(made.version, |first| first.version);
        // One that waited in the queue is held to what it replaces, and to nothing that it only adds to.
        let is_strict = self.says_it && self.waited() && !was_chosen;
        let replaces: BTreeSet<_> = (whole.iter())
            .flat_map(|one| replaced(one, is_strict))
            .collect();
        // The change that it is about, also when that one had a temporary number.
        let own = self.number_now("/change", log);
        let own = own.and_then(|own| self.real(own, &Made::of(log)));
        for between in log {
            let is_between = between.version > seen && between.version < first;
            let was_seen = between.key.as_deref().is_some_and(was_seen);
            if !is_between || was_seen || between.change.automatic || Some(between.change.id) == own
            {
                continue;
            }
            let touched: BTreeSet<_> = between.rows.iter().map(record).collect();
            // R25: an earlier change of this machine was put over it, and this one was made on top of that.
            // Also when the budget had that one already by the time that a person kept it.
            let is_covered = |which: &Record| {
                let kept = kept_for_nothing.iter().any(|(key, at, replaces)| {
                    *at >= between.version
                        && was_in_front(key)
                        && replaces.contains(&name_of_record(which))
                });
                if kept {
                    return true;
                }
                let later = |one: &&Logged| one.version > between.version && one.version < first;
                let mut later = log.iter().filter(later);
                later.any(|one| {
                    let key = one.key.as_deref();
                    key.is_some_and(|key| is_own(key) && was_in_front(key))
                        && replaced(one, false).contains(which)
                })
            };
            let mut both = touched.intersection(&replaces);
            if let Some(which) = both.find(|which| !is_covered(which)) {
                let what = format!(
                    "{self} saw version {seen}. As version {} it replaced {which:?}, which version {} \
                     (\"{}\") had changed",
                    made.version, between.version, between.change.did,
                );
                return Err(Failure::of("nothing unseen is replaced", what));
            }
        }
        Ok(())
    }

    /// R24: an undo takes later changes with it, and gives the money of a change back. Somebody else may have
    /// made one of the first, or done something with the second, and its maker never saw that. Whoever waits is
    /// told of it in the answer.
    fn took_nothing_unseen_back(
        &self,
        made: &Logged,
        front: Option<&Front>,
        end: &Final<'_>,
    ) -> Result<(), Failure> {
        let log = end.log;
        let Some(front) = front.filter(|_| made.kind == ApplicationKind::Undo && !self.waited())
        else {
            return Ok(());
        };
        if front.has_seen(log) != front.stamps.len() as u64 {
            holds_nothing("what an undo took back, since its maker saw another history");
            return Ok(());
        }
        let whole = whole(log, made);
        let first = whole.first().map_or(made.version, |first| first.version);
        let before = || log.iter().take_while(|one| one.version < first);
        let is_unseen = |one: &&Logged| {
            let is_later = one.version > front.has_seen(log);
            is_later && !one.change.automatic && !front.has(one.key.as_deref())
        };
        let unseen = |one: &Logged, how: &str| {
            let what = format!(
                "{self} was put over version {} (\"{}\"), which {how}, and its maker had not seen it",
                one.version, one.change.did
            );
            Err(Failure::of("nothing unseen is taken back", what))
        };
        for taken in whole.iter().filter(|one| one.change.id != made.change.id) {
            // Lifting a balance is a part of undoing its change.
            if taken.kind != ApplicationKind::Undo {
                continue;
            }
            let last = before()
                .filter(|one| one.change.id == taken.change.id)
                .last();
            if let Some(last) = last.filter(is_unseen) {
                return unseen(last, "went with it");
            }
        }
        let gives_back: BTreeSet<_> = before()
            .filter(|one| one.change.id == made.change.id)
            .flat_map(|one| one.rows.iter().map(record))
            .filter(|(entity, ..)| *entity == Entity::Transaction)
            .collect();
        let is_balance = self.body["choice"] == "balance";
        for later in before().filter(|_| is_balance).filter(is_unseen) {
            let mut touched = later.rows.iter().map(record);
            if later.change.id != made.change.id && touched.any(|one| gives_back.contains(&one)) {
                return unseen(later, "did something to what it gives back");
            }
        }
        Ok(())
    }

    /// Whether somebody waited until the change was saved, and was told all of it.
    fn waited(&self) -> bool {
        let first = self.sent.first().and_then(|one| one.told.as_ref());
        matches!(first, Some((_, Told::Saved)))
    }

    /// Whether the change had something to do for a transaction when it was made. It leaves one alone
    /// that has the category already, that is split or that is deleted.
    fn was_for(&self, id: Id, version: u64, made: &Made<'_>, log: &[Logged]) -> bool {
        let there = log.iter().filter(|one| one.version <= version);
        let changes = there.flat_map(|one| &one.rows).map(LoggedRow::change);
        let mut last = changes.filter_map(|change| match change.unwrap() {
            Change::Transaction(delta) => delta.after.filter(|one| one.id == id),
            _ => None,
        });
        let asked = self.number_in("/category");
        let asked = asked.and_then(|number| self.real(number, made));
        let has_it = |category: &Counts<Id>| match *category {
            Counts::ReadyToAssign => self.body["category"] == "Ready to assign",
            Counts::Category(category) => Some(category) == asked,
            Counts::Uncategorised => false,
        };
        let last = last.next_back().filter(|one| one.deleted.is_none());
        last.is_some_and(|one| matches!(&one.lines[..], [line] if !has_it(&line.category)))
    }

    /// R24: it was for several transactions, and while it waited somebody made one of them something
    /// that it leaves alone. Whoever waits is told so in the answer.
    fn left_nothing_out(
        &self,
        one: &Logged,
        made_on: Option<u64>,
        made: &Made<'_>,
        front: Option<&Front>,
        end: &Final<'_>,
    ) -> Result<(), Failure> {
        let log = end.log;
        if self.name != "set_category" || self.waited() {
            return Ok(());
        }
        let seen = match front.filter(|front| front.is_kept) {
            // Whoever chose it later knew what was left out by then.
            Some(front) => front.has_seen(log),
            // They saw another history, and its versions say nothing about this one.
            None if self.screen.has_seen(log) != self.screen.from() => {
                holds_nothing("what was left out, since its maker saw another history");
                return Ok(());
            }
            // One that was in no queue did not wait: see `is_noted`.
            None => match made_on {
                Some(made_on) => made_on,
                None => return Ok(()),
            },
        };
        let whole = whole(log, one);
        let first = whole.first().map_or(one.version, |first| first.version);
        let touched: BTreeSet<_> = (whole.iter())
            .flat_map(|one| one.rows.iter().map(record))
            .map(|(_, id, _)| id)
            .collect();
        for means in &self.means {
            let Some(id) = self.real(means.number, made) else {
                continue;
            };
            if !means.place.starts_with("/transactions") || touched.contains(&id) {
                continue;
            }
            if !self.was_for(id, seen, made, log) {
                continue;
            }
            let is_it = |one: &&Logged| {
                let is_between = one.version > seen && one.version < first;
                is_between && one.rows.iter().any(|row| record(row).1 == id)
            };
            // Something that waited before it may have done the same already, and then it was not for this one.
            let is_known = |one: &Logged| front.is_some_and(|front| front.has(one.key.as_deref()));
            if log.iter().filter(is_it).any(is_known) {
                continue;
            }
            if let Some(between) = log.iter().find(is_it) {
                let what = format!(
                    "{self} was made on version {seen} and left transaction {id} out, which version {} \
                     (\"{}\") had changed",
                    between.version, between.change.did
                );
                return Err(Failure::of("nothing is left out", what));
            }
        }
        Ok(())
    }
}
