//! A copy that works without its main server. What it changes then is queued and made on `offline.db`,
//! which is `kanz.db` with all that waits made on it (R2, R20 to R22, R33 and R47 in
//! `docs/architecture/sync.md`). `kanz-api` says which of the two is served.
//!
//! **What is in the file depends on `kanz.db`, on the queue and on the day, and on nothing else.** So it is
//! the same whenever it is made again. Whatever else a change there needs has to be in the queue, and the
//! budget adds what is due at one place only: before a change and after it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use kanz_core::{Change, Entity, Id, made};
use kanz_ops::{Code, Plan, Problem, is_a_version, number_by_kind};
use kanz_store::{
    Given, Kept, Made, MadeOn, Numbered, Numbers, QueueRow, REAL_NUMBERS_END, Real, Store,
    StoreError, log, step,
};
use rusqlite::Connection;
use serde_json::Value;

use crate::commands::{Caller, Way, Worked, Write, held, to_value};
use crate::compare::{Compared, Tried, newest_first, uses};
use crate::error::{not_changed, not_queued};
use crate::numbers::{renumber, temporary_numbers};
use crate::queue::{Asked, no_main_server, only_queued};
use crate::{Answered, Commands, Envelope, Now, Operation, WriteResult, problem};

/// What there is more of an `offline.db` than of the budget of this machine.
///
/// Whoever has its store may read `kanz.db` through [`Commands::in_kanz_db`], and never while it has the
/// machine: the log has a change in the file before the memory, and takes the machine in between.
pub(crate) struct Offline {
    /// `kanz.db`, as the main server has it. The log goes on there, and what waits is sent from there.
    pub(crate) confirmed: Arc<Commands>,
    /// The version of `kanz.db` that this file was made from (R49).
    made_from: u64,
    /// The version it had before anything was made on it.
    began: u64,
    /// Something in the queue could not be made here, as on a full disk.
    is_behind: AtomicBool,
    /// How often something was queued again before this file was made. What came after is not in it.
    let_go: u64,
    /// The numbers that are given while the file is made. `queue.db` gets them before anybody sees one.
    new: Mutex<Option<BTreeMap<String, Given>>>,
    /// The temporary numbers of what was made here, each with the one that it has in this file. That is the
    /// same one, or the one of another change that made a group or a category of the same name (R28).
    numbers: Mutex<BTreeMap<Id, Id>>,
}

impl Offline {
    /// What has these numbers is in the file.
    fn has(&self, numbers: impl IntoIterator<Item = Id>) {
        held(&self.numbers).extend(numbers.into_iter().map(|id| (id, id)));
    }

    /// Something waits that is not here, or cannot be read here. So the file has to be made again.
    pub(crate) fn lacks_something(&self) {
        self.is_behind.store(true, Ordering::Release);
    }

    pub(crate) fn made_from(&self) -> u64 {
        self.made_from
    }
}

/// The number of a transaction, among those of a change.
const TRANSACTION: Numbered = Numbered::Record(Entity::Transaction);

/// What is made on a file has to be planned on everything before it (R47).
pub(crate) fn behind() -> Problem {
    Problem::new(
        Code::Busy,
        "The budget on this computer does not have your last change yet, so nothing was changed.",
    )
    .next("Try again in a moment.")
}

/// Gives the records of a plan the numbers they had, and new ones where they had none (R20).
pub(crate) fn number(plan: &mut Plan, had: &Given, next: Id) {
    let mut next = next..;
    number_by_kind(plan, |entity, place| {
        let had = had.get(Numbered::Record(entity), place);
        had.or_else(|| next.next()).unwrap_or(Id::MAX)
    });
}

/// Has the store give the next change the numbers it had: its own, and those of the transactions of a
/// balance, which nobody plans outside of it.
pub(crate) fn keep(store: &mut Store, had: &Given) {
    store.keep(Kept {
        change: had.get(Numbered::Change, 0),
        transactions: had.of(TRANSACTION).collect(),
    });
}

/// Refuses what is about interest that only `offline.db` has, whether it would change it or not. The main
/// server adds its own, and nothing that is sent there can point to this one (R33).
pub(crate) fn is_final(
    store: &Store,
    operation: &Operation,
    worked: &Worked,
) -> Result<(), Problem> {
    let sql = store.connection();
    let changed = worked.changes.iter().filter_map(|change| match change {
        Change::Transaction(delta) if delta.before.is_some() => Some(change.id()),
        _ => None,
    });
    let named = temporary_numbers(operation, &worked.exact);
    for id in named.into_iter().chain(changed) {
        let is_from_here = id > REAL_NUMBERS_END;
        let is_by_itself = || match id < Numbers::TEMPORARY.change {
            true => log::added_by_itself(sql, id).map(|added| added.is_some()),
            false => log::head(sql, id).map(|head| head.automatic),
        };
        if is_from_here && is_by_itself().map_err(problem)? {
            return Err(Problem::refused(
                "This interest is not final until the main server has added it.",
            )
            .next("Change it once this computer is up to date again."));
        }
    }
    Ok(())
}

/// The numbers that are new in a change, and the next ones after it. A record that comes back has the one
/// it had.
///
/// Nothing else gets them from here on, whatever becomes of the change. The store has them for it.
fn take_numbers(
    store: &mut Store,
    had: &Given,
    worked: &Worked,
) -> Result<(Given, Numbers), Problem> {
    let mut next = store.next_numbers().map_err(problem)?;
    let mut new = Given::default();
    let first = next.record;
    for (entity, place, id) in made(&worked.changes) {
        if id >= first {
            new.give(Numbered::Record(entity), place, id);
            next.record = next.record.max(id + 1);
        }
    }
    let is_new = matches!(worked.way, Way::New(_));
    if is_new && had.get(Numbered::Change, 0).is_none() {
        new.give(Numbered::Change, 0, next.change);
        next.change += 1;
    }
    next.version += worked.versions;
    store.given_until(next);
    let mut all = had.clone();
    all.add(new.clone());
    keep(store, &all);
    Ok((new, next))
}

/// An input with these numbers in the place of temporary ones, and those that it still has.
fn with_these(
    operation: &Operation,
    input: Value,
    known: &BTreeMap<Id, Real>,
) -> (Value, BTreeSet<Id>) {
    let known = known.iter().map(|(id, real)| (*id, real.number)).collect();
    renumber(operation, input, &known)
}

impl Commands {
    /// Whether it is an `offline.db`.
    pub fn is_offline(&self) -> bool {
        self.offline.is_some()
    }

    /// The budget as the main server has it: `kanz.db`, whichever is served.
    pub fn confirmed(&self) -> &Self {
        (self.offline.as_ref()).map_or(self, |offline| &offline.confirmed)
    }

    /// The same, to be served.
    pub fn to_confirmed(self: &Arc<Self>) -> Arc<Self> {
        Arc::clone((self.offline.as_ref()).map_or(self, |offline| &offline.confirmed))
    }

    /// Whether this `offline.db` has to be made again: something waits that it does not have, or its file is
    /// known to be damaged.
    pub fn is_behind(&self) -> bool {
        (self.offline.as_ref()).is_some_and(|offline| {
            offline.is_behind.load(Ordering::Acquire)
                || offline.let_go != self.let_go.load(Ordering::Acquire)
                || self.is_known_to_be_damaged()
        })
    }

    /// The same, with a look at the file when something of it could not be read since the last one. While
    /// there is something to choose about, it is asked too whether the file is the budget to do that on.
    pub fn has_to_be_made_again(&self) -> Result<bool, Problem> {
        let Some(offline) = &self.offline else {
            return Ok(false);
        };
        // Somebody may have done something to the file. That is looked at first, and may be no matter.
        if self.needs_a_budget().is_err() || self.is_behind() || self.is_damaged() {
            return Ok(true);
        }
        let aside = held(&self.machine).aside().map_err(problem)?;
        if aside.is_empty() || self.is_as_it_would_be_now(offline, &held(&self.store), &aside)? {
            return Ok(false);
        }
        offline.lacks_something();
        Ok(true)
    }

    /// Whether this file is what it would be if it was made now: the log brought nothing since, all that
    /// waits is in it, and nothing of what was set aside.
    pub(crate) fn is_as_it_would_be_now(
        &self,
        offline: &Offline,
        store: &Store,
        aside: &[QueueRow],
    ) -> Result<bool, Problem> {
        if self.is_behind() || offline.made_from != offline.confirmed.last_version() {
            return Ok(false);
        }
        for row in aside {
            let shown = log::by_key(store.connection(), &row.key).map_err(problem)?;
            if shown.is_some() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Notes that changes which were set aside are queued again, and answers whether there are any.
    pub(crate) fn let_go(&self, released: &[Id]) -> bool {
        if !released.is_empty() {
            self.let_go.fetch_add(1, Ordering::AcqRel);
        }
        !released.is_empty()
    }

    /// How many times the budget here changed, whoever made it.
    pub(crate) fn how_many_changes(&self) -> u64 {
        let version = self.budget().version;
        match &self.offline {
            Some(offline) => offline.made_from + (version - offline.began),
            None => version,
        }
    }

    /// Reads `kanz.db`, whichever file this is.
    pub(crate) fn in_kanz_db<T>(
        &self,
        store: &Store,
        read: impl Fn(&Connection) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        match &self.offline {
            Some(offline) => offline.confirmed.reading(|reading| read(reading.sql)),
            // Without a budget there is nothing in the store, or something that is not to be read.
            None => match self.missing() {
                Some(why) => Err(why),
                None => read(store.connection()),
            },
        }
    }

    /// Looks in the `offline.db` for an answer of `kanz.db`, when that one cannot be read under it (R4). It has
    /// what was there when it was made. What this machine changed since then is in the queue.
    pub(crate) fn was_in_kanz_db(
        &self,
        store: &Store,
        look: impl FnOnce(&Connection) -> Result<Option<WriteResult>, Problem>,
    ) -> Result<Option<WriteResult>, Problem> {
        if !self.is_offline() {
            return Ok(None);
        }
        let first = look(store.connection())?;
        Ok(first.filter(|first| first.version < Numbers::TEMPORARY.version))
    }

    /// Whether something waits for the main server, so that the budget to be shown is an `offline.db`.
    /// That is so as well when the budget here is lost, and whoever tries to make one of it hears of that. A copy
    /// that never had a budget has nothing to show.
    pub fn has_what_waits(&self) -> Result<bool, Problem> {
        let confirmed = self.confirmed();
        let had_a_budget = confirmed.has_a_budget() || confirmed.is_known_to_be_damaged();
        if !self.is_copy() || !had_a_budget {
            return Ok(false);
        }
        let waiting = held(&self.machine).how_many_wait().map_err(problem)?;
        Ok(waiting.queued > 0)
    }

    /// Makes `offline.db` of the budget here and of all that waits, in its order (R2, R46). It is what is
    /// served from then on, until [`Self::leave_offline`]. Nobody may have an older one.
    pub fn go_offline(self: &Arc<Self>) -> Result<Self, Problem> {
        self.make_offline().map_err(not_changed)
    }

    fn make_offline(self: &Arc<Self>) -> Result<Self, Problem> {
        // The log writes nothing meanwhile, and nobody joins or leaves.
        let mut store = self.opened()?;
        let first = held(&self.machine).next_numbers().map_err(problem)?;
        // Somebody may write over the file while it is copied.
        let copy = self.steadily(&mut store, |store| store.go_offline(first).map_err(problem))?;
        let offline = Offline {
            confirmed: Arc::clone(self),
            made_from: store.budget().version,
            began: copy.budget().version,
            is_behind: AtomicBool::new(false),
            let_go: self.let_go.load(Ordering::Acquire),
            new: Mutex::new(Some(BTreeMap::new())),
            numbers: Mutex::default(),
        };
        let made = self.with_offline(copy, offline);
        match made.make_what_was_queued() {
            Ok(()) => Ok(made),
            Err(problem) => {
                made.leave_offline();
                Err(problem)
            }
        }
    }

    fn make_what_was_queued(&self) -> Result<(), Problem> {
        let Some(offline) = &self.offline else {
            return Ok(());
        };
        let mut store = held(&self.store);
        let waiting = held(&self.machine).waiting().map_err(problem)?;
        let is_older = self.had_more_than(offline.made_from, &waiting)?;
        for row in waiting {
            // One before it may have taken it out of the queue (R29).
            let row = held(&self.machine).queued(row.id).map_err(problem)?;
            if let Some(row) = row.filter(|row| row.state.waits()) {
                self.make_once_more(offline, &mut store, &row, is_older)?;
            }
        }
        let now = self.clock().now();
        self.add_all_interest(&mut store, now, now.today)?;
        let new = held(&offline.new).take().unwrap_or_default();
        let next = store.next_numbers().map_err(problem)?;
        held(&self.machine)
            .give_to_a_file(offline.began, offline.made_from, &Vec::from_iter(new), next)
            .map_err(problem)?;
        step("offline.db is made");
        self.has_a_new_file();
        Ok(())
    }

    /// Whether this copy had a later version than this one before, as when somebody put an older `kanz.db` there.
    /// Then the log still has to bring what the changes that wait were made on.
    fn had_more_than(&self, version: u64, waiting: &[QueueRow]) -> Result<bool, Problem> {
        let follows = held(&self.machine).follows().map_err(problem)?;
        let last = follows.and_then(|follows| follows.last);
        let last = last.map(|last| last.version);
        let made_on = waiting.iter().map(|row| row.did.based_on);
        Ok(made_on.chain(last).any(|had| had > version))
    }

    /// Makes a change that waits on a new `offline.db`, with the numbers it had. It is compared and planned
    /// again first, and one that does not fit any more is set aside, as before it is sent (R25). On a budget
    /// that `is_older` than what the copy had it goes on waiting.
    fn make_once_more(
        &self,
        offline: &Offline,
        store: &mut Store,
        row: &QueueRow,
        is_older: bool,
    ) -> Result<(), Problem> {
        let Some((operation, input)) = self.asks(row)? else {
            return match is_older {
                true => Ok(()),
                false => self.cannot_be_read(store, row),
            };
        };
        let now = Now {
            at: row.made_at,
            ..self.clock().now()
        };
        let made_then = Made {
            at: Some(row.made_at),
            on: row.made_on,
        };
        // Whoever made it saw the interest of the months until then (R33).
        let day = row.made_on.min(now.today);
        self.add_all_interest(store, now, day)?;
        let write = Write {
            request: row.request.clone(),
            now,
            had: self.given(offline, &row.key)?,
            ..self.write_of(row, operation, made_then)
        };
        let mut others = Vec::new();
        let mut records = Vec::new();
        let nothing = Tried::default();
        let done = self.make_in(store, &write, input.clone(), |store, worked| {
            let later = self.done_by_others(store, row, operation, Some(worked), &nothing)?;
            others = newest_first(store, &later)?;
            if !others.is_empty() {
                // Nothing of it is written. What is said of it is below.
                return Err(problem(StoreError::Stale(Vec::new())));
            }
            records = made(&worked.changes);
            let (new, next) = take_numbers(store, &write.had, worked)?;
            self.give(offline, row.key.clone(), new, next)
        });
        let compared = match done {
            Ok(answer) => {
                offline.has(records.into_iter().map(|(_, _, id)| id));
                offline.has(answer.change);
                return self.add_all_interest(store, now, day);
            }
            Err(_) if !others.is_empty() => Compared::Changed(others),
            Err(refused) => self.refused(store, row, operation, &input, refused, &nothing)?,
        };
        match compared {
            // Perhaps one before it did the same, and that one can still be refused. So it goes on
            // waiting, and is looked at again before it is sent.
            Compared::NothingToDo => Ok(()),
            // The same. Until then what uses its number is about the one that is here.
            Compared::CountsAs((entity, id)) if id > REAL_NUMBERS_END => {
                let own = write.had.get(Numbered::Record(entity), 0);
                held(&offline.numbers).extend(own.map(|own| (own, id)));
                Ok(())
            }
            // It may be about what the log has not brought yet.
            _ if is_older => Ok(()),
            compared => self
                .decide(row.id, compared, offline.made_from)
                .map(|_fits| ()),
        }
    }

    /// Makes a write on this `offline.db`. Nothing when the file has to be made again first: something waits
    /// that it lacks, or it cannot be read any more.
    ///
    /// **Without an answer nothing was done.** Once a change is in the queue it is safe, and whatever happens
    /// to a file that can be thrown away is no error of it (R12). So it can begin again on the next file.
    pub fn write_here(&self, asked: &Asked) -> Result<Option<Answered>, Problem> {
        self.new_day()?;
        let input = asked.input.clone();
        match self.write(&asked.history, asked.operation, input, asked.caller) {
            Err(failed) if failed.code == Code::Internal && self.has_lost_its_file() => Ok(None),
            answered => answered,
        }
    }

    /// A write on `offline.db`: it is checked, queued, and made here before the next one is checked (R47).
    /// What it answers is as in [`Self::write_here`].
    #[expect(clippy::too_many_arguments, reason = "all of it is one write")]
    pub(crate) fn write_offline(
        &self,
        offline: &Offline,
        mut store: MutexGuard<'_, Store>,
        operation: &Operation,
        request: String,
        envelope: Envelope,
        (input, of_others): (Value, BTreeSet<Id>),
        caller: Caller,
    ) -> Result<Option<Answered>, Problem> {
        // Another machine sends its own to the main server.
        if caller.who.is_a_device() {
            return Err(no_main_server());
        }
        if self.is_behind() {
            return Ok(None);
        }
        is_a_version(envelope.based_on, store.budget().version)?;
        let now = self.clock().now();
        self.keep_up(&mut store, now);
        let made = self.made_here(&store, None)?;
        let write = Write {
            operation,
            request,
            key: self.key_of(&envelope),
            envelope,
            caller,
            now: Now {
                at: made.at.unwrap_or(now.at),
                ..now
            },
            made,
            is_counted: false,
            names_it: true,
            had: Given::default(),
            of_others,
        };
        let mut queued = None;
        let done = self.make_in(&mut store, &write, input, |store, worked| {
            let (new, next) = take_numbers(store, &write.had, worked)?;
            // Others changed what this file does not have yet, so it is compared from there (R49).
            let row = self.row_of(&write, worked, offline.made_from)?;
            // What is said when the change cannot be made here after all. Nothing that can fail comes after
            // it is queued.
            let only_queued = to_value(&only_queued(&row.did, self.budget().version)?)?;
            let made_on = MadeOn {
                shows: &|key| Ok(log::by_key(store.connection(), key)?.is_some()),
                uses: &uses,
            };
            held(&self.machine)
                .queue_with(&row, &new, next, &made_on)
                .map_err(not_queued)?;
            queued = Some(only_queued);
            offline.has(new.numbers());
            self.has_a_queue.store(true, Ordering::Release);
            Ok(())
        });
        let Some(only_queued) = queued else {
            // It was refused, or only tried.
            return to_value(&done?).map(Answered::here).map(Some);
        };
        // From here on it is safe, and it is sent. So nobody is told of an error any more.
        let answer = match done {
            Ok(answer) => {
                self.keep_up(&mut store, now);
                step("the change is in offline.db");
                to_value(&answer).unwrap_or(only_queued)
            }
            Err(_) => {
                offline.lacks_something();
                only_queued
            }
        };
        Ok(Some(Answered::here(answer)))
    }

    /// Adds the interest that is due by now. Nobody waits for what is thrown away again, as on a full
    /// disk: the next request tries it once more.
    fn keep_up(&self, store: &mut Store, now: Now) {
        if self.add_all_interest(store, now, now.today).is_err() {
            *held(&self.looked) = None;
        }
    }

    /// Gives the interest of a month its numbers, which are those it had when the file is made again (R20).
    /// Nothing else gets them, also when it cannot be saved. Answers with the moment that it is added at:
    /// the month began then.
    pub(crate) fn number_interest(
        &self,
        offline: &Offline,
        store: &mut Store,
        loan: Id,
        plan: &mut Plan,
    ) -> Result<i64, Problem> {
        let key = format!("interest/{loan}/{}", plan.month);
        let mut had = self.given(offline, &key)?;
        let is_here = |change| match log::head(store.connection(), change) {
            Ok(_) => Ok(true),
            Err(StoreError::UnknownChange(_)) => Ok(false),
            Err(error) => Err(problem(error)),
        };
        // A loan that was changed since can have the interest of one month a second time.
        let mut place = 0;
        while let Some(change) = had.get(Numbered::Change, place)
            && is_here(change)?
        {
            place += 1;
        }
        // What is given while others look on is new, since History has its changes in the order of their
        // numbers. It takes the place of what is not here, so that the next file has this one.
        if held(&offline.new).is_none() {
            had = Given::default();
        }
        let mut next = store.next_numbers().map_err(problem)?;
        let mut new = Given::default();
        let mut one_of = |what, next: &mut Id| {
            had.get(what, place).unwrap_or_else(|| {
                new.give(what, place, *next);
                *next += 1;
                *next - 1
            })
        };
        let change = one_of(Numbered::Change, &mut next.change);
        let transaction = one_of(TRANSACTION, &mut next.record);
        next.version += 1;
        store.given_until(next);
        self.give(offline, key, new, next)?;
        number_by_kind(plan, |_, _| transaction);
        store.keep(Kept {
            change: Some(change),
            transactions: Vec::new(),
        });
        let began = self.clock().moment(plan.month.first_day(), 0, 0);
        let last = log::last_saved(store.connection()).map_err(problem)?;
        Ok(began.max(last.unwrap_or(began)))
    }

    /// The numbers that something had on an `offline.db`, this one included.
    fn given(&self, offline: &Offline, key: &str) -> Result<Given, Problem> {
        let mut given = held(&self.machine).given(key).map_err(problem)?;
        let new = held(&offline.new);
        given.add((new.as_ref().and_then(|new| new.get(key).cloned())).unwrap_or_default());
        Ok(given)
    }

    /// Notes numbers before anybody can see them. While the file is made nobody can, so that is done at
    /// once for all of them.
    fn give(
        &self,
        offline: &Offline,
        key: String,
        new: Given,
        next: Numbers,
    ) -> Result<(), Problem> {
        if let Some(all) = &mut *held(&offline.new) {
            all.entry(key).or_default().add(new);
            return Ok(());
        }
        let machine = held(&self.machine);
        machine.give(&[(key, new)], next).map_err(problem)
    }

    /// What the budget here has for temporary numbers, as far as it has them. What was saved since an
    /// `offline.db` was made still has its temporary number there.
    pub(crate) fn numbers_here(
        &self,
        temporary: BTreeSet<Id>,
    ) -> Result<BTreeMap<Id, Real>, Problem> {
        let mut found = BTreeMap::new();
        let mut others = Vec::new();
        let mut until = u64::MAX;
        let temporary = temporary.into_iter().filter(|id| *id > REAL_NUMBERS_END);
        if let Some(offline) = &self.offline {
            until = offline.made_from;
            let here = held(&offline.numbers);
            for id in temporary {
                let Some(number) = here.get(&id).copied() else {
                    others.push(id);
                    continue;
                };
                let real = Real {
                    number,
                    since: 0,
                    is_of_another: false,
                };
                found.insert(id, real);
            }
        } else {
            others.extend(temporary);
        }
        if others.is_empty() {
            // Another program may hold up `queue.db`, and most inputs have none.
            return Ok(found);
        }
        let machine = held(&self.machine);
        for id in others {
            let real = machine.real(id).map_err(problem)?;
            found.extend(
                real.filter(|real| real.since <= until)
                    .map(|real| (id, real)),
            );
        }
        Ok(found)
    }

    /// An input that somebody sends, with the numbers that the file here has: somebody may still have a
    /// temporary one after the main server gave the record its own (R22).
    pub(crate) fn in_numbers_here(
        &self,
        operation: &Operation,
        input: Value,
    ) -> Result<Value, Problem> {
        let known = self.numbers_here(temporary_numbers(operation, &input))?;
        Ok(with_these(operation, input, &known).0)
    }

    /// The same for a write, with the version that it is compared from. It answers also with the groups and
    /// categories of somebody else among them that its caller has not seen: they made one of the same name,
    /// and it counts as that one since (R28).
    pub(crate) fn as_it_is_here(
        &self,
        operation: &Operation,
        input: Value,
        envelope: &mut Envelope,
    ) -> Result<(Value, BTreeSet<Id>), Problem> {
        let known = self.numbers_here(temporary_numbers(operation, &input))?;
        envelope.based_on = self.version_here(envelope.based_on)?;
        let based_on = envelope.based_on;
        let of_others = known.values().filter(|real| {
            real.is_of_another && based_on.is_some_and(|based_on| real.since > based_on)
        });
        let of_others = of_others.map(|real| real.number).collect();
        Ok((with_these(operation, input, &known).0, of_others))
    }

    /// What a row asks, with the numbers that the file here has (R21). Nothing when this version of Kanz
    /// cannot read it, or when it is about something that has no number here.
    pub(crate) fn asks(
        &self,
        row: &QueueRow,
    ) -> Result<Option<(&'static Operation, Value)>, Problem> {
        self.asks_there(row, &Tried::default())
    }

    /// The same where others were only tried.
    pub(crate) fn asks_there(
        &self,
        row: &QueueRow,
        tried: &Tried,
    ) -> Result<Option<(&'static Operation, Value)>, Problem> {
        let Some((operation, input)) = crate::queue::asks(row) else {
            return Ok(None);
        };
        let known = self.numbers_there(temporary_numbers(operation, &input), tried)?;
        let (input, left) = with_these(operation, input, &known);
        Ok(left.is_empty().then_some((operation, input)))
    }

    /// The version of the file here that a write is compared from, for one of any file of this history
    /// (R22, R49). A budget that somebody saw offline is the one that it was made from, for all that was
    /// not made on it.
    pub(crate) fn version_here(&self, based_on: Option<u64>) -> Result<Option<u64>, Problem> {
        let Some(version) = based_on else {
            return Ok(None);
        };
        if (self.offline.as_ref()).is_some_and(|offline| version >= offline.began) {
            return Ok(based_on);
        }
        let mut version = version;
        if version >= Numbers::TEMPORARY.version {
            let made_from = held(&self.machine).made_from(version).map_err(problem)?;
            version = made_from.unwrap_or(version);
        }
        if let Some(offline) = &self.offline {
            is_a_version(Some(version), offline.confirmed.last_version())?;
        }
        Ok(Some(version))
    }
}
