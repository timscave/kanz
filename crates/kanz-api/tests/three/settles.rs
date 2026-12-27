//! What a person does about the changes that were set aside (R23 to R31), and what was in front of whoever made
//! a change. Both are noted here as they happen. The machine has places in its queue for the same, and they are
//! looked at nowhere in this test: it is there to say whether they are right.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use axum::http::Method;
use kanz_store::{Logged, open_reader};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::judge::shown_by;
use crate::ledger::Failure;
use crate::machine::{Answer, Knows};
use crate::net::NAMES;
use crate::steps::MACHINES;
use crate::world::{LONGEST, World};

/// What somebody wants of a change that was set aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeps {
    Mine,
    Theirs,
    /// Mine after all, for one that was left out before.
    MineAfterAll,
}

/// Which list they say that they had in front of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Looked {
    /// The one that there is.
    Now,
    /// The one before.
    Before,
    /// They say nothing of it.
    Never,
}

/// What a machine had in its budget at a moment (R25).
#[derive(Clone, Debug, Default)]
pub struct Front {
    /// The stamps of what it had from its main server.
    pub stamps: Vec<String>,
    /// The keys of all changes in it, whoever made them, and of those that waited and had nothing left to do.
    keys: BTreeSet<String>,
    /// The keys of what the budget had when the machine last worked the change out, once that budget is replaced
    /// by another history. The versions of that one say nothing about it (R26).
    before: BTreeSet<String>,
    /// Those of `keys` that were made after the change, and that a person kept once more since. They have a new
    /// place in the budget, so a person is asked about them again (R25).
    kept_since: BTreeSet<String>,
    /// Whether a person chose about the change with this in front of them.
    pub is_kept: bool,
    /// What the change asked for exactly. Its row has that no more once nothing is left to do.
    pub exact: Value,
}

/// The first column of all rows. Nothing when the file cannot be read.
fn texts(file: &Path, says: &str) -> Option<Vec<String>> {
    let sql = open_reader(file).ok()?;
    let mut sql = sql.prepare(says).ok()?;
    let all = sql.query_map([], |row| row.get(0)).ok()?;
    all.collect::<Result<_, _>>().ok()
}

/// Of the versions that a main server has too.
const STAMPS: &str =
    "SELECT stamp FROM applications WHERE version < 6000000000001 ORDER BY version";

impl Front {
    /// What the budget has that is shown on a machine just now, and what waits there.
    fn now(folder: &Path) -> Self {
        let shown = folder.join(shown_by(folder).0);
        let made = "SELECT idempotency_key FROM applications WHERE idempotency_key IS NOT NULL";
        let waits = "SELECT key FROM queue WHERE state IN ('queued', 'sent')";
        let keys = [texts(&shown, made), texts(&folder.join("queue.db"), waits)];
        Self {
            stamps: texts(&shown, STAMPS).unwrap_or_default(),
            keys: keys.into_iter().flatten().flatten().collect(),
            before: BTreeSet::new(),
            kept_since: BTreeSet::new(),
            is_kept: false,
            exact: Value::Null,
        }
    }

    pub fn has(&self, key: Option<&str>) -> bool {
        key.is_some_and(|key| self.keys.contains(key))
    }

    /// Whether it was there, and is still in the same place.
    pub fn still_has(&self, key: Option<&str>) -> bool {
        self.has(key) && key.is_some_and(|key| !self.kept_since.contains(key))
    }

    /// Whether the machine knew of a change when it last worked this one out, in a history that is gone.
    pub fn knew(&self, key: &str) -> bool {
        self.before.contains(key)
    }

    /// How many versions of a log it had.
    pub fn has_seen(&self, log: &[Logged]) -> u64 {
        let both = self.stamps.iter().zip(log);
        both.take_while(|(stamp, one)| **stamp == one.stamp).count() as u64
    }
}

/// The changes of a queue that are in no budget there.
const ASIDE: &str =
    "SELECT key FROM queue WHERE state IN ('conflict', 'dropped') AND version IS NULL";
/// One without what was asked was taken away by a backup, and nobody chose that.
const LEFT_OUT: &str =
    "SELECT key FROM queue WHERE state = 'dropped' AND version IS NULL AND input IS NOT NULL";

/// What is noted of the changes in the queues, as it happens.
#[derive(Clone, Default)]
pub struct Record {
    /// What was in front of whoever made each change, or kept it last, by its key.
    pub fronts: BTreeMap<String, Front>,
    /// The changes that went to a queue, in their order.
    pub order: Vec<String>,
    /// Those that were set aside once. They go to the end of the queue when they come back.
    pub was_aside: BTreeSet<String>,
    /// Those that a person left out, and did not keep since.
    pub left_out: BTreeSet<String>,
    /// Those that a person kept, with what waited for them.
    pub chosen: BTreeSet<String>,
    /// What somebody chooses about on a machine, and what was in no budget there when they were asked.
    choosing: BTreeMap<usize, (String, BTreeSet<String>)>,
}

impl Record {
    /// Somebody made a change, and it is in the queue. How many others wait there.
    pub fn is_queued(&mut self, folder: &Path, key: &str) -> usize {
        let queue = folder.join("queue.db");
        let mut front = Front::now(folder);
        front.keys.remove(key);
        let exact = texts(
            &queue,
            &format!("SELECT input FROM queue WHERE key = '{key}'"),
        );
        let exact = exact.and_then(|all| serde_json::from_str(all.first()?).ok());
        front.exact = exact.unwrap_or_default();
        self.fronts.insert(key.to_owned(), front);
        // The key of one that was refused can be used again.
        self.order.retain(|one| one != key);
        self.order.push(key.to_owned());
        let waits = "SELECT key FROM queue WHERE state IN ('queued', 'sent')";
        let waits = texts(&queue, waits).unwrap_or_default();
        // R14: one that the budget has is over, though its row may say so a moment later.
        let made = "SELECT idempotency_key FROM applications WHERE idempotency_key IS NOT NULL";
        let made = texts(&folder.join("kanz.db"), made).unwrap_or_default();
        let waits = waits
            .iter()
            .filter(|one| *one != key && !made.contains(one));
        waits.count()
    }

    pub fn is_set_aside(&mut self, folder: &Path) {
        let aside = texts(&folder.join("queue.db"), ASIDE);
        self.was_aside.extend(aside.into_iter().flatten());
    }

    /// The history of a machine is about to be replaced.
    pub fn is_replaced(&mut self, folder: &Path) {
        let waits = "SELECT json_array(key, based_on) FROM queue WHERE state IN ('queued', 'sent')";
        for one in texts(&folder.join("queue.db"), waits).unwrap_or_default() {
            let (key, based_on): (String, u64) = serde_json::from_str(&one).unwrap();
            let had = format!(
                "SELECT idempotency_key FROM applications
                 WHERE idempotency_key IS NOT NULL AND version <= {based_on}"
            );
            let had = texts(&folder.join("kanz.db"), &had).unwrap_or_default();
            if let Some(front) = self.fronts.get_mut(&key) {
                front.before.extend(had);
            }
        }
    }

    /// The history of a machine was replaced. What a change asks has the numbers of the new one from now on (R44).
    pub fn has_another_history(&mut self, folder: &Path) {
        self.is_set_aside(folder);
        let queue = folder.join("queue.db");
        let all = "SELECT json_array(key, json(input)) FROM queue WHERE input IS NOT NULL";
        for one in texts(&queue, all).unwrap_or_default() {
            let (key, input): (String, Value) = serde_json::from_str(&one).unwrap();
            if let Some(front) = self.fronts.get_mut(&key) {
                front.exact = input;
            }
        }
    }

    fn is_choosing(&mut self, who: usize, folder: &Path, key: &str) {
        let aside = texts(&folder.join("queue.db"), ASIDE).unwrap_or_default();
        let aside = aside.into_iter().collect();
        self.choosing.insert(who, (key.to_owned(), aside));
    }

    /// A choice is on the disk. Gives the changes that are to be looked at anew: what they are compared with is
    /// another budget now.
    pub fn is_settled(&mut self, who: usize, folder: &Path, is_kept: bool) -> BTreeSet<String> {
        let queue = folder.join("queue.db");
        let set = |says: &str| -> BTreeSet<String> {
            texts(&queue, says)
                .unwrap_or_default()
                .into_iter()
                .collect()
        };
        let left_out = set(LEFT_OUT);
        let machine = texts(&queue, "SELECT name FROM machine").unwrap_or_default();
        let of_here = |key: &String| machine.iter().any(|name| key.starts_with(&**name));
        self.left_out.retain(|key| !of_here(key));
        self.left_out.extend(left_out);
        let Some((key, aside)) = self.choosing.get(&who).filter(|_| is_kept) else {
            return BTreeSet::new();
        };
        let mut front = Front::now(folder);
        front.is_kept = true;
        // The list is about `kanz.db`, and that may have more by then than the `offline.db` that is shown.
        let there = texts(&folder.join("kanz.db"), STAMPS).unwrap_or_default();
        if there.starts_with(&front.stamps) {
            front.stamps = there;
        }
        let input = format!("SELECT input FROM queue WHERE key = '{key}'");
        let input = texts(&queue, &input).and_then(|all| serde_json::from_str(all.first()?).ok());
        let before = self.fronts.get(key).map(|before| before.exact.clone());
        front.exact = input.or(before).unwrap_or_default();
        // What comes back with it was in no budget, and in front of nobody.
        let is_here = set("SELECT key FROM queue WHERE version IS NOT NULL");
        let came = |one: &String| aside.contains(one) && !is_here.contains(one);
        front.keys.retain(|one| !came(one));
        self.fronts.insert(key.clone(), front);
        // The ones made before it had it in front of them where it was, and it is somewhere else now.
        let earlier = self.order.iter().take_while(|one| *one != key);
        for one in earlier {
            if let Some(front) = self.fronts.get_mut(one) {
                front.kept_since.insert(key.clone());
            }
        }
        let still = set(ASIDE);
        let back = aside.iter().filter(|one| !still.contains(*one));
        self.chosen.extend(back.cloned());
        self.chosen.insert(key.clone());
        aside.clone()
    }
}

/// A choice that was asked for and not answered yet.
pub struct Settling {
    on: usize,
    /// For the notes.
    what: String,
    keeps: Keeps,
    answer: JoinHandle<Option<Answer>>,
}

/// What a run knows of those who settle.
#[derive(Default)]
pub struct Settlers {
    asked: Vec<Settling>,
    /// The lists that somebody looked at, by their version and the name of their file.
    lists: [Vec<(Value, String)>; MACHINES],
    /// How many choices were made at the end.
    at_the_end: usize,
}

/// More than any run leaves. Whoever comes to this keeps theirs from then on, so that it ends.
const MANY: usize = 12;

impl World {
    async fn looks_at_the_list(&mut self, on: usize) -> Option<Value> {
        let list = self.machines[on].get("/v1/sync/conflicts").await?;
        if list.status != 200 {
            return None;
        }
        let version = list.body["version"].clone();
        self.settlers.lists[on].push((version, list.opened));
        Some(list.body)
    }

    /// A person looks at what was set aside on a machine, and chooses about one of it. `which` counts from the
    /// newest.
    pub async fn settles(
        &mut self,
        on: usize,
        which: u8,
        keeps: Keeps,
        looked: Looked,
        beside: bool,
    ) -> Result<(), Failure> {
        // One after the other on each machine, so that it is known whose choice is on the disk.
        self.hears_of_choices(Some(on)).await?;
        let Some(list) = self.looks_at_the_list(on).await else {
            return Ok(());
        };
        let Some(knows) = self.machines[on].knows() else {
            return Ok(());
        };
        let left_out = knows.queue.values().filter(|row| row.is_left_out());
        let left_out: Vec<i64> = left_out.map(|row| row.id).collect();
        let aside = list["conflicts"].as_array().unwrap().iter();
        let aside: Vec<i64> = aside.map(|one| one["conflict"].as_i64().unwrap()).collect();
        // Whoever wants something back takes it from where there is something.
        let keeps = match keeps {
            Keeps::Mine if aside.is_empty() => Keeps::MineAfterAll,
            Keeps::MineAfterAll if left_out.is_empty() => Keeps::Mine,
            keeps => keeps,
        };
        let mut numbers = match keeps {
            Keeps::MineAfterAll => left_out,
            Keeps::Mine | Keeps::Theirs => aside,
        };
        numbers.sort_unstable_by_key(|number| match keeps {
            // The first one that was left out needs none of the others.
            Keeps::MineAfterAll => *number,
            Keeps::Mine | Keeps::Theirs => -number,
        });
        let Some(at) = usize::from(which).checked_rem(numbers.len()) else {
            self.net.note("nothing to settle");
            return Ok(());
        };
        self.chooses(on, &knows, numbers[at], keeps, looked).await;
        match beside {
            true => Ok(()),
            false => self.hears_of_choices(Some(on)).await,
        }
    }

    /// Asks for one of the two.
    async fn chooses(
        &mut self,
        on: usize,
        knows: &Knows,
        number: i64,
        keeps: Keeps,
        looked: Looked,
    ) {
        let key = knows.queue.iter().find(|(_, row)| row.id == number);
        let Some((key, _)) = key else { return };
        let lists = &self.settlers.lists[on];
        let list = match looked {
            Looked::Now => lists.last(),
            Looked::Before => lists.iter().rev().nth(1),
            Looked::Never => None,
        };
        let keep = match keeps {
            Keeps::Mine | Keeps::MineAfterAll => "mine",
            Keeps::Theirs => "theirs",
        };
        let mut body = json!({"keep": keep});
        if let Some((version, _)) = list {
            body["based_on"] = version.clone();
        }
        let machine = &self.machines[on];
        let folder = machine.folder.path();
        self.net
            .record(|record| record.is_choosing(on, folder, key));
        // The first half of a key is the name of the machine, and that is another one in each run.
        let (_, name) = key.split_once('/').unwrap_or(("", key));
        let what = format!("{} keeps {keeps:?} for {name}, {body}", NAMES[on]);
        let path = format!("/v1/sync/conflicts/{number}");
        let opened = list.map(|(_, opened)| opened.clone());
        let answer = tokio::spawn(machine.asks(Method::POST, path, opened, body));
        self.settlers.asked.push(Settling {
            on,
            what,
            keeps,
            answer,
        });
    }

    /// Notes what came of the choices that were answered, and waits for those on one machine.
    pub async fn hears_of_choices(&mut self, wait_for: Option<usize>) -> Result<(), Failure> {
        for mut one in std::mem::take(&mut self.settlers.asked) {
            if wait_for != Some(one.on) && !one.answer.is_finished() {
                self.settlers.asked.push(one);
                continue;
            }
            let Ok(answer) = tokio::time::timeout(LONGEST, &mut one.answer).await else {
                let what = format!("nobody answered: {}", one.what);
                return Err(Failure::of("nobody waits for ever", what));
            };
            let answer = answer.unwrap_or(None);
            let told = answer.map(|one| (one.status, one.body));
            let said = told.as_ref().map(|(status, body)| {
                let says = [&body["did"], &body["code"], &body["message"]];
                let says = says.into_iter().find(|one| one.is_string());
                format!("{status} {}", says.unwrap_or(&Value::Null))
            });
            self.net.note(format!("{}: {said:?}", one.what));
            if told.is_some_and(|(status, _)| status == 200) {
                self.net.is_done(match one.keeps {
                    Keeps::Mine => "a person keeps mine",
                    Keeps::Theirs => "a person keeps theirs",
                    Keeps::MineAfterAll => "a person keeps mine after all",
                });
            }
        }
        Ok(())
    }

    /// Settles the next conflict of a machine at the end of a run, when nothing else goes on there. False when it
    /// has none.
    pub async fn settles_the_next(&mut self, on: usize) -> Result<bool, Failure> {
        self.hears_of_choices(Some(on)).await?;
        let Some(knows) = self.machines[on].knows() else {
            return Ok(false);
        };
        let Some(list) = self.looks_at_the_list(on).await else {
            return Ok(false);
        };
        let conflicts = list["conflicts"].as_array().unwrap();
        is_whole(on, conflicts, &knows)?;
        let Some(first) = conflicts.first() else {
            return Ok(false);
        };
        let nth = self.settlers.at_the_end;
        self.settlers.at_the_end += 1;
        let can_be = first["choices"]
            .as_array()
            .unwrap()
            .contains(&json!("mine"));
        let keeps = match can_be && nth < MANY && nth % 3 != 2 {
            true => Keeps::Mine,
            false => Keeps::Theirs,
        };
        let number = first["conflict"].as_i64().unwrap();
        self.chooses(on, &knows, number, keeps, Looked::Now).await;
        self.hears_of_choices(Some(on)).await?;
        if can_be && keeps == Keeps::Theirs && nth.is_multiple_of(2) {
            // They think again.
            let after_all = Keeps::MineAfterAll;
            self.chooses(on, &knows, number, after_all, Looked::Never)
                .await;
            self.hears_of_choices(Some(on)).await?;
        }
        Ok(true)
    }
}

/// Every change that was set aside is in the list, or under one that it waits for. And nothing else is.
fn is_whole(on: usize, conflicts: &[Value], knows: &Knows) -> Result<(), Failure> {
    let mut listed = BTreeSet::new();
    for one in conflicts {
        listed.insert(one["conflict"].as_i64());
        let with = one["with"].as_array().unwrap().iter();
        listed.extend(with.map(|one| one["conflict"].as_i64()));
    }
    let rows = knows.queue.values().filter(|row| row.state == "conflict");
    let rows: BTreeSet<_> = rows.map(|row| Some(row.id)).collect();
    if listed != rows {
        let what = format!("{} lists {listed:?}, and set {rows:?} aside", NAMES[on]);
        return Err(Failure::of("a conflict is in the list", what));
    }
    Ok(())
}
