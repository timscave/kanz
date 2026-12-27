//! One run: the machines, the steps, and what has to be so at the end.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::http::Method;
use kanz_commands::{Now, Operation, new_device_token, token_hash};
use kanz_core::{Budget, Date, Id, Snapshot};
use kanz_ops::Code;
use kanz_store::{Logged, OFFLINE_FILE, offline_file, open_reader};
use kanz_sync::states::{Reason, Side};
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

use crate::inputs::{Inputs, Seen};
use crate::judge::{Ended, Why, shown_by, version_of};
use crate::ledger::{Asked, Back, Failure, Final, Gone, Ledger, Look, Sent, Told, days, named};
use crate::machine::{Answer, Knows, Machine, has};
use crate::net::{MADE_UP, NAMES, Net, address, damage, folder, mend};
use crate::runs::How;
use crate::settles::Settlers;
use crate::shown::{Lacks, lacks_nothing};
use crate::steps::{
    Block, Brought, COPIES, Damage, Loss, MACHINES, MAIN, OTHER, Step, Waits, needs_the_other,
    operations,
};
use crate::unknown::holds_nothing;

/// How long anything may take once all is well again.
pub const LONGEST: Duration = Duration::from_secs(180);

/// The budget of a machine as its owner sees it now.
struct Screen {
    budget: Arc<Budget>,
    today: Date,
    numbers: BTreeMap<&'static str, Vec<Id>>,
}

impl Seen for Screen {
    fn budget(&self) -> Arc<Budget> {
        Arc::clone(&self.budget)
    }

    fn numbers(&self, table: &str) -> Vec<Id> {
        self.numbers[table].clone()
    }

    fn today(&self) -> Date {
        self.today
    }
}

/// A write that was asked for and not answered yet.
struct Waiting {
    asked: usize,
    /// Which time it was asked for.
    sent: usize,
    answer: JoinHandle<Option<Answer>>,
}

/// A machine whose budget is about to be replaced by another one or by an older one.
struct Before {
    knows: Knows,
    keys: BTreeSet<String>,
    /// The keys of all that waits on any machine.
    waiting: BTreeSet<String>,
    by: By,
}

/// What a person did to a main server, or what happened to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    /// It is another computer, which knows of no device.
    IsNew(usize),
    /// A copy may not follow it any more.
    Revoked(usize),
}

/// Why a machine gets another budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// A backup is restored on this machine.
    Backup,
    /// A person said that what is there may be replaced.
    Choice,
    /// It joins, and nobody said that anything may go.
    Joining,
}

/// A machine that joins or leaves while the steps go on.
struct Joins {
    on: usize,
    /// For the notes.
    what: String,
    /// The lists of changes in `backups/` before that.
    lists: BTreeSet<PathBuf>,
    /// When the token was made that it gets, if it joins.
    since: Option<u32>,
    answer: JoinHandle<Option<Answer>>,
}

pub struct World {
    pub net: Arc<Net>,
    copies: &'static [usize],
    pub machines: Vec<Machine>,
    /// After how many steps each one that is off starts again.
    back: [Option<u8>; MACHINES],
    /// The same for the one that is killed at a step.
    back_at_the_trap: u8,
    looks: Vec<Vec<Look>>,
    /// What waited on each copy when somebody saw a budget without it.
    lacks: [Lacks; MACHINES],
    /// What each person had in front of them last.
    screens: [Option<Arc<Screen>>; MACHINES],
    ledger: Ledger,
    waiting: Vec<Waiting>,
    joining: Vec<Joins>,
    pub settlers: Settlers,
    /// Which budget each history is of.
    histories: BTreeMap<String, String>,
    /// What gives a copy a reason to call for a person, and when it was so.
    causes: Vec<(Cause, u32)>,
    /// Whether the last backup that somebody wanted to restore was taken.
    did_restore: [bool; MACHINES],
    /// How often each copy lost its budget.
    lost: [u32; MACHINES],
    /// A person had to look, and nothing was wrong. It is said in the end, when nothing worse came of it.
    false_alarm: Option<Failure>,
    /// Every join that was answered: whose, when the token for it was made, and when the answer came.
    joined: Vec<(usize, u32, u32)>,
    /// The files with which a machine joins, and the backups that are brought somewhere.
    files: tempfile::TempDir,
    /// What a person is about to restore on a machine that is off.
    restoring: [Option<PathBuf>; MACHINES],
    /// Whether something was in the way of a machine since it started.
    had_a_block: [bool; MACHINES],
    /// What was in the file that it cannot read any more.
    spoilt: [Option<Vec<u8>>; MACHINES],
    before: [Option<Before>; MACHINES],
    /// Who left which budget for another one, and when.
    left: Vec<(usize, String, u32)>,
    /// Which budget the main server has.
    budget: String,
    /// The highest count that a budget was ever given.
    counts: BTreeMap<String, i64>,
    pub writes: u32,
}

/// Where an operation is asked for, with what the path says left out of the body.
fn address_of(operation: &Operation, input: &mut Value) -> String {
    let mut path = String::from("/v1");
    for part in operation.definition.path.split('/').skip(1) {
        path.push('/');
        let Some(name) = part
            .strip_prefix('{')
            .and_then(|part| part.strip_suffix('}'))
        else {
            path.push_str(part);
            continue;
        };
        let value = input.as_object_mut().unwrap().remove(name);
        let value = match value {
            Some(Value::String(text)) => text,
            Some(value) => value.to_string(),
            None => "current".to_owned(),
        };
        for byte in value.bytes() {
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' => path.push(byte.into()),
                _ => path.push_str(&format!("%{byte:02X}")),
            }
        }
    }
    path
}

fn method(operation: &Operation) -> Method {
    operation.definition.method.word().parse().unwrap()
}

impl World {
    pub async fn new(steps: &[Step], how: How) -> Self {
        let net = Net::new(how);
        let copies = match how.order {
            Some(_) => &COPIES[..1],
            None => &COPIES,
        };
        net.hears();
        let machines: Vec<_> = (0..MACHINES).map(|who| Machine::new(&net, who)).collect();
        let budget = machines[MAIN].knows().unwrap().budget.unwrap();
        let mut world = Self {
            net,
            copies,
            machines,
            back: [None; MACHINES],
            back_at_the_trap: 0,
            looks: vec![Vec::new(); MACHINES],
            lacks: Default::default(),
            screens: Default::default(),
            ledger: Ledger::default(),
            waiting: Vec::new(),
            joining: Vec::new(),
            settlers: Settlers::default(),
            histories: BTreeMap::new(),
            causes: Vec::new(),
            joined: Vec::new(),
            did_restore: [false; MACHINES],
            lost: [0; MACHINES],
            false_alarm: None,
            files: folder(),
            restoring: Default::default(),
            had_a_block: [false; MACHINES],
            spoilt: Default::default(),
            before: Default::default(),
            left: Vec::new(),
            budget,
            counts: BTreeMap::new(),
            writes: 0,
        };
        for who in 0..MACHINES {
            let is_there = match who {
                OTHER => needs_the_other(steps),
                _ => who == MAIN || copies.contains(&who),
            };
            if is_there {
                world.starts(who).await;
            }
        }
        for on in copies.iter().copied() {
            world.connects(on, MAIN, false, false).await;
        }
        world
    }

    pub async fn goes(&mut self, steps: &[Step]) -> Result<(), Failure> {
        for step in steps {
            self.net.note(format!("-- {step}"));
            self.does(step).await?;
            match self.net.is_in_any_order() {
                true => self.net.turn().await,
                // Until nobody has anything to do.
                false => sleep(Duration::from_millis(1)).await,
            }
            self.goes_on().await?;
        }
        self.ends().await
    }

    fn tick(&self) -> u32 {
        self.net.tick()
    }

    /// Everything that is due between two steps.
    async fn goes_on(&mut self) -> Result<(), Failure> {
        self.takes_the_killed();
        for who in 0..MACHINES {
            match self.back[who] {
                Some(0) => {
                    self.back[who] = None;
                    self.starts(who).await;
                }
                Some(more) => self.back[who] = Some(more - 1),
                None => {}
            }
        }
        self.notes_the_histories();
        for who in 0..MACHINES {
            self.machines[who].looks_at_the_clock();
            self.has_another_budget(who);
        }
        self.hears_the_answers().await;
        self.hears_of_choices(None).await?;
        match self.net.is_wrong() {
            Some(failure) => return Err(failure),
            None => self.nothing_waits_on_a_main_server()?,
        }
        self.judges()
    }

    /// Whether the one that refused it, which is the machine itself or its main server, has a clock that is far from
    /// the day it was made on. That one planned it on a day of its own (R19).
    fn was_refused_for_its_day(&self, one: &Ended) -> bool {
        let main = self.machines[one.who].knows().and_then(|knows| knows.main);
        let is_it = |who: usize| who == one.who || main.as_deref() == Some(&*address(who));
        one.why == Why::Refused
            && one.there.is_none()
            && (0..MACHINES).filter(|who| is_it(*who)).any(|who| {
                let there = self.machines[who].clock.now().today;
                one.is_of_a_wrong_day_at(there)
            })
    }

    /// Looks at what the machines said by themselves since the last step: that a change is not to be made,
    /// and that a person has to do something.
    fn judges(&mut self) -> Result<(), Failure> {
        let (ended, settled) = self.net.ended();
        for (key, why) in settled {
            self.net.is_true(format!("a change is not made, {why:?}"));
            self.ledger.judged.insert((key, why));
        }
        for one in ended {
            let asked = self.ledger.asked.iter().find(|asked| asked.full == one.key);
            let asked = asked.unwrap_or_else(|| panic!("nobody asked for {}", one.key));
            if let Some(wrong) = one.is_wrong(asked) {
                if self.was_refused_for_its_day(&one) {
                    holds_nothing("a change of a wrong day was refused");
                    continue;
                }
                let what = format!("{asked} {wrong}, as {} has it", NAMES[one.who]);
                return Err(Failure::of("what is not made is not to be made", what));
            }
            self.net.is_true(match one.why {
                // The others of these lost their numbers with their history.
                Why::Unreadable => "a change is not made, nor what it is about".to_owned(),
                why => format!("a change is not made, {why:?}"),
            });
            if one.is_about_what_waits {
                self.net
                    .is_done("a change waits for the one that made what it is about");
            }
            self.ledger.judged.insert((one.key, one.why));
        }
        for alarm in self.net.alarms() {
            let main = (0..MACHINES).find(|who| alarm.main == Some(address(*who)));
            let was = |cause: &dyn Fn(Cause) -> bool| {
                // A join that was not answered yet says nothing of the main server before.
                let is_it =
                    |(on, _, done): &&(usize, u32, u32)| *on == alarm.who && *done < alarm.at;
                let last = self.joined.iter().rfind(is_it);
                let since = last.map_or(0, |(_, since, _)| *since);
                let mut later = self
                    .causes
                    .iter()
                    .filter(|(_, at)| *at > since && *at < alarm.at);
                later.any(|(one, _)| cause(*one))
            };
            let is_new = |cause| matches!(cause, Cause::IsNew(who) if Some(who) == main);
            let hello = alarm.hello;
            let is_true = match alarm.reason {
                Reason::Revoked => {
                    was(&|cause| cause == Cause::Revoked(alarm.who) || is_new(cause))
                }
                // R42: a copy that is no further than its main server goes on, also after a backup.
                Reason::Replaced => hello.is_over || hello.lacks_the_last,
                Reason::OtherBudget => hello.has_another,
                Reason::OtherFormat(_) | Reason::DiskFull(Side::Here) => false,
                Reason::DiskFull(Side::There) => self.net.was_full(alarm.who),
                Reason::Damaged => self.net.was_damaged(alarm.who),
                Reason::Unable => self.lost[alarm.who] > 0 || self.had_a_block[alarm.who],
            };
            if !is_true {
                let who = NAMES[alarm.who];
                let what = format!("{who} says {:?}, and nothing of it is so", alarm.reason);
                let failure = Failure::of("nobody is called for nothing", what);
                self.false_alarm.get_or_insert(failure);
                continue;
            }
            self.net
                .is_true(format!("a person has to look, {:?}", alarm.reason));
        }
        Ok(())
    }

    /// R43: a main server has made all that waited there, or set it aside, before it answers anybody.
    fn nothing_waits_on_a_main_server(&self) -> Result<(), Failure> {
        for (who, machine) in self.machines.iter().enumerate() {
            // What cannot be written now waits for the next start.
            let is_leaving = self.joining.iter().any(|one| one.on == who);
            if !machine.runs() || self.had_a_block[who] || is_leaving {
                continue;
            }
            let Some(knows) = machine.knows() else {
                continue;
            };
            if knows.is_copy() || knows.seen > knows.replaced {
                continue;
            }
            if let Some((key, row)) = knows.queue.iter().find(|(_, row)| row.waits()) {
                let what = format!("{key} is {} on {}", row.state, NAMES[who]);
                return Err(Failure::of("nothing waits on a main server", what));
            }
        }
        Ok(())
    }

    fn takes_the_killed(&mut self) {
        for (who, folder) in self.net.killed() {
            self.machines[who].is_killed(folder);
            self.back[who] = Some(self.back_at_the_trap);
        }
    }

    /// Starts a machine that is off. A person first goes on with what they were about to do.
    async fn starts(&mut self, who: usize) {
        self.block(who, None);
        self.had_a_block[who] = false;
        if let Some(backup) = &self.restoring[who] {
            match self.machines[who].restores(backup) {
                None => return,
                Some(restored) => {
                    if let (Err(_), Some(bytes)) = (&restored, self.spoilt[who].take()) {
                        // Nobody is left without a budget for good.
                        std::fs::write(self.machines[who].path(), bytes).unwrap();
                    }
                    self.did_restore[who] = restored.is_ok();
                    if restored.is_ok() {
                        self.net.is_done("a backup is restored");
                    }
                    let told = restored.map_err(|problem| problem.message);
                    self.net
                        .note(format!("{} restores a backup: {told:?}", NAMES[who]));
                }
            }
            self.restoring[who] = None;
        }
        self.machines[who].start().await;
        self.has_another_budget(who);
    }

    /// Notes what a person is about to lose, or to leave.
    fn is_about_to(&mut self, who: usize, by: By) {
        let Some(knows) = self.machines[who].knows() else {
            return;
        };
        if self.before[who].is_some() {
            return;
        }
        // R14: one that the budget has is over, though its row may say so a moment later.
        let waiting = self.machines.iter().flat_map(|one| {
            let (queue, made) = (one.knows().map(|knows| knows.queue), one.keys());
            let queue = queue.unwrap_or_default().into_iter();
            queue.filter(move |(key, row)| row.waits() && !made.contains(key))
        });
        let waiting = waiting.map(|(key, _)| key).collect();
        self.before[who] = Some(Before {
            knows,
            keys: self.machines[who].keys(),
            waiting,
            by,
        });
    }

    /// Notes what is gone, once the machine runs with the budget it has now.
    fn has_another_budget(&mut self, who: usize) {
        let machine = &self.machines[who];
        if !machine.runs() || self.joining.iter().any(|one| one.on == who) {
            return;
        }
        let Some(before) = self.before[who].take() else {
            return;
        };
        let Some(after) = machine.knows() else {
            return;
        };
        let Some(budget) = before.knows.budget.clone() else {
            return;
        };
        // At the moment when it was replaced, which is before anybody hears of it.
        let had = self.net.went(who);
        // One change can be asked for in two budgets, with one key.
        let keys = match after.budget.as_ref() == Some(&budget) {
            // What the machine makes when it starts was not in the backup. One that the backup took away and that is
            // made again there is what nobody may miss.
            true if before.by == By::Backup && had.at.is_some() => had.there.clone(),
            true => machine.keys(),
            false => BTreeSet::new(),
        };
        let at = had.at.unwrap_or_else(|| self.tick());
        if after.budget.as_ref() != Some(&budget) {
            self.left.push((who, budget.clone(), at));
        }
        let is_restored = before.by == By::Backup;
        // R40: a restored backup is one more budget than all that the machine knew of.
        let most = before.knows.replaced.max(before.knows.seen);
        let is_the_same = after.name == before.knows.name && after.budget.as_ref() == Some(&budget);
        if is_restored && self.did_restore[who] && is_the_same && after.replaced <= most {
            let what = format!(
                "{} knew of {most}, and has {} after a backup was restored",
                NAMES[who], after.replaced
            );
            self.net
                .fails(Failure::of("a restored backup is one more", what));
        }
        if is_restored {
            let given = self.counts.entry(budget.clone()).or_default();
            *given = after.replaced.max(*given);
        }
        let gone = |key: &String, is_restored| Gone {
            key: key.clone(),
            budget: budget.clone(),
            who,
            at,
            was_waiting: before.waiting.contains(key),
            is_restored,
        };
        // What waits stays when a machine gets the same budget again. It goes with a budget that somebody
        // left, and with a computer that is gone.
        let is_left = after.budget.as_ref() != Some(&budget) || after.name != before.knows.name;
        if before.by == By::Joining && is_left {
            // Nobody said that anything may go. But the file of the budget was lost, and what is over goes with that
            // one: its main server has it. What waits does not (R44).
            let over = before
                .knows
                .queue
                .iter()
                .filter(|(_, row)| is_left && ["saved", "dropped"].contains(&&*row.state));
            self.ledger.is_gone(over.map(|(key, _)| gone(key, false)));
            return;
        }
        // The queue of another budget can have the same key for another change.
        let waits = |key: &String| !is_left && after.queue.contains_key(key);
        let rows = before.knows.queue.keys().filter(|_| is_left);
        self.ledger.is_gone(rows.map(|key| gone(key, false)));
        if is_restored {
            // It was in the file that was put back.
            (self.ledger.gone).retain(|one| one.who != who || !keys.contains(&one.key));
            let back = keys.difference(&before.keys).cloned();
            let back = back.map(|key| Back {
                key,
                budget: budget.clone(),
                who,
                at,
                replaced: after.replaced,
            });
            self.ledger.back.extend(back);
        }
        // What a copy had is on its main server.
        if is_restored || !before.knows.is_copy() {
            let lost = before.keys.difference(&keys);
            let lost = lost.map(|key| gone(key, is_restored));
            self.ledger.is_gone(lost);
        }
        if before.by != By::Backup {
            // So may what came while it joined: it is in the files that are kept.
            // What a copy had is on its main server.
            let made = had.made.into_iter().filter(|_| !had.is_copy);
            let queued = had.queued.into_iter().filter(|_| is_left);
            // A row with the key of a change that was made is of somebody who asked for it again.
            let queued = queued.filter(|key| !waits(key));
            let lost = made.chain(queued).filter(|key| !keys.contains(key));
            let lost: Vec<_> = lost.map(|key| gone(&key, false)).collect();
            self.ledger.is_gone(lost);
        }
    }

    /// Notes what was answered by now.
    async fn hears_the_answers(&mut self) {
        let (over, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|one| one.answer.is_finished());
        self.waiting = waiting;
        for one in over {
            let answer: Option<Answer> = one.answer.await.unwrap_or(None);
            self.hears(one.asked, one.sent, answer.as_ref());
            if one.sent == 0
                && let Err(failure) = self.is_rightly_not_done(one.asked, false)
            {
                self.net.fails(failure);
            }
        }
        let (over, joining) = std::mem::take(&mut self.joining)
            .into_iter()
            .partition(|one| one.answer.is_finished());
        self.joining = joining;
        for one in over {
            self.has_joined(one).await;
        }
    }

    fn notes_the_histories(&mut self) {
        self.notes_the_counts();
        for knows in self.machines.iter().filter_map(Machine::knows) {
            if let Some(budget) = knows.budget {
                self.histories.insert(knows.history, budget);
            }
        }
    }

    async fn has_joined(&mut self, one: Joins) {
        let answer = one.answer.await.unwrap_or(None);
        if let Some(answer) = answer.as_ref().filter(|answer| answer.status == 200) {
            if let Some(since) = one.since {
                self.joined.push((one.on, since, answer.at));
                self.ledger.joined.push((one.on, answer.at));
            }
            let lists = self.machines[one.on].lists();
            let new = lists.difference(&one.lists);
            let new = new.filter(|list| has_something_to_do(list));
            let new = new.map(|list| list.to_str()).next().flatten();
            let named = answer.body["kept_queue"].as_str();
            if named != new {
                let has: Vec<_> = lists
                    .iter()
                    .map(|list| (list.file_name(), rows_of(list)))
                    .collect();
                let old = one.lists.len();
                let what = format!(
                    "{} was told {named:?}. It has {new:?}. There were {old}, and now {has:?}",
                    one.what
                );
                self.net
                    .fails(Failure::of("a list that leaves is named", what));
            }
        }
        let told = answer.map(|one| (one.status, one.body["code"].clone()));
        self.net.note(format!("{}: {told:?}", one.what));
        self.notes_the_histories();
        self.has_another_budget(one.on);
    }

    /// Waits until a machine is done with joining or leaving.
    async fn joins_no_more(&mut self, on: usize) {
        while let Some(at) = self.joining.iter().position(|one| one.on == on) {
            let one = self.joining.remove(at);
            self.has_joined(one).await;
        }
    }

    fn hears(&mut self, which: usize, sent: usize, answer: Option<&Answer>) {
        self.notes_the_histories();
        let mut told = Told::by(answer);
        let at = answer.map_or_else(|| self.tick(), |one| one.at);
        let asked = &mut self.ledger.asked[which];
        let budget = self.machines[asked.who].knows().map(|knows| knows.budget);
        let one = &asked.sent[sent];
        let one_is_copy = one.is_copy;
        // It may have come back since.
        let was_left = |(who, budget, at): &(usize, String, u32)| {
            *who == asked.who && Some(budget) == one.budget.as_ref() && *at > one.at
        };
        let is_another =
            budget.is_some_and(|budget| budget != one.budget) || self.left.iter().any(was_left);
        if is_another && matches!(told, Told::Refused(Code::Stale, _)) {
            // It was on its way to a main server that this machine has left, and nobody can know.
            told = Told::Nothing;
        }
        if sent == 0 {
            let who = match one_is_copy {
                true => "a copy",
                false => "a main server",
            };
            let word = match &told {
                Told::Refused(code, _) => format!("refused, {code:?}"),
                told => format!("{told:?}"),
            };
            self.net.is_told(format!("{who} says: {word}"));
        }
        let machine = &self.machines[asked.who];
        let knows = machine.knows();
        let is_copy = knows.as_ref().is_some_and(Knows::is_copy);
        let is_alone_without = !is_copy && !machine.keys().contains(&asked.full);
        let is_of_here = |why: &str| why.contains("the budget that is here now does not have it");
        if is_alone_without && matches!(&told, Told::Refused(_, why) if is_of_here(why)) {
            // It says so of the file that it has alone, and nothing of any other one.
            told = Told::Nothing;
        }
        let has_a_row = knows.is_some_and(|knows| knows.queue.contains_key(&asked.full));
        asked.sent[sent].is_of_the_log = !has_a_row;
        asked.sent[sent].is_made_alone = !is_copy && !has_a_row;
        if let Some(answer) = answer.filter(|_| matches!(told, Told::Saved | Told::Queued)) {
            // It may have come to another file than the one that was there when it was asked.
            let budget = self.histories.get(&answer.history).cloned();
            if budget.is_none() {
                holds_nothing("an answer is of a budget that nobody saw on that machine");
            }
            asked.sent[sent].budget = budget;
            answer.history.clone_into(&mut asked.sent[sent].history);
        }
        let did = answer.map(|one| one.body["did"].clone());
        self.net.note(format!("{}: {told:?} {did:?}", asked.key));
        asked.sent[sent].until = Some(self.machines[asked.who].clock.now().today);
        asked.sent[sent].told = Some((at, told));
        asked.sent[sent].answer = answer.map(|one| one.body.clone());
    }

    async fn does(&mut self, step: &Step) -> Result<(), Failure> {
        match *step {
            Step::Write {
                on,
                what,
                ref rolls,
                waits,
                based_on,
            } => self.writes(on, what, rolls, waits, based_on).await?,
            Step::Again { before, waits } => {
                let last = self.ledger.asked.len().checked_sub(1 + usize::from(before));
                if let Some(which) = last {
                    self.sends(which, waits).await?;
                }
            }
            Step::Fault { on, kind, fate } => self.net.fault(on, kind, fate),
            Step::Way { on, way } => self.net.way(on, way),
            Step::Cut { on } => self.net.cut(on),
            Step::Wait(more) => sleep(Duration::from_millis(more)).await,
            Step::Days { days, slept } => {
                for machine in &mut self.machines {
                    machine.days_go_by(days, slept);
                }
                // Kanz looks at the day now and then.
                sleep(Duration::from_secs(25)).await;
            }
            Step::Stop { who, back } => {
                if self.machines[who].runs() {
                    self.machines[who].stop().await;
                    self.back[who] = Some(back);
                }
            }
            Step::Kill { who, back } => {
                self.back_at_the_trap = back;
                self.machines[who].kill();
            }
            Step::KillAt { who, step, back } => {
                self.back_at_the_trap = back;
                self.net.sets_a_trap(who, step);
            }
            Step::SyncNow { on } => self.syncs_now(on).await,
            Step::LoseBudget { on, how } => self.loses_its_budget(on, how).await,
            Step::Block { on, what } => self.block(on, what),
            Step::Damage { who, what } => {
                self.mends(who);
                match what {
                    Some(Damage::Last) => self.damages(who),
                    Some(Damage::Next) => self.net.damages_the_next(who),
                    None => {}
                }
            }
            Step::Disconnect {
                on,
                even_if_queued,
                beside,
            } => self.leaves(on, even_if_queued, beside).await,
            Step::Settle {
                on,
                which,
                keeps,
                looked,
                beside,
            } => self.settles(on, which, keeps, looked, beside).await?,
            Step::Look { on } => {
                let looks = self.machines[on].asks(
                    Method::GET,
                    "/v1/snapshot".to_owned(),
                    None,
                    Value::Null,
                );
                self.net.is_looking(tokio::spawn(looks));
            }
            Step::LookAlong { on, times } => {
                let looker = self.machines[on].looker();
                self.net.looks_along(on, looker, times);
            }
            Step::Connect {
                on,
                to,
                replace,
                beside,
            } => self.connects(on, to, replace, beside).await,
            Step::BackUp { who } => {
                let machine = &self.machines[who];
                machine
                    .ask(Method::POST, "/v1/admin/backups", Value::Null)
                    .await;
            }
            Step::Restore {
                who,
                which,
                is_spoilt,
            } => self.restores(who, which, is_spoilt).await,
            Step::NewMain { from } => self.has_a_new_main(from).await,
            Step::Promote { on, goes_back } => self.is_promoted(on, goes_back).await,
            Step::Revoke { on } => self.revokes(on).await,
            Step::Clock { who, days } => {
                self.machines[who].is_wrong_by(days);
                self.net.is_done("a clock is wrong");
            }
        }
        Ok(())
    }

    /// What is on the screen of a machine.
    async fn looks(&mut self, on: usize) -> Option<Arc<Screen>> {
        let machine = &self.machines[on];
        let answer = machine.get("/v1/snapshot").await?;
        if answer.status != 200 {
            return None;
        }
        let snapshot: Snapshot = serde_json::from_value(answer.body["snapshot"].clone()).unwrap();
        snapshot.settings.as_ref()?;
        let version = snapshot.version;
        let file = machine.file_of(version);
        // Somebody may have spoilt the file since, or it is not served any more.
        let sql = open_reader(&file).ok()?;
        let numbers = |table: &str| {
            let sql = sql.prepare(&format!("SELECT id FROM {table} ORDER BY id DESC"));
            let mut sql = sql.ok()?;
            let all = sql.query_map([], |row| row.get(0)).ok()?;
            all.collect::<Result<Vec<Id>, _>>().ok()
        };
        let numbers = [
            ("transactions", numbers("transactions")?),
            ("changes", numbers("changes")?),
        ];
        let (stamps, mut more) = has(&file)?;
        let is_of_an_offline_file = file != machine.path();
        let last = match more.version {
            // Nothing was made on it yet.
            None if is_of_an_offline_file => version,
            None => stamps.len() as u64,
            Some(last) => last,
        };
        if last != version {
            // Something came since, and the numbers are newer than what is on the screen.
            return Box::pin(self.looks(on)).await;
        }
        self.net
            .note(format!("{} looks at version {version}", NAMES[on]));
        if is_of_an_offline_file {
            self.net.is_done("somebody looks at an offline.db");
        }
        let queue = machine
            .knows()
            .map_or_else(BTreeMap::new, |knows| knows.queue);
        for (key, row) in queue {
            if row.waits() {
                more.waited.insert(key.clone());
            }
            more.rows.insert(key, row.id);
        }
        self.looks[on].push(Look {
            version,
            opened: answer.opened,
            stamps: stamps.into(),
            more: Arc::new(more),
        });
        self.shows_what_waits(on, is_of_an_offline_file);
        let screen = Arc::new(Screen {
            budget: Arc::new(Budget::from(snapshot)),
            today: answer.body["today"].as_str().unwrap().parse().unwrap(),
            numbers: numbers.into(),
        });
        self.screens[on] = Some(Arc::clone(&screen));
        Some(screen)
    }

    /// R2 and R46: what waits on a copy is in the budget that it shows.
    fn shows_what_waits(&mut self, on: usize, is_of_an_offline_file: bool) {
        let (folder, look) = (
            self.machines[on].folder.path(),
            self.looks[on].last().unwrap(),
        );
        let over = self.machines[on].keys();
        let wrong = match is_of_an_offline_file {
            true => {
                self.lacks[on] = Lacks::default();
                lacks_nothing(folder, on, look, &over, &self.ledger.asked)
            }
            false => {
                let since = self.net.is_alone_since(on);
                self.lacks[on].is_too_long(since, look, &over)
            }
        };
        let Some(wrong) = wrong else { return };
        if self.had_a_block[on] {
            // There was no room for it, or `queue.db` could not be read.
            holds_nothing(
                "something was in the way, and what waits is not in the budget that is shown",
            );
            return;
        }
        let what = format!("{} shows version {}, and {wrong}", NAMES[on], look.version);
        self.net.fails(Failure::of(
            "what waits is in the budget that is shown",
            what,
        ));
    }

    async fn writes(
        &mut self,
        on: usize,
        what: &'static str,
        rolls: &[u8],
        waits: Waits,
        based_on: Option<u8>,
    ) -> Result<(), Failure> {
        // Nobody waits for a new look before they click on what they see.
        let sees = self.screens[on].clone();
        let sees = sees.filter(|_| based_on.is_some() && self.net.is_in_any_order());
        let screen = match sees {
            Some(screen) => Some(screen),
            None => self.looks(on).await,
        };
        let (Some(screen), Some(knows)) = (screen, self.machines[on].knows()) else {
            self.net.note("nothing to write on");
            return Ok(());
        };
        let all = operations();
        let operation = all.into_iter().find(|one| one.name() == what).unwrap();
        let mut input = Inputs::new(&*screen, rolls).of(operation.name());
        let means = named(&input);
        let whole = input.clone();
        let path = address_of(operation, &mut input);
        let key = format!("w{}", self.ledger.asked.len());
        input["idempotency_key"] = json!(key);
        input["reason"] = json!(key);
        let looks = &self.looks[on];
        let last = looks.len() - 1;
        let look = looks[last.saturating_sub(based_on.unwrap_or(0).into())].clone();
        if based_on.is_some() {
            input["based_on"] = json!(look.version);
        }
        self.net
            .note(format!("{key}: {} {path} {input}", operation.name()));
        self.ledger.asked.push(Asked {
            full: format!("{}/{key}", knows.name),
            machine: knows.name,
            key,
            who: on,
            name: operation.name(),
            method: method(operation),
            path,
            body: input,
            input: whole,
            means,
            screen: looks[last].clone(),
            look,
            says_it: based_on.is_some(),
            sent: Vec::new(),
        });
        self.sends(self.ledger.asked.len() - 1, waits).await
    }

    async fn sends(&mut self, which: usize, waits: Waits) -> Result<(), Failure> {
        let asked = &self.ledger.asked[which];
        let machine = &self.machines[asked.who];
        let Some(knows) = machine.knows().filter(|_| machine.runs()) else {
            return Ok(());
        };
        if knows.name != asked.machine {
            // It is another computer by now, and nobody there knows of it.
            return Ok(());
        }
        self.writes += 1;
        let (clock, is_copy) = (machine.clock.now(), knows.is_copy());
        let (day, now) = (clock.today, clock.at);
        let had_it = !asked.sent.is_empty() && machine.keys().contains(&asked.full);
        let opened = asked.says_it.then(|| asked.look.opened.clone());
        let shown = shown_by(machine.folder.path());
        let answer = machine.asks(
            asked.method.clone(),
            asked.path.clone(),
            opened,
            asked.body.clone(),
        );
        let mut answer = tokio::spawn(answer);
        let (at, since) = (self.tick(), self.net.elapsed());
        let all = &mut self.ledger.asked[which].sent;
        let sent = all.len();
        all.push(Sent {
            at,
            since,
            budget: knows.budget,
            came_to: knows.history.clone(),
            history: knows.history,
            replaced: knows.replaced,
            had_it,
            is_copy,
            shown,
            was_replaced: !is_copy && knows.seen > knows.replaced,
            day,
            until: None,
            now,
            told: None,
            answer: None,
            is_of_the_log: false,
            is_made_alone: false,
        });
        let long = match waits {
            Waits::Beside => {
                self.waiting.push(Waiting {
                    asked: which,
                    sent,
                    answer,
                });
                return Ok(());
            }
            Waits::ToTheEnd => LONGEST,
            Waits::Until(long) => Duration::from_millis(long),
        };
        match tokio::time::timeout(long, &mut answer).await {
            Ok(answer) => {
                self.hears(which, sent, answer.unwrap_or(None).as_ref());
                if sent == 0 {
                    self.is_rightly_not_done(which, true)?;
                }
            }
            Err(_) if waits == Waits::ToTheEnd => return Err(self.nobody_answers(which)),
            Err(_) => {
                answer.abort();
                self.hears(which, sent, None);
            }
        }
        Ok(())
    }

    /// Whoever is told that there was nothing to do has what they asked for, and what is refused cannot be done.
    /// This is for the first time that it was asked, and somebody may have waited for the answer until now.
    fn is_rightly_not_done(&self, which: usize, has_waited: bool) -> Result<(), Failure> {
        let asked = &self.ledger.asked[which];
        let first = &asked.sent[0];
        let (code, rule) = match first.told.as_ref() {
            Some((_, Told::NothingToDo)) => (Code::NothingToDo, "nothing to do"),
            // Kanz was told to stop, or the network said it in the place of a main server.
            Some((_, Told::Refused(_, why)))
                if why.contains("Kanz stops") || why.contains(MADE_UP) =>
            {
                return Ok(());
            }
            // R19: it was made on a day that its main server does not take.
            Some((_, Told::Refused(_, why)))
                if why.contains("The clock of one of the two is wrong") =>
            {
                holds_nothing("a change of a wrong day was refused");
                return Ok(());
            }
            // The file is older than the one that they had in front of them, and that is what it says.
            Some((_, Told::Refused(Code::InvalidInput, why)))
                if why.contains("based_on is")
                    && asked.body["based_on"].as_u64()
                        > Some(version_of(self.machines[asked.who].folder.path())) =>
            {
                return Ok(());
            }
            // Its main server has another day than this machine, and the interest since that one is left out (R32).
            Some((_, Told::Refused(Code::Differs, why)))
                if why.contains("without the interest added since") =>
            {
                holds_nothing("a balance without the interest that was added since");
                return Ok(());
            }
            // The others say something of the machine, of the key or of another version.
            Some((_, Told::Refused(code, why))) if is_of_the_budget(*code) => {
                if why.contains("This interest is not final") {
                    // Only an `offline.db` says so, and it is asked here as if it was a budget like any other.
                    holds_nothing("interest that is not final cannot be changed");
                    return Ok(());
                }
                (*code, "what is refused cannot be done")
            }
            _ => return Ok(()),
        };
        let machine = &self.machines[asked.who];
        if !machine.runs() {
            holds_nothing("a machine that said no does not run any more");
            return Ok(());
        }
        let folder = machine.folder.path();
        let (before, now) = (first.shown, shown_by(folder));
        let is_of_two = [before, now].iter().any(|(file, ..)| *file == OFFLINE_FILE);
        // A copy that had nothing to send says so of the budget it has. The log can come right after that.
        let is_by_itself = first.is_copy && self.net.elapsed() == first.since;
        let is_another = is_of_two || !has_waited || is_by_itself || code != Code::NothingToDo;
        if before != now && is_another {
            holds_nothing("another budget is shown than the one that said no");
            return Ok(());
        }
        let now = machine.clock.now();
        // R19: a copy whose clock is far from the one of its main server plans on the day of that one.
        let heard = self.net.heard_days();
        let heard = heard.iter().rfind(|(who, ..)| *who == asked.who);
        let heard = heard.map(|(.., day)| *day);
        let heard = heard.filter(|day| days(*day, now.today) > 2);
        let mut wrong = None;
        let asked_on = (first.day != now.today).then_some(first.day);
        for today in [Some(now.today), heard, asked_on].into_iter().flatten() {
            let ended = Ended::at_once(folder, asked.who, Now { today, ..now }, asked, code);
            if ended.is_none() {
                holds_nothing("the budget that said no cannot be read");
            }
            wrong = ended.and_then(|ended| ended.is_wrong(asked));
            if wrong.is_none() {
                break;
            }
        }
        match wrong {
            None => Ok(()),
            Some(wrong) => {
                let what = format!("{asked} {wrong}");
                Err(Failure::of(rule, what))
            }
        }
    }

    fn nobody_answers(&self, which: usize) -> Failure {
        let what = format!("nobody answered {}", self.ledger.asked[which].key);
        Failure::of("nobody waits for ever", what)
    }
}

/// What a person does at the machines.
impl World {
    async fn connects(&mut self, on: usize, to: usize, replace: bool, beside: bool) {
        self.joins_no_more(on).await;
        if !self.machines[on].runs() || !self.machines[to].runs() {
            return;
        }
        let since = self.tick();
        let token = new_device_token();
        let added = json!({"name": NAMES[on], "token_hash": token_hash(&token)});
        let answer = self.machines[to].ask(Method::POST, "/v1/admin/devices", added);
        if answer.await.is_none_or(|answer| answer.status != 200) {
            return;
        }
        let file = self.files.path().join(format!("{}.kanz", NAMES[on]));
        let written = json!({
            "kanz": "device", "name": NAMES[on], "address": address(to), "token": token,
        });
        std::fs::write(&file, written.to_string()).unwrap();
        let by = match replace {
            true => By::Choice,
            false => By::Joining,
        };
        self.is_about_to(on, by);
        let input = json!({"file": file, "replace": replace});
        let path = "/v1/sync/main".to_owned();
        let answer = self.machines[on].asks(Method::PUT, path, None, input);
        self.joining.push(Joins {
            on,
            since: Some(since),
            what: format!("{} joins {}", NAMES[on], NAMES[to]),
            lists: self.machines[on].lists(),
            answer: tokio::spawn(answer),
        });
        if !beside {
            self.joins_no_more(on).await;
        }
    }

    async fn leaves(&mut self, on: usize, even_if_queued: bool, beside: bool) {
        self.joins_no_more(on).await;
        let input = json!({"even_if_queued": even_if_queued});
        let path = "/v1/sync/main".to_owned();
        let answer = self.machines[on].asks(Method::DELETE, path, None, input);
        self.joining.push(Joins {
            on,
            since: None,
            what: format!("{} leaves", NAMES[on]),
            lists: self.machines[on].lists(),
            answer: tokio::spawn(answer),
        });
        if !beside {
            self.joins_no_more(on).await;
        }
    }

    async fn syncs_now(&self, on: usize) {
        self.machines[on]
            .ask(Method::POST, "/v1/sync/now", Value::Null)
            .await;
    }

    async fn revokes(&mut self, on: usize) {
        self.causes.push((Cause::Revoked(on), self.tick()));
        for main in [MAIN, OTHER] {
            let machine = &self.machines[main];
            let Some(all) = machine.get("/v1/admin/devices").await else {
                continue;
            };
            for device in all.body["devices"].as_array().into_iter().flatten() {
                if device["name"] == NAMES[on] && device["revoked"].is_null() {
                    let path = format!("/v1/admin/devices/{}", device["id"]);
                    machine.ask(Method::DELETE, &path, Value::Null).await;
                    self.net.is_done("a device is revoked");
                }
            }
        }
    }

    async fn loses_its_budget(&mut self, on: usize, how: Loss) {
        let machine = &self.machines[on];
        let path = machine.path();
        let Some(main) = machine.knows().and_then(|knows| knows.main) else {
            return;
        };
        let older = self.machines[MAIN].backups().pop();
        if how == Loss::Older && (main != address(MAIN) || older.is_none()) {
            return;
        }
        let was_on = machine.runs();
        if how != (Loss::Spoilt { live: true }) {
            self.machines[on].stop().await;
        }
        self.net.note(format!("{} loses kanz.db", NAMES[on]));
        self.net.is_done("a copy loses its budget");
        self.lost[on] += 1;
        match how {
            Loss::Gone => kanz_store::remove_whole(&path).unwrap(),
            Loss::Spoilt { .. } => spoil(&path),
            Loss::Older => {
                self.net.may_go_back(on);
                kanz_store::remove_whole(&path).unwrap();
                std::fs::copy(older.unwrap(), &path).unwrap();
            }
        }
        if was_on && !self.machines[on].runs() {
            self.back[on] = Some(0);
        }
    }

    /// Puts something in the way of a machine that runs, or takes all of it away.
    fn block(&mut self, on: usize, what: Option<Block>) {
        let machine = &self.machines[on];
        let coming = kanz_store::coming_file(&machine.path());
        let queue = machine.path().with_file_name("queue.db");
        let offline = offline_file(&machine.path());
        for one in [&coming, &offline] {
            if one.is_dir() {
                std::fs::remove_dir_all(one).unwrap();
            }
        }
        if queue.exists() {
            Connection::open(&queue)
                .unwrap()
                .execute_batch(UNBLOCKED)
                .unwrap();
            if let Some(name) = machine.is_hidden() {
                let back = format!("ALTER TABLE {name} RENAME TO machine");
                Connection::open(&queue)
                    .unwrap()
                    .execute_batch(&back)
                    .unwrap();
            }
        }
        if !machine.runs() {
            return;
        }
        self.had_a_block[on] |= what.is_some();
        if what.is_some() {
            self.net.is_done("something is in the way of a machine");
        }
        match what {
            None => {}
            Some(Block::Coming) if coming.exists() => {}
            // The one that is shown is in nobody's way.
            Some(Block::Offline) if offline.exists() => {}
            Some(Block::Offline) => std::fs::create_dir_all(offline.join("x")).unwrap(),
            Some(Block::Coming) => std::fs::create_dir_all(coming.join("x")).unwrap(),
            Some(Block::Writing) => {
                Connection::open(&queue)
                    .unwrap()
                    .execute_batch(BLOCKED)
                    .unwrap();
            }
            Some(Block::Reading) => {
                let hide = "ALTER TABLE machine RENAME TO hidden_machine";
                Connection::open(&queue)
                    .unwrap()
                    .execute_batch(hide)
                    .unwrap();
            }
        }
    }

    /// The effect of the last change that has one cannot be read any more.
    fn damages(&mut self, who: usize) {
        let version = damage(&self.machines[who].path());
        self.net
            .note(format!("{} cannot read version {}", NAMES[who], version.0));
        self.net.is_done("a main server cannot read a change");
        self.net.is_damaged(version);
    }

    fn mends(&mut self, who: usize) {
        if let Some((version, effect)) = self.net.is_mended() {
            let sql = Connection::open(self.machines[who].path()).unwrap();
            mend(&sql, version, &effect);
        }
    }

    /// Brings a budget somewhere else. Nothing when it cannot be read.
    fn brings(&mut self, from: &std::path::Path) -> Option<PathBuf> {
        let name = format!("brought-{}.db", self.tick());
        let to = self.files.path().join(name);
        kanz_store::copy_file(from, &to).ok()?;
        Some(to)
    }

    async fn restores(&mut self, who: usize, which: u8, is_spoilt: bool) {
        if who == MAIN {
            self.mends(MAIN);
        }
        self.joins_no_more(who).await;
        let backups = self.machines[who].backups();
        let Some(last) = backups.len().checked_sub(1) else {
            return;
        };
        if !self.machines[who].runs() {
            return;
        }
        let Some(backup) = self.brings(&backups[last.min(which.into())]) else {
            return;
        };
        self.machines[who].stop().await;
        self.goes_back_to(who, backup, is_spoilt).await;
    }

    /// The same on a machine that is off.
    async fn goes_back_to(&mut self, who: usize, backup: PathBuf, is_spoilt: bool) {
        self.is_about_to(who, By::Backup);
        let knows = self.machines[who].knows().unwrap();
        // It is refused then, and the budget has to be there still.
        let is_refused = knows.is_copy() || knows.seen > knows.replaced;
        if is_spoilt && !is_refused {
            let path = self.machines[who].path();
            self.spoilt[who] = Some(std::fs::read(&path).unwrap());
            spoil(&path);
        }
        self.restoring[who] = Some(backup);
        self.starts(who).await;
    }

    /// A person makes a copy the main server, while the one before is there or lost. One that is a main server
    /// already stays what it is.
    async fn is_promoted(&mut self, on: usize, goes_back: bool) {
        self.joins_no_more(on).await;
        let is_one = |knows: &Knows| !knows.is_copy() && knows.seen <= knows.replaced;
        let knows = self.machines[on].knows();
        if !self.machines[on].runs() || knows.as_ref().is_none_or(is_one) {
            return;
        }
        self.machines[on].stop().await;
        // What is in its way is taken away first.
        self.block(on, None);
        let told = self.machines[on].takes_over(goes_back);
        self.net
            .note(format!("{} is promoted: {told:?}", NAMES[on]));
        if told.is_ok() {
            self.net.is_done("a copy is promoted");
        }
        // One of the budget that the copy had before it joined is no way back.
        let is_of_this_one = |backup: &PathBuf| {
            let identity = "SELECT identity FROM budget";
            let read = |sql: Connection| sql.query_row(identity, [], |row| row.get(0)).ok();
            let of: Option<String> = open_reader(backup).ok().and_then(read);
            of.is_some() && of == knows.as_ref().and_then(|knows| knows.budget.clone())
        };
        let last = self.machines[on].backups().into_iter().find(is_of_this_one);
        let last = last.filter(|_| goes_back);
        if let Some(backup) = last.and_then(|last| self.brings(&last)) {
            self.goes_back_to(on, backup, false).await;
            return;
        }
        self.starts(on).await;
    }

    async fn has_a_new_main(&mut self, from: Brought) {
        self.mends(MAIN);
        let main = &self.machines[MAIN];
        let knows = main.knows().unwrap();
        let from = match from {
            Brought::Budget => Some(main.path()),
            Brought::Backup(which) => {
                let all = main.backups();
                let last = all.len().checked_sub(1);
                last.map(|last| all[last.min(which.into())].clone())
            }
            Brought::Copy(on) => {
                let copy = &self.machines[on];
                let is_the_same = copy.knows().is_some_and(|one| one.budget == knows.budget);
                (is_the_same && !copy.stamps().is_empty()).then(|| copy.path())
            }
        };
        let Some(from) = from else { return };
        let Some(backup) = self.brings(&from) else {
            return;
        };
        self.causes.push((Cause::IsNew(MAIN), self.tick()));
        self.is_about_to(MAIN, By::Backup);
        self.net.note("the main server is lost for good");
        self.net.is_done("there is a new main server");
        self.machines[MAIN].kill();
        self.takes_the_killed();
        self.back[MAIN] = None;
        self.machines[MAIN].is_new();
        self.net.may_go_back(MAIN);
        self.restoring[MAIN] = Some(backup);
        self.starts(MAIN).await;
    }
}

/// `queue.db` cannot be written any more, as on a disk that fails.
const BLOCKED: &str = "
    CREATE TRIGGER blocked_machine BEFORE UPDATE ON machine
    BEGIN SELECT RAISE(ABORT, 'the disk failed'); END;
    CREATE TRIGGER blocked_queue BEFORE INSERT ON queue
    BEGIN SELECT RAISE(ABORT, 'the disk failed'); END;";

/// The same, once a change is in `kanz.db` and its row is to say so.
pub const BLOCKED_ENDS: &str = "
    CREATE TRIGGER blocked_ends BEFORE UPDATE OF version ON queue WHEN new.version IS NOT NULL
    BEGIN SELECT RAISE(ABORT, 'the disk failed'); END;";

const UNBLOCKED: &str = "
    DROP TRIGGER IF EXISTS blocked_ends;
    DROP TRIGGER IF EXISTS blocked_machine;
    DROP TRIGGER IF EXISTS blocked_queue;";

/// Whether a refusal says something of what is in the budget.
fn is_of_the_budget(code: Code) -> bool {
    matches!(
        code,
        Code::InvalidInput
            | Code::NotFound
            | Code::Ambiguous
            | Code::Refused
            | Code::Differs
            | Code::NeedsChoice
    )
}

/// The keys in a list of changes, each with its state.
fn rows_of(list: &std::path::Path) -> Vec<(String, String)> {
    let sql = open_reader(list).unwrap();
    let mut all = sql
        .prepare("SELECT key, state FROM queue ORDER BY id")
        .unwrap();
    let all = all
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    all.map(Result::unwrap).collect()
}

/// Whether a list of changes has one that waits or that is not settled.
fn has_something_to_do(list: &std::path::Path) -> bool {
    let sql = open_reader(list).unwrap();
    let says = "SELECT count(*) FROM queue WHERE state IN ('queued', 'sent', 'conflict')";
    sql.query_row(says, [], |row| row.get::<_, i64>(0)).unwrap() > 0
}

/// Nothing of the file can be read any more.
fn spoil(path: &std::path::Path) {
    use std::io::Write;
    let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(path) else {
        return;
    };
    let length = usize::try_from(file.metadata().unwrap().len()).unwrap();
    file.write_all(&vec![0x55; length]).unwrap();
}

/// The end of a run.
impl World {
    /// The main server and its copies.
    fn all(&self) -> impl Iterator<Item = usize> + use<> {
        std::iter::once(MAIN).chain(self.copies.iter().copied())
    }

    /// Everything is well again. After a while all have the same.
    async fn ends(&mut self) -> Result<(), Failure> {
        self.net.note("-- the end");
        self.net.is_good();
        self.mends(MAIN);
        self.takes_the_killed();
        self.back = self.back.map(|back| back.map(|_| 0));
        self.goes_on().await?;
        for on in self.copies {
            self.block(*on, None);
        }
        self.net.nothing_is_late().await;
        for on in 0..MACHINES {
            self.joins_no_more(on).await;
        }
        self.notes_the_counts();
        self.counts_are_given()?;
        // Whoever took the place of another one tells it, and that one stops. Before that nobody can see which of
        // the two goes on.
        sleep(Duration::from_secs(25)).await;
        let main = self.main_in_the_end().await;
        // Somebody looks at it. The interest of the months that a clock went on by comes with that, and nobody else
        // may have asked for anything since.
        self.machines[main].get("/v1/snapshot").await;
        // It makes what is kept at once. The others settle once they have all of it.
        while self.settles_the_next(main).await? {}
        for on in self.all() {
            if on != main {
                self.has_it_all(on, main).await?;
            }
        }
        self.is_answered().await?;
        // The last answers may have changed something.
        for on in self.all() {
            if on != main {
                self.has_it_all(on, main).await?;
            }
        }
        self.notes_the_counts();
        self.counts_are_given()?;
        if let Some(failure) = self.net.is_wrong() {
            return Err(failure);
        }
        self.judges()?;
        // As above, for the main server of the other budget.
        for machine in self.machines.iter().filter(|machine| machine.runs()) {
            machine.get("/v1/snapshot").await;
        }
        let logs: Vec<_> = self.machines.iter().map(Machine::log).collect();
        for on in 0..MACHINES {
            let machine = &self.machines[on];
            if !machine.runs() {
                continue;
            }
            let check = machine.ask(Method::POST, "/v1/admin/check", Value::Null);
            let check = check.await.unwrap();
            if check.body["fine"] != true {
                let what = format!("{}: {}", NAMES[on], check.body);
                return Err(Failure::of("check finds nothing", what));
            }
            if on != OTHER {
                same(on, &logs[main], &logs[on])?;
            }
            // R48: nothing waits any more, so everybody is shown what the main server has.
            let shows = machine.get("/v1/snapshot").await.unwrap();
            let version = shows.body["snapshot"]["version"].as_u64();
            let is_there = offline_file(&machine.path()).exists();
            if is_there || version != Some(logs[on].len() as u64) {
                let what = format!(
                    "{} shows version {version:?} of {}, and there is an `offline.db`: {is_there}",
                    NAMES[on],
                    logs[on].len()
                );
                return Err(Failure::of("an offline.db goes when nothing waits", what));
            }
        }
        let knows: Vec<_> = self.machines.iter().map(Machine::knows).collect();
        self.ledger.made_on = self.net.made_on();
        self.ledger.noted = self.net.noted();
        self.ledger.heard_days = self.net.heard_days();
        for who in [main, OTHER] {
            if self.machines[who].runs() {
                let budget = knows[who].as_ref().unwrap().budget.clone().unwrap();
                let log = &logs[who];
                self.ledger.holds(&Final { budget, who, log }, &knows)?;
                for _ in 0..self.ledger.of_temporary_numbers(log) {
                    self.net
                        .is_done("a change is made for what had a temporary number");
                }
            } else if let Some(knows) = &knows[who]
                && let mut sent = self.ledger.asked.iter().flat_map(|asked| &asked.sent)
                && sent.any(|one| one.budget.is_some() && one.budget == knows.budget)
            {
                holds_nothing(format!("{} does not run in the end", NAMES[who]));
            }
        }
        self.false_alarm.take().map_or(Ok(()), Err)
    }

    /// A main server gives its budget a higher count when a person makes it that, and when it stays that beside
    /// another one (R40).
    fn notes_the_counts(&mut self) {
        for (budget, count) in self.net.given() {
            let given = self.counts.entry(budget).or_default();
            *given = count.max(*given);
        }
    }

    /// R40 to R42: a machine knows of no count for its budget that nobody ever gave. A main server that
    /// hears of one stops for nothing.
    fn counts_are_given(&self) -> Result<(), Failure> {
        for (who, machine) in self.machines.iter().enumerate() {
            let Some(knows) = machine.knows() else {
                continue;
            };
            let Some(budget) = &knows.budget else {
                continue;
            };
            let given = self.counts.get(budget).copied().unwrap_or(0);
            if knows.seen > given {
                let what = format!(
                    "{} heard that its budget was replaced {} times. It was {given} times",
                    NAMES[who], knows.seen
                );
                return Err(Failure::of("a count is of one budget", what));
            }
        }
        Ok(())
    }

    /// The machine that the others connect to in the end: the one with the highest count, as a person
    /// would find out. A copy that has it takes the place of its main server, and so does one that was
    /// stopped when nobody else has the budget.
    async fn main_in_the_end(&mut self) -> usize {
        let count = |who: &usize| {
            let machine = &self.machines[*who];
            let knows = machine.knows()?;
            let is_it = knows.budget.as_ref() == Some(&self.budget) && !machine.stamps().is_empty();
            // One that was told of a higher count makes no change any more. When the machine that told it is gone, no
            // other one has a count that it would follow (#253), so that one is made the main server again.
            let is_current = knows.is_copy() || knows.seen <= knows.replaced;
            is_it.then_some((knows.seen, is_current, !knows.is_copy(), MACHINES - who))
        };
        let best = self.all().filter(|who| count(who).is_some());
        let Some(main) = best.max_by_key(count) else {
            self.has_a_new_main(Brought::Budget).await;
            return MAIN;
        };
        let (_, is_current, is_a_main, _) = count(&main).unwrap();
        if !(is_current && is_a_main) {
            self.net.is_done("a machine is promoted");
            self.machines[main].stop().await;
            let told = self.machines[main].takes_over(false);
            told.unwrap_or_else(|problem| panic!("{}: {problem}", NAMES[main]));
            self.starts(main).await;
        }
        self.net
            .note(format!("{} is the main server in the end", NAMES[main]));
        main
    }

    /// Nobody waits for ever.
    async fn is_answered(&mut self) -> Result<(), Failure> {
        for mut one in std::mem::take(&mut self.waiting) {
            match tokio::time::timeout(LONGEST, &mut one.answer).await {
                Ok(answer) => {
                    self.hears(one.asked, one.sent, answer.unwrap_or(None).as_ref());
                    if one.sent == 0 {
                        self.is_rightly_not_done(one.asked, false)?;
                    }
                }
                Err(_) => return Err(self.nobody_answers(one.asked)),
            }
        }
        for mut one in self.net.looking() {
            if tokio::time::timeout(LONGEST, &mut one).await.is_err() {
                return Err(Failure::of(
                    "nobody waits for ever",
                    "nobody shows the budget",
                ));
            }
        }
        Ok(())
    }

    /// Waits until a machine is a copy that has all of the main server. A person connects it again when
    /// it says so.
    async fn has_it_all(&mut self, on: usize, main: usize) -> Result<(), Failure> {
        let mut begun = Instant::now();
        let mut joins = 0;
        let mut needs = None;
        loop {
            let sync = self.machines[on].get("/v1/sync").await.unwrap().body;
            self.judges()?;
            let follows = self.machines[on].knows().and_then(|knows| knows.main);
            let asks = ["revoked", "replaced", "other_budget"].map(Value::from);
            let (here, there) = (self.machines[on].stamps(), self.machines[main].stamps());
            if follows != Some(address(main)) || asks.contains(&sync["reason"]) {
                joins += 1;
                if joins > 3 {
                    let what = format!("{} cannot join: {sync}", NAMES[on]);
                    return Err(Failure::of("it ends", what));
                }
                if joins > 1 {
                    // A budget that could not be opened is tried again every 20 seconds, and nothing joins before.
                    tokio::time::sleep(Duration::from_secs(21)).await;
                }
                self.connects(on, main, true, false).await;
                begun = Instant::now();
                continue;
            }
            if sync["state"] == "connected" && sync["queued"] == 0 && here == there {
                // What is kept goes to the queue again.
                match self.settles_the_next(on).await? {
                    true => continue,
                    false => return Ok(()),
                }
            }
            if begun.elapsed() > LONGEST {
                let (here, there) = (here.len(), there.len());
                let what = format!(
                    "{} is still at version {here} of {there}: {sync}",
                    NAMES[on]
                );
                return Err(Failure::of("it ends", what));
            }
            if sync["state"] == "needs_attention" {
                // What was wrong is repaired. It tries again every 30 seconds.
                let since: &mut Instant = needs.get_or_insert_with(Instant::now);
                if since.elapsed() > Duration::from_secs(40) {
                    let reason = &sync["reason"];
                    // A budget that was lost is not asked for again when the main server made the file for
                    // nothing, or when it was lost twice in a day. Neither is one that was damaged there.
                    let is_lost = reason == "unable" && self.lost[on] > 0;
                    if !is_lost && reason != "damaged" {
                        let what = format!("{} waits for somebody: {sync}", NAMES[on]);
                        return Err(Failure::of("it tries again by itself", what));
                    }
                    self.syncs_now(on).await;
                }
            } else {
                needs = None;
            }
            sleep(Duration::from_millis(300)).await;
        }
    }
}

/// The same budget and the same stamps.
fn same(on: usize, main: &[Logged], copy: &[Logged]) -> Result<(), Failure> {
    let written = |one: Option<&Logged>| one.map(|one| serde_json::to_string(one).unwrap());
    for at in 0..main.len().max(copy.len()) {
        let (there, here) = (written(main.get(at)), written(copy.get(at)));
        if there != here {
            let what = format!(
                "{} has {here:?} where the main server has {there:?}",
                NAMES[on]
            );
            return Err(Failure::of("all have the same", what));
        }
    }
    Ok(())
}
