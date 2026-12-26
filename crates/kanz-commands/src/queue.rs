//! What a copy does with a change of its own: it is checked, made exact and queued, sent, and over once
//! the log has brought it (R12 to R31 in `docs/architecture/sync.md`). `kanz-sync` sends it and says
//! what came of that.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::sync::atomic::Ordering;

use kanz_core::{Change, Date, Entity, Id};
use kanz_ops::{Code, Door, Problem, is_a_version};
use kanz_store::{
    ChangeHead, Did, Given, Made, QueueRow, Queued, REAL_NUMBERS_END, RowState, Store, StoreError,
    Touch, Why, log,
};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::commands::{
    Before, Caller, Role, Wanted, Who, Worked, Write, first_answer, held, kept, to_value,
};
use crate::error::not_queued;
use crate::registry::operation;
use crate::{
    Answered, Commands, DATA_FORMAT, Envelope, LARGEST_BODY, Operation, WriteEffect, WriteResult,
    made, problem, too_large,
};

/// A write on a copy, as its caller sent it.
#[derive(Clone)]
pub struct Asked {
    /// The history it was made for.
    pub history: String,
    pub operation: &'static Operation,
    /// With the fields that every write takes.
    pub input: Value,
    pub caller: Caller,
}

/// What time it is at the main server, by its hello.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThatDay {
    pub at: i64,
    pub today: Date,
}

/// What there is of a write.
#[derive(Debug)]
pub enum Found {
    /// Its answer.
    Answered(Answered),
    /// It is in the queue.
    Queued(Id),
}

/// A change on its way.
#[derive(Clone)]
pub struct ToSend {
    pub operation: &'static Operation,
    pub body: Value,
    /// What the log has it by (R7).
    pub key: String,
    /// The door that it came by here.
    pub door: String,
    /// The version it was compared at, which it is sent with (R26).
    pub based_on: u64,
}

/// What is to be done with a change of the queue.
pub enum Next {
    Send(Box<ToSend>),
    /// Nothing: it is over or was set aside.
    Over,
    /// Nothing, and nothing was looked at: see [`Commands::queue`].
    Another,
}

/// The main server that a change goes to, as hello said.
#[derive(Clone, Debug)]
pub struct Main {
    /// The join it was asked for, from [`Commands::holds`].
    pub joined: String,
    pub day: ThatDay,
}

/// The time that a copy tells its main server (R19). That one takes no day that is more than two days
/// from its own or before the budget began. The clock of the copy is wrong then.
fn as_there(made: Made, main: Option<ThatDay>, began: Option<Date>) -> Made {
    let days = |date: Date| date.days_since_epoch();
    let apart = made::DAYS_APART;
    let Some(main) = main else { return made };
    let is_later = days(made.on) - days(main.today) > apart;
    let is_before = began.is_some_and(|began| days(began) - days(made.on) > apart);
    if is_later || is_before {
        Made {
            at: Some(main.at),
            on: main.today,
        }
    } else {
        made
    }
}

/// How a change touches each record (R23).
fn touches(operation: &Operation, exact: &Value, changes: &[Change]) -> Vec<Touch> {
    let sets = operation.name() == "assign" && {
        let given = |field: &str| exact.get(field).is_some_and(|value| !value.is_null());
        given("amount") || given("like")
    };
    let touch = |change: &Change| {
        let adds = change.makes_a_record() || (change.entity() == Entity::Assignment && !sets);
        Touch::of(change, !adds)
    };
    changes.iter().map(touch).collect()
}

/// The account whose transactions a change was worked out from (R24).
fn worked_out_from(operation: &Operation, exact: &Value) -> Option<Id> {
    let adjusts = operation.name() == "reconcile" && exact["adjust"] == json!(true);
    exact["account"].as_i64().filter(|_| adjusts)
}

fn did(operation: &Operation, worked: &Worked, based_on: u64) -> Result<Did, Problem> {
    Ok(Did {
        based_on,
        did: worked.did.clone(),
        effect: kept(&worked.effect)?,
        touches: touches(operation, &worked.exact, &worked.changes),
    })
}

/// What the main server gets of a change.
fn body(mut input: Value, key: &str, reason: Option<&str>, based_on: u64, made: Made) -> Value {
    for (field, value) in [
        ("idempotency_key", json!(key)),
        ("reason", json!(reason)),
        ("based_on", json!(based_on)),
        ("made_at", json!(made.at)),
        ("made_on", json!(made.on)),
    ] {
        input[field] = value;
    }
    input
}

pub(crate) fn no_main_server() -> Problem {
    Problem::new(
        Code::Replaced,
        "This computer is not the main server, so nothing was changed.",
    )
}

/// The row of a change that somebody waits for is gone. Nothing takes it but another budget in the place
/// of this one, and the main server from before may have made the change.
fn is_gone() -> Problem {
    kanz_ops::replaced().next(
        "The main server from before may have your change. Look at the budget here before you make it again.",
    )
}

/// A row that this version of Kanz cannot send as it is.
pub(crate) fn unreadable() -> Problem {
    Problem::refused("This change cannot be sent as it is.")
        .next("Make it again on the budget as it is now.")
}

pub(crate) fn as_json(problem: &Problem) -> Result<String, Problem> {
    Ok(to_value(problem)?.to_string())
}

/// Whether a refusal says something of the machine and nothing of the change.
pub fn is_of_the_machine(problem: &Problem) -> bool {
    matches!(
        problem.code,
        Code::Internal | Code::DiskFull | Code::NoBudget | Code::Busy
    )
}

/// What a row asks, when this version of Kanz can read it. It has the numbers of the file that it was made
/// on: see [`Commands::asks`].
pub(crate) fn asks(row: &QueueRow) -> Option<(&'static Operation, Value)> {
    let input = serde_json::from_str(row.input.as_deref()?).ok()?;
    let operation = operation(&row.operation).filter(|one| one.writes())?;
    (row.format == DATA_FORMAT).then_some((operation, input))
}

impl Commands {
    /// Whether a write goes to the main server. A dry run is answered here (R35).
    pub fn goes_to_the_main_server(&self, operation: &Operation, input: &Value) -> bool {
        self.role() == Role::Copy && operation.writes() && input["dry_run"] != json!(true)
    }

    /// What there is of a write that was sent before. It is asked in every state of a copy, and before
    /// the write has its turn.
    pub fn find(&self, asked: &Asked) -> Result<Option<Found>, Problem> {
        let mut input = asked.input.clone();
        let envelope = Envelope::take(&mut input)?;
        if envelope.key().is_some() {
            let mut store = self.turn_of(asked.caller.who)?;
            let wanted = Wanted::new(asked.operation, &input);
            let looks = |store: &Store| self.before(store, &envelope, &wanted, false);
            // The queue knows the change without a budget too, and `kanz.db` without the `offline.db`.
            let before = match self.is_in_place(&mut store) {
                Err(_) if self.is_offline() || !self.has_a_budget() => looks(&store),
                there => there.and_then(|()| match self.steadily(&mut store, looks) {
                    Err(_) if self.is_offline() || !self.has_a_budget() => looks(&store),
                    before => before,
                }),
            };
            if let Some(before) = before? {
                return Ok(Some(before.into()));
            }
        }
        // Another machine sends its own to the main server.
        match asked.caller.who.is_a_device() {
            true => Err(no_main_server()),
            false => Ok(None),
        }
    }

    /// Checks a write on the budget of the copy, makes it exact and puts it into the queue. It has its
    /// turn: every change before it is in the budget here or was refused (R47).
    ///
    /// Nothing when this machine does not follow `main` any more, or not by that join (R54). It is
    /// compared while nobody can join or leave: what is made for one main server never goes to another.
    pub fn queue(&self, asked: &Asked, main: Option<&Main>) -> Result<Option<Found>, Problem> {
        let mut input = asked.input.clone();
        let envelope = Envelope::take(&mut input)?;
        made::may_tell(&envelope, asked.caller.who)?;
        let mut store = self.store_for(asked.caller.who)?;
        let row = self.steadily(&mut store, |store| {
            self.to_queue(store, asked, &envelope, &input, main)
        })?;
        let row = match row {
            ControlFlow::Break(found) => return Ok(found),
            ControlFlow::Continue(row) => row,
        };
        // Nothing asks for this again, whatever becomes of the budget file.
        let id = held(&self.machine).queue(&row).map_err(not_queued)?;
        self.has_a_queue.store(true, Ordering::Release);
        Ok(Some(Found::Queued(id)))
    }

    /// The row that a write gets in the queue. Or what there is to say of it without one.
    fn to_queue(
        &self,
        store: &Store,
        asked: &Asked,
        envelope: &Envelope,
        input: &Value,
        main: Option<&Main>,
    ) -> Result<ControlFlow<Option<Found>, Queued>, Problem> {
        let wanted = Wanted::new(asked.operation, input);
        if let Some(before) = self.before(store, envelope, &wanted, true)? {
            return Ok(ControlFlow::Break(Some(before.into())));
        }
        if asked.caller.who.is_a_device() {
            return Err(no_main_server());
        }
        if self.role() != Role::Copy || !self.still_follows(main)? {
            return Ok(ControlFlow::Break(None));
        }
        self.is_for_this(&asked.history)?;
        let request = wanted.request;
        let input = self.in_numbers_here(asked.operation, input.clone())?;
        let mut envelope = envelope.clone();
        envelope.based_on = self.version_here(envelope.based_on)?;
        let version = store.budget().version;
        is_a_version(envelope.based_on, version)?;
        let write = Write {
            operation: asked.operation,
            request,
            key: self.key_of(&envelope),
            envelope,
            caller: asked.caller,
            now: self.clock().now(),
            made: self.made_here(store, main.map(|main| main.day))?,
            is_counted: false,
            names_it: true,
            had: Given::default(),
        };
        let worked = self.work_out(store, version, &write, input)?;
        self.row_of(&write, &worked, version)
            .map(ControlFlow::Continue)
    }

    /// What the queue keeps of a write. `based_on` is the version of `kanz.db` that others are compared
    /// from. One that is larger than the main server takes is refused.
    pub(crate) fn row_of(
        &self,
        write: &Write<'_>,
        worked: &Worked,
        based_on: u64,
    ) -> Result<Queued, Problem> {
        let row = Queued {
            key: write.key.clone().unwrap_or_default(),
            format: DATA_FORMAT,
            operation: write.operation.name().to_owned(),
            input: worked.exact.to_string(),
            request: write.request.clone(),
            reason: write.envelope.reason.clone(),
            made_at: write.made.at.unwrap_or(write.now.at),
            made_on: write.made.on,
            door: write.caller.door.word().to_owned(),
            connection: write.caller.who.connection(),
            did: did(write.operation, worked, based_on)?,
        };
        // One that never gets there would hold up every other one. It is measured with the longest numbers,
        // since the version and the moment are those of the day when it is sent.
        let longest = Made {
            at: Some(i64::MIN),
            on: write.made.on,
        };
        let reason = row.reason.as_deref();
        let sent = body(worked.exact.clone(), &row.key, reason, u64::MAX, longest);
        if sent.to_string().len() > LARGEST_BODY {
            return Err(too_large());
        }
        Ok(row)
    }

    /// Whether what hello said is still of the main server of this machine. Whoever asks has the budget,
    /// and so nobody can join or leave.
    fn still_follows(&self, main: Option<&Main>) -> Result<bool, Problem> {
        let Some(main) = main else { return Ok(true) };
        let joined = held(&self.machine).joined().map_err(problem)?;
        Ok(joined.as_ref() == Some(&main.joined))
    }

    /// When a change is made on this copy (R19). It was not made before the last version that is here,
    /// so a clock that says so is wrong.
    pub(crate) fn made_here(&self, store: &Store, main: Option<ThatDay>) -> Result<Made, Problem> {
        let now = self.clock().now();
        let last = log::last_saved(store.connection()).map_err(problem)?;
        let made = match last.filter(|last| *last > now.at) {
            Some(last) => Made {
                at: Some(last),
                on: self.clock().date(last),
            },
            None => Made {
                at: Some(now.at),
                on: now.today,
            },
        };
        self.made_there(store, made, main)
    }

    fn made_there(
        &self,
        store: &Store,
        made: Made,
        main: Option<ThatDay>,
    ) -> Result<Made, Problem> {
        let began = log::began(store.connection()).map_err(problem)?;
        Ok(as_there(made, main, began.map(|at| self.clock().date(at))))
    }

    /// The changes that still have to get to the main server, in their order (R16).
    pub fn waiting(&self) -> Result<Vec<Id>, Problem> {
        let waiting = held(&self.machine).waiting().map_err(problem)?;
        Ok(waiting.into_iter().map(|row| row.id).collect())
    }

    /// Compares a change with the budget as it is now, and marks it as sent when it still fits. What
    /// comes of it is on the disk when this returns.
    ///
    /// `asked` is what the caller of a new change sent, who still waits. Such a change is checked again
    /// from the start, and refused like a new one. Without a caller it was made on the budget at
    /// `based_on`, and what others did since to a record it rests on is a conflict (R25).
    pub fn next(
        &self,
        id: Id,
        asked: Option<&Asked>,
        main: Option<&Main>,
    ) -> Result<Next, Problem> {
        let who = asked.map_or(Who::Owner, |asked| asked.caller.who);
        let mut store = self.store_for(who)?;
        self.steadily(&mut store, |store| self.next_in(store, id, asked, main))
    }

    fn next_in(
        &self,
        store: &Store,
        id: Id,
        asked: Option<&Asked>,
        main: Option<&Main>,
    ) -> Result<Next, Problem> {
        if !self.still_follows(main)? {
            return Ok(Next::Another);
        }
        let machine = || held(&self.machine);
        let Some(row) = machine().queued(id).map_err(problem)? else {
            return Ok(Next::Over);
        };
        if !row.state.waits() || self.is_here(store, &row)? {
            return Ok(Next::Over);
        }
        let version = store.budget().version;
        // R21: what was made on an `offline.db` is sent with the numbers that it has by now.
        let Some((operation, input)) = self.asks(&row, &BTreeSet::new())? else {
            let why = as_json(&unreadable())?;
            machine()
                .set_aside(id, Why::Unreadable, &why)
                .map_err(problem)?;
            return Ok(Next::Over);
        };
        let made = Made {
            at: Some(row.made_at),
            on: row.made_on,
        };
        let made = self.made_there(store, made, main.map(|main| main.day))?;
        if let Some(asked) = asked {
            if row.did.based_on != version {
                self.check_again(store, &row, asked, made, input.clone())?;
            }
        } else if !self.still_fits(store, &row, operation, made, input.clone())? {
            return Ok(Next::Over);
        }
        machine().mark_sent(id).map_err(problem)?;
        Ok(Next::Send(Box::new(ToSend {
            operation,
            body: body(input, &row.key, row.reason.as_deref(), version, made),
            key: row.key,
            door: row.door,
            based_on: version,
        })))
    }

    /// Whether `kanz.db` has the change of a row. Then the row is over (R14).
    fn is_here(&self, store: &Store, row: &QueueRow) -> Result<bool, Problem> {
        let at = self.clock().now().at;
        self.in_kanz_db(store, |sql| {
            let done = log::by_key(sql, &row.key).map_err(problem)?;
            let Some(done) = done else { return Ok(false) };
            held(&self.machine)
                .is_over(sql, &row.key, done.version, at)
                .map_err(problem)?;
            Ok(true)
        })
    }

    /// Works a new change out again on the budget as it is now, for a caller who waits. A refusal is for
    /// that caller.
    fn check_again(
        &self,
        store: &Store,
        row: &QueueRow,
        asked: &Asked,
        made: Made,
        exact: Value,
    ) -> Result<(), Problem> {
        let mut input = asked.input.clone();
        let mut envelope = Envelope::take(&mut input)?;
        let input = self.in_numbers_here(asked.operation, input)?;
        envelope.based_on = self.version_here(envelope.based_on)?;
        let write = Write {
            operation: asked.operation,
            request: row.request.clone(),
            key: Some(row.key.clone()),
            envelope,
            caller: asked.caller,
            now: self.clock().now(),
            made,
            is_counted: true,
            names_it: !input["change"].is_null(),
            had: Given::default(),
        };
        let version = store.budget().version;
        let worked = match self.work_out(store, version, &write, exact) {
            Err(refused) if !is_of_the_machine(&refused) => {
                return Err(self.in_its_words(store, &write, input, &row.did.did, refused));
            }
            worked => worked?,
        };
        // What was looked up is in the exact input by now, and the caller is still told of it.
        let mut now = did(asked.operation, &worked, version)?;
        now.effect = with_the_notes(&now.effect, &row.did.effect);
        held(&self.machine).compared(row.id, &now).map_err(problem)
    }

    /// A refusal of the exact input, for the caller who sent the other one. The exact one has numbers and
    /// amounts that were looked up on the budget from before, and the caller never saw them. `did` is what
    /// the change was to do there.
    fn in_its_words(
        &self,
        store: &Store,
        write: &Write<'_>,
        input: Value,
        did: &str,
        refused: Problem,
    ) -> Problem {
        let now = match self.work_out(store, store.budget().version, write, input) {
            Ok(now) => now.did,
            Err(problem) if is_of_the_machine(&problem) => return refused,
            Err(problem) => return problem,
        };
        // It would do something else now than what the caller was to get, and nobody chose that.
        if now == did {
            Problem::new(
                Code::Stale,
                "What this change is about was replaced by something else with the same name in the \
                 meantime.",
            )
            .next("Look at it, then make the change again.")
        } else {
            Problem::new(
                Code::Stale,
                format!(
                    "The budget was changed in the meantime, so nothing was done. It would have been: \
                     {did}. Now it would be: {now}."
                ),
            )
            .next("Make it again if that is right.")
        }
    }

    /// The write of a row, for a caller who does not wait any more. Nobody has a limit now: it was held
    /// to one when it was made (R34).
    pub(crate) fn write_of<'a>(
        &self,
        row: &QueueRow,
        operation: &'a Operation,
        made: Made,
    ) -> Write<'a> {
        let door = Door::read(&row.door).unwrap_or(Door::Api);
        Write {
            operation,
            request: format!(
                "{} {}",
                row.operation,
                row.input.as_deref().unwrap_or_default()
            ),
            key: Some(row.key.clone()),
            envelope: Envelope {
                reason: row.reason.clone(),
                ..Envelope::default()
            },
            caller: Caller {
                door,
                who: Who::Owner,
            },
            now: self.clock().now(),
            made,
            is_counted: false,
            names_it: true,
            had: Given::default(),
        }
    }

    /// Compares a change that nobody waits for (R25). One that does not fit any more is set aside, and
    /// one that has nothing left to do is over (R27).
    fn still_fits(
        &self,
        store: &Store,
        row: &QueueRow,
        operation: &'static Operation,
        made: Made,
        input: Value,
    ) -> Result<bool, Problem> {
        let machine = || held(&self.machine);
        let version = store.budget().version;
        let write = self.write_of(row, operation, made);
        let worked = match self.work_out(store, version, &write, input) {
            Ok(worked) => worked,
            Err(refused) if refused.code == Code::NothingToDo => {
                let at = self.clock().now().at;
                machine().had_nothing_to_do(row.id, at).map_err(problem)?;
                return Ok(false);
            }
            Err(refused) if is_of_the_machine(&refused) => return Err(refused),
            Err(refused) => {
                let why = as_json(&refused)?;
                machine()
                    .set_aside(row.id, Why::Refused, &why)
                    .map_err(problem)?;
                return Ok(false);
            }
        };
        let others = self.done_by_others(store.connection(), row, operation, &worked)?;
        if others.is_empty() {
            return Ok(true);
        }
        let why = as_json(&problem(StoreError::Stale(others)))?;
        machine()
            .set_aside(row.id, Why::Changed, &why)
            .map_err(problem)?;
        Ok(false)
    }

    /// What others did, since the version a change was made from, to what it rests on (R25): to what it
    /// replaced when it was made, and to what it would replace now (R24). `sql` is `kanz.db`.
    pub(crate) fn done_by_others(
        &self,
        sql: &Connection,
        row: &QueueRow,
        operation: &Operation,
        worked: &Worked,
    ) -> Result<Vec<ChangeHead>, Problem> {
        let failed = Cell::new(None);
        // Nobody there can have changed what `kanz.db` does not have.
        let known = |id| {
            let real = held(&self.machine).real(id);
            real.map_err(|error| failed.set(Some(error)))
                .ok()
                .flatten()
                .map(|real| real.number)
        };
        let now = touches(operation, &worked.exact, &worked.changes);
        let rests_on: BTreeMap<_, _> = (row.did.touches.iter().chain(&now))
            .filter(|touch| touch.replaces)
            .filter_map(|touch| touch.in_another(known))
            .map(|touch| ((touch.entity, touch.record), ()))
            .collect();
        let account = worked_out_from(operation, &worked.exact);
        let account = account.and_then(|id| match id > REAL_NUMBERS_END {
            true => known(id),
            false => Some(id),
        });
        if let Some(error) = failed.take() {
            return Err(problem(error));
        }
        let since = row.did.based_on;
        let mut later = Vec::new();
        for &(entity, record) in rests_on.keys() {
            later.extend(log::done_to(sql, entity, record, since).map_err(problem)?);
        }
        if let Some(account) = account {
            later.extend(log::done_in(sql, account, since).map_err(problem)?);
        }
        let mut of_others = Vec::new();
        for one in later {
            let is_own = match &one.key {
                Some(key) => held(&self.machine).sent_itself(key).map_err(problem)?,
                None => false,
            };
            if !is_own {
                of_others.push(one.change);
            }
        }
        // Nothing is noted of what was read from another file.
        self.confirmed().was_in_place()?;
        log::newest_first(sql, of_others).map_err(problem)
    }

    /// Whether the queue has a row with this number, whatever became of it.
    pub fn is_in_the_queue(&self, id: Id) -> Result<bool, Problem> {
        let row = held(&self.machine).queued(id).map_err(problem)?;
        Ok(row.is_some())
    }

    /// The main server refused a change. The caller of a new one is told so, and the row goes. Without a
    /// caller it is set aside, for somebody to look at (R31). False when it is over already: the log was
    /// first, and has it.
    pub fn was_refused(
        &self,
        id: Id,
        refused: &Problem,
        somebody_waits: bool,
    ) -> Result<bool, Problem> {
        let machine = held(&self.machine);
        let waits = machine.queued(id).map_err(problem)?;
        if !waits.is_some_and(|row| row.state.waits()) {
            return Ok(false);
        }
        let done = if somebody_waits {
            machine.was_refused(id)
        } else if refused.code == Code::NothingToDo {
            machine.had_nothing_to_do(id, self.clock().now().at)
        } else {
            machine.set_aside(id, Why::Refused, &as_json(refused)?)
        };
        done.map_err(problem)?;
        Ok(true)
    }

    /// The answer to a write whose row is over: what the log brought (R15). Nothing for one that still
    /// waits, or when the budget here cannot say it. `has_all` is whether that has everything that the
    /// main server has.
    pub fn answer(&self, id: Id, patch: bool, has_all: bool) -> Result<Option<Answered>, Problem> {
        let mut store = held(&self.store);
        let is_in_place = self.is_in_place(&mut store);
        let row = held(&self.machine).queued(id).map_err(problem)?;
        let row = row.ok_or_else(is_gone)?;
        match is_in_place {
            // The budget comes again. The queue knows of the change all the same.
            Err(why) if !self.is_copy() => return Err(why),
            _ => {}
        }
        Ok(match self.became(&store, &row, patch, has_all)? {
            Before::Done(answer) => Some(*answer),
            Before::Waits(_) => None,
        })
    }

    /// What became of a change, for somebody who asks with its key (R13). With `has_all` a copy has
    /// everything that its main server has.
    ///
    /// The queue knows it also when the budget of a copy cannot be read, so that is no error (R12). A change that
    /// the main server has counts as one that waits then, unless an `offline.db` still has its answer.
    pub(crate) fn became(
        &self,
        store: &Store,
        row: &QueueRow,
        patch: bool,
        has_all: bool,
    ) -> Result<Before, Problem> {
        if row.state.waits() && !self.is_here(store, row).unwrap_or(false) {
            return Ok(Before::Waits(row.id));
        }
        let look = |sql: &Connection| first_answer(sql, &row.key, patch);
        let there = match self.in_kanz_db(store, look) {
            Err(failed) if self.role() == Role::Copy && is_of_the_machine(&failed) => {
                let there = self.was_in_kanz_db(store, look).unwrap_or(None);
                if there.is_none() && (row.state.waits() || row.version.is_some()) {
                    return Ok(Before::Waits(row.id));
                }
                there
            }
            there => there?,
        };
        if let Some(mut answer) = there {
            add_the_notes(&mut answer.effect.notes, &row.did.effect);
            return Ok(Before::Done(Box::new(Answered {
                value: to_value(&answer)?,
                of_this_file: !self.is_offline(),
            })));
        }
        // Somebody put an older file here. The log brings the change again, unless a backup took it away
        // there too, and only a copy that has everything can tell the one from the other.
        let version = match self.is_offline() {
            true => self.confirmed().budget().version,
            false => store.budget().version,
        };
        let is_behind = row.version > Some(version);
        if is_behind && !has_all && self.role() == Role::Copy {
            return Ok(Before::Waits(row.id));
        }
        Err(match (row.state, row.version) {
            (RowState::Saved, None) => {
                Problem::nothing_to_do("The budget was already as this change would leave it.")
            }
            (RowState::Saved, Some(_)) => Problem::refused(
                "This change was made, and the budget that is here now does not have it.",
            )
            .next("Make it again with another key."),
            (state, _) => {
                let refused = row.problem.as_deref();
                let refused = refused.and_then(|text| serde_json::from_str(text).ok());
                let mut refused = refused.unwrap_or_else(unreadable);
                if state == RowState::Conflict {
                    let is_kept =
                        format!("It is kept under Conflicts, with the number {}.", row.id);
                    refused.next = Some(match refused.next {
                        Some(next) => format!("{is_kept} {next}"),
                        None => is_kept,
                    });
                }
                refused
            }
        })
    }

    /// The answer to a write that is in the queue and that nobody waits for: it is safe here, and the
    /// main server gets it (R13).
    pub fn is_queued(&self, id: Id, patch: bool) -> Result<Answered, Problem> {
        self.is_queued_as(id, |key| {
            self.reading(|reading| first_answer(reading.sql, key, patch))
        })
    }

    /// The same for somebody who has the budget.
    pub(crate) fn is_queued_in(
        &self,
        budget: &Connection,
        id: Id,
        patch: bool,
    ) -> Result<Answered, Problem> {
        self.is_queued_as(id, |key| first_answer(budget, key, patch))
    }

    /// On `offline.db` it is the first answer, with the numbers that the change has there. What cannot be
    /// read there counts as not there: the change is safe, and the file is made again.
    fn is_queued_as(
        &self,
        id: Id,
        find: impl FnOnce(&str) -> Result<Option<WriteResult>, Problem>,
    ) -> Result<Answered, Problem> {
        let row = held(&self.machine).queued(id).map_err(problem)?;
        let row = row.ok_or_else(is_gone)?;
        let first = self.offline.as_ref().and_then(|offline| {
            find(&row.key).unwrap_or_else(|_| {
                offline.lacks_something();
                None
            })
        });
        let answer = match first {
            Some(mut first) => {
                add_the_notes(&mut first.effect.notes, &row.did.effect);
                WriteResult {
                    queued: true,
                    ..first
                }
            }
            None => self.only_queued(&row.operation, &row.did)?,
        };
        to_value(&answer).map(Answered::here)
    }

    /// The answer to a change that is in the queue and in no budget here. It has no number.
    pub(crate) fn only_queued(&self, operation: &str, did: &Did) -> Result<WriteResult, Problem> {
        let effect: kanz_ops::Effect = serde_json::from_str(&did.effect)
            .map_err(|_| Problem::new(Code::Internal, "The first result cannot be read."))?;
        let leaves = effect.leaves();
        let mut effect = WriteEffect::from(effect);
        // What it adds has a number that this machine guessed. By the time the main server has the
        // change that may be the number of something else.
        for (entity, all) in [
            (Entity::Account, &mut effect.accounts),
            (Entity::Category, &mut effect.categories),
        ] {
            for one in all {
                one.id = (one.id).filter(|id| !is_guessed(operation, did, entity, *id));
            }
        }
        Ok(WriteResult {
            did: did.did.clone(),
            leaves,
            effect,
            undo: None,
            change: None,
            version: self.budget().version,
            dry_run: false,
            queued: true,
            record: None,
            patch: None,
        })
    }

    /// Looks for every change of the queue in the budget that is here, at a start and after another file
    /// took its place (R14).
    pub(crate) fn look_for_the_queue(&self, store: &Store) -> Result<(), Problem> {
        let machine = held(&self.machine);
        let keys = machine.keys_without_a_version().map_err(problem)?;
        let budget = store.connection();
        for key in keys {
            if let Some(done) = log::by_key(budget, &key).map_err(problem)? {
                let at = self.clock().now().at;
                let over = machine.is_over(budget, &key, done.version, at);
                over.map_err(problem)?;
            }
        }
        Ok(())
    }

    /// Makes what waits here on a main server, in its order and with its keys (R43): it was a copy
    /// before. A change that does not fit any more is set aside. It is done before anybody is answered.
    pub fn make_what_waits(&self) -> Result<(), Problem> {
        if self.role() != Role::Main || !self.has_a_budget() {
            return Ok(());
        }
        let mut store = self.opened()?;
        self.make_all(&mut store)
    }

    pub(crate) fn make_all(&self, store: &mut Store) -> Result<(), Problem> {
        let waiting = held(&self.machine).waiting().map_err(problem)?;
        if !waiting.is_empty() {
            // The interest of the months that began since comes first, whatever waits (R32).
            let now = self.clock().now();
            self.add_all_interest(store, now, now.today)?;
        }
        for row in waiting {
            let write = self.steadily(store, |store| self.write_that_waits(store, &row))?;
            if let Some((write, input)) = write {
                // It says that the row is over too.
                self.make_in(store, &write, input, |_, _| Ok(()))?;
            }
        }
        Ok(())
    }

    /// The write of a row that waits, when it can still be made here.
    fn write_that_waits(
        &self,
        store: &Store,
        row: &QueueRow,
    ) -> Result<Option<(Write<'static>, Value)>, Problem> {
        if self.is_here(store, row)? {
            return Ok(None);
        }
        let Some((operation, input)) = self.asks(row, &BTreeSet::new())? else {
            let why = as_json(&unreadable())?;
            held(&self.machine)
                .set_aside(row.id, Why::Unreadable, &why)
                .map_err(problem)?;
            return Ok(None);
        };
        let now = self.clock().now();
        let made = Made {
            at: Some(row.made_at),
            on: row.made_on,
        };
        let today = ThatDay {
            at: now.at,
            today: now.today,
        };
        let made = self.made_there(store, made, Some(today))?;
        if !self.still_fits(store, row, operation, made, input.clone())? {
            return Ok(None);
        }
        // First, or after a crash R14 would take it for the change of another machine.
        held(&self.machine).mark_sent(row.id).map_err(problem)?;
        Ok(Some((self.write_of(row, operation, made), input)))
    }
}

/// Whether a change that waits adds a record, and this machine gave it its number. Undo and Redo bring
/// back what the main server has numbered already.
fn is_guessed(operation: &str, did: &Did, entity: Entity, id: Id) -> bool {
    let is_new = |touch: &Touch| (touch.entity, touch.record) == (entity, id) && !touch.replaces;
    !["undo", "redo"].contains(&operation) && did.touches.iter().any(is_new)
}

/// Adds the notes that the caller was to get of the first effect. The main server plans from the exact
/// input, so it does not know what was looked up here.
fn add_the_notes(notes: &mut Vec<String>, first: &str) {
    let Ok(first) = serde_json::from_str::<kanz_ops::Effect>(first) else {
        return;
    };
    let more = first.notes.into_iter();
    let more: Vec<_> = more.filter(|note| !notes.contains(note)).collect();
    notes.splice(0..0, more);
}

fn with_the_notes(effect: &str, first: &str) -> String {
    let Ok(mut now) = serde_json::from_str::<kanz_ops::Effect>(effect) else {
        return effect.to_owned();
    };
    add_the_notes(&mut now.notes, first);
    serde_json::to_string(&now).unwrap_or_else(|_| effect.to_owned())
}

impl From<Before> for Found {
    fn from(before: Before) -> Self {
        match before {
            Before::Done(answer) => Self::Answered(*answer),
            Before::Waits(id) => Self::Queued(id),
        }
    }
}
