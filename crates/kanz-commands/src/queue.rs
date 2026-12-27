//! What a copy does with a change of its own: it is checked, made exact and queued, sent, and over once
//! the log has brought it (R12 to R31 in `docs/architecture/sync.md`). `kanz-sync` sends it and says
//! what came of that.

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::atomic::Ordering;

use kanz_core::{Date, Id};
use kanz_ops::{Code, Door, Problem, is_a_version};
use kanz_store::{
    Did, Given, Made, Numbered, QueueRow, Queued, RowState, Store, StoreError, Why, guessed, log,
    row_beside, step,
};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::commands::{
    Before, Caller, Role, Wanted, Who, Worked, Write, first_answer, held, kept, to_value,
};
use crate::compare::{Compared, Tried, touches, uses};
use crate::conflicts::{CANNOT_FIND, MAKE_IT_AGAIN};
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

/// What there is of a write that has its turn.
pub enum Begun {
    Found(Found),
    /// It is new, and this goes to the main server now.
    Sends(Id, Box<ToSend>),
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

/// What an undo or a redo is about, when that has no number in the budget.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TakesBack {
    /// A change that had nothing to do.
    Nothing,
    /// The same as far as it is known now: that one still waits.
    NothingYet,
    Something,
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

fn did(operation: &Operation, worked: &Worked, based_on: u64) -> Result<Did, Problem> {
    Ok(Did {
        based_on,
        did: worked.did.clone(),
        effect: kept(&worked.effect)?,
        touches: touches(operation, worked),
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

/// A backup that was restored took a change away (R45), and this machine did not keep what was asked.
pub(crate) fn taken_away() -> Problem {
    Problem::refused("This change was made, and the budget that is here now does not have it.")
        .next("Make it again with another key.")
}

/// The answer to a change that is in the queue and in no budget here. It has no number. `version` is the one
/// of the budget that its caller had.
pub(crate) fn only_queued(did: &Did, version: u64) -> Result<WriteResult, Problem> {
    let effect: kanz_ops::Effect = serde_json::from_str(&did.effect)
        .map_err(|_| Problem::new(Code::Internal, "The first result cannot be read."))?;
    let leaves = effect.leaves();
    let mut effect = WriteEffect::from(effect);
    // What it adds has a number that this machine guessed. By the time the main server has the
    // change that may be the number of something else.
    let guessed = guessed(&did.touches);
    for one in (effect.accounts.iter_mut()).chain(&mut effect.categories) {
        one.id = one.id.filter(|id| !guessed.contains(id));
    }
    Ok(WriteResult {
        did: did.did.clone(),
        leaves,
        effect,
        undo: None,
        change: None,
        version,
        dry_run: false,
        queued: true,
        record: None,
        patch: None,
    })
}

/// The answer to a change that is in the queue beside the budget at `path`, when `failed` keeps everybody from
/// that budget. Its caller is never told of that alone: whoever hears that it went wrong makes the change
/// once more (R12). One that the main server has by now counts as queued, as for any budget that is lost.
///
/// Without a row the queue left with its budget, as when another main server is followed since. The change may
/// have been made by the one before.
pub fn answer_without_a_budget(
    path: &Path,
    id: Id,
    version: u64,
    failed: Problem,
) -> Result<Answered, Problem> {
    let row = row_beside(path, id);
    if matches!(row, Ok(None)) {
        return Err(failed.next(
            "Your change may have gone with the budget that was here before. Look on its main server before \
             you make it again.",
        ));
    }
    let is_kept = |row: &QueueRow| row.state.waits() || row.state == RowState::Saved;
    let answer =
        (row.ok().flatten().filter(is_kept)).and_then(|row| only_queued(&row.did, version).ok());
    match answer {
        Some(answer) => to_value(&answer).map(Answered::here),
        None => Err(failed.next(
            "Your change is kept on this computer. Look at the budget before you make it again.",
        )),
    }
}

/// A row with a number that means nothing, or that this version of Kanz cannot read.
pub(crate) fn unreadable() -> Problem {
    Problem::refused(CANNOT_FIND).next(MAKE_IT_AGAIN)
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

/// A row that is not in the queue yet, and what goes to the main server of it.
type Prepared = (Queued, Box<ToSend>);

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

    /// The same as [`Self::begin`] for one that is sent later. A copy that has no connection makes its changes
    /// on an `offline.db`, and they are queued with their numbers there. So only tests come here.
    pub fn queue(&self, asked: &Asked, main: Option<&Main>) -> Result<Option<Found>, Problem> {
        let begun = self.begin_as(RowState::Queued, asked, main)?;
        Ok(begun.map(|begun| match begun {
            Begun::Found(found) => found,
            Begun::Sends(id, _) => Found::Queued(id),
        }))
    }

    /// Checks a write on the budget of the copy, makes it exact and puts it into the queue. It has its
    /// turn: every change before it is in the budget here or was refused (R47). So it goes to the main server
    /// right away, and is on the disk as `sent` when this returns (R12).
    ///
    /// Nothing when this machine does not follow `main` any more, or not by that join (R54). It is
    /// compared while nobody can join or leave: what is made for one main server never goes to another.
    pub fn begin(&self, asked: &Asked, main: Option<&Main>) -> Result<Option<Begun>, Problem> {
        self.begin_as(RowState::Sent, asked, main)
    }

    fn begin_as(
        &self,
        state: RowState,
        asked: &Asked,
        main: Option<&Main>,
    ) -> Result<Option<Begun>, Problem> {
        let mut input = asked.input.clone();
        let envelope = Envelope::take(&mut input)?;
        made::may_tell(&envelope, asked.caller.who)?;
        let mut store = self.store_for(asked.caller.who)?;
        let row = self.steadily(&mut store, |store| {
            self.to_queue(store, asked, &envelope, &input, main)
        })?;
        let (row, sends) = match row {
            ControlFlow::Break(found) => return Ok(found.map(Begun::Found)),
            ControlFlow::Continue(row) => row,
        };
        // Nothing asks for this again, whatever becomes of the budget file.
        let machine = held(&self.machine);
        let id = match state {
            RowState::Sent => machine.queue_as_sent(&row),
            _ => machine.queue(&row),
        };
        let id = id.map_err(not_queued)?;
        self.has_a_queue.store(true, Ordering::Release);
        Ok(Some(Begun::Sends(id, sends)))
    }

    /// The row that a write gets in the queue, and what goes to the main server of it. Or what there is to say of
    /// it without one.
    fn to_queue(
        &self,
        store: &Store,
        asked: &Asked,
        envelope: &Envelope,
        input: &Value,
        main: Option<&Main>,
    ) -> Result<ControlFlow<Option<Found>, Prepared>, Problem> {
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
        let mut envelope = envelope.clone();
        let (input, of_others) =
            self.as_it_is_here(asked.operation, input.clone(), &mut envelope)?;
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
            of_others,
        };
        let worked = self.work_out(store, version, &write, input)?;
        let row = self.row_of(&write, &worked, version)?;
        let sends = Box::new(ToSend {
            operation: asked.operation,
            body: body(
                worked.exact,
                &row.key,
                row.reason.as_deref(),
                version,
                write.made,
            ),
            key: row.key.clone(),
            door: row.door.clone(),
            based_on: version,
        });
        Ok(ControlFlow::Continue((row, sends)))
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

    pub(crate) fn made_there(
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
        if !self.still_follows(main)? {
            return Ok(Next::Another);
        }
        let Some(row) = held(&self.machine).queued(id).map_err(problem)? else {
            return Ok(Next::Over);
        };
        if !row.state.waits() {
            return Ok(Next::Over);
        }
        let day = main.map(|main| main.day);
        let asks = self.steadily(&mut store, |store| self.asks_here(store, &row, day))?;
        let Some((operation, input, made)) = asks else {
            return Ok(Next::Over);
        };
        let version = store.budget().version;
        let today = day.map_or(self.clock().now().today, |day| day.today);
        if let Some(asked) = asked {
            if row.did.based_on != version {
                self.as_it_is_made_on(&mut store, made, today, |store| {
                    self.check_again(store, &row, asked, (made, version), input.clone())
                })?;
            }
        } else if !self.still_fits(&mut store, &row, operation, (made, today), input.clone())? {
            return Ok(Next::Over);
        }
        held(&self.machine).mark_sent(id).map_err(problem)?;
        Ok(Next::Send(Box::new(ToSend {
            operation,
            body: body(input, &row.key, row.reason.as_deref(), version, made),
            key: row.key,
            door: row.door,
            based_on: version,
        })))
    }

    /// What a row that waits asks for, and when it counts as made where it is `day`. Nothing when it is over.
    fn asks_here(
        &self,
        store: &Store,
        row: &QueueRow,
        day: Option<ThatDay>,
    ) -> Result<Option<(&'static Operation, Value, Made)>, Problem> {
        if self.is_here(store, row)? {
            return Ok(None);
        }
        // R21: what was made on an `offline.db` is sent with the numbers that it has by now.
        let Some((operation, input)) = self.asks(row)? else {
            self.cannot_be_read(store, row)?;
            return Ok(None);
        };
        let made = Made {
            at: Some(row.made_at),
            on: row.made_on,
        };
        Ok(Some((operation, input, self.made_there(store, made, day)?)))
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
        (made, version): (Made, u64),
        exact: Value,
    ) -> Result<(), Problem> {
        let mut input = asked.input.clone();
        let mut envelope = Envelope::take(&mut input)?;
        let (input, of_others) = self.as_it_is_here(asked.operation, input, &mut envelope)?;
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
            of_others,
        };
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
            of_others: BTreeSet::new(),
        }
    }

    /// Compares a change that nobody waits for (R25). One that does not fit any more is set aside, and
    /// one that has nothing left to do is over (R27). `today` is the day at the main server.
    fn still_fits(
        &self,
        store: &mut Store,
        row: &QueueRow,
        operation: &'static Operation,
        (made, today): (Made, Date),
        input: Value,
    ) -> Result<bool, Problem> {
        let write = self.write_of(row, operation, made);
        let compared = self.as_it_is_made_on(store, made, today, |store| {
            self.compare(store, row, &write, input.clone(), &Tried::default())
        })?;
        self.decide(row.id, compared, store.budget().version)
    }

    /// Writes down what became of a change that nobody waits for, and answers whether it is to be made.
    /// `version` is that of `kanz.db`, on which it was decided.
    pub(crate) fn decide(&self, id: Id, compared: Compared, version: u64) -> Result<bool, Problem> {
        // Nothing is noted of what was read from another file.
        self.confirmed().was_in_place()?;
        let at = self.clock().now().at;
        match compared {
            Compared::Fits(_) => return Ok(true),
            Compared::NothingToDo => {
                held(&self.machine)
                    .had_nothing_to_do(id, at)
                    .map_err(problem)?;
            }
            Compared::CountsAs(that_one) => {
                let counts = held(&self.machine).counts_as(id, that_one, version, at);
                self.let_go(&counts.map_err(problem)?);
            }
            Compared::Refused(refused) => self.set_aside(id, Why::Refused, &refused)?,
            Compared::Changed(others) => {
                self.set_aside(id, Why::Changed, &problem(StoreError::Stale(others)))?;
            }
        }
        Ok(false)
    }

    /// A row has a number that stands for nothing. It is set aside, but for one that takes back nothing.
    pub(crate) fn cannot_be_read(&self, store: &Store, row: &QueueRow) -> Result<(), Problem> {
        match self.takes_back(store, row, &Tried::default())? {
            // What it is about can still be made, so it goes on waiting like that one.
            TakesBack::NothingYet if self.is_offline() => Ok(()),
            TakesBack::Nothing => {
                let version = self.confirmed().last_version();
                self.decide(row.id, Compared::NothingToDo, version)?;
                Ok(())
            }
            TakesBack::NothingYet | TakesBack::Something => {
                self.set_aside(row.id, Why::Unreadable, &unreadable())
            }
        }
    }

    /// Whether an undo or a redo is about a change of this machine that had nothing to do, since somebody else
    /// did the same. Then nothing is left to do of it either, and what the other one did stands. One that says
    /// what becomes of later changes is about those too.
    pub(crate) fn takes_back(
        &self,
        store: &Store,
        row: &QueueRow,
        tried: &Tried,
    ) -> Result<TakesBack, Problem> {
        let Some((operation, input)) = asks(row) else {
            return Ok(TakesBack::Something);
        };
        let is_plain = ["undo", "redo"].contains(&operation.name()) && input["choice"].is_null();
        let Some(change) = input["change"].as_i64().filter(|_| is_plain) else {
            return Ok(TakesBack::Something);
        };
        let made = held(&self.machine).queued_with(change).map_err(problem)?;
        let Some(made) = made else {
            return Ok(TakesBack::Something);
        };
        let made = self.own(Some(&made.key), tried)?.unwrap_or(made);
        let is_here = log::by_key(store.connection(), &made.key).map_err(problem)?;
        Ok(match (made.state, made.version, is_here) {
            (RowState::Saved, None, None) => TakesBack::Nothing,
            (RowState::Queued | RowState::Sent, None, None) => TakesBack::NothingYet,
            _ => TakesBack::Something,
        })
    }

    /// Sets a change aside with all that depends on it (R29).
    pub(crate) fn set_aside(&self, id: Id, why: Why, refused: &Problem) -> Result<(), Problem> {
        let refused = as_json(refused)?;
        let machine = held(&self.machine);
        machine.set_aside(id, why, &refused, &uses).map_err(problem)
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
            machine.set_aside(id, Why::Refused, &as_json(refused)?, &uses)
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
            true => self.confirmed().last_version(),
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
            (RowState::Saved, Some(_)) => taken_away(),
            _ => self.why_it_waits(row)?,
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
        let given = held(&self.machine).given(&row.key).map_err(problem)?;
        let first = self.offline.as_ref().and_then(|offline| {
            find(&row.key).unwrap_or_else(|_| {
                offline.lacks_something();
                None
            })
        });
        // The file may still have one that was refused, under the key that this one has now (R31). The number is
        // that of this one.
        let own = given.get(Numbered::Change, 0);
        let first = first.filter(|first| first.change == own);
        let answer = match first {
            Some(mut first) => {
                add_the_notes(&mut first.effect.notes, &row.did.effect);
                WriteResult {
                    queued: true,
                    ..first
                }
            }
            None => only_queued(&row.did, self.budget().version)?,
        };
        to_value(&answer).map(Answered::here)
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

    /// Makes what waits here on a main server that was a copy before (R43). It is done before anybody is
    /// answered.
    pub fn make_what_waits(&self) -> Result<(), Problem> {
        if self.role() != Role::Main || !self.has_a_budget() {
            return Ok(());
        }
        let mut store = self.opened()?;
        self.make_all(&mut store)
    }

    /// The same for one who has the store: in the order of the queue and with the keys that the changes
    /// have. One that does not fit any more is set aside. It goes on until nothing waits, since a change that
    /// is made can let go of others. What cannot be made now, as on a full disk, is tried again before the next
    /// write and by the next start.
    pub(crate) fn make_all(&self, store: &mut Store) -> Result<(), Problem> {
        let made = self.make_each(store);
        self.is_unmade.store(made.is_err(), Ordering::Release);
        made
    }

    fn make_each(&self, store: &mut Store) -> Result<(), Problem> {
        let waiting = || held(&self.machine).waiting().map_err(problem);
        let mut rows = waiting()?;
        if !rows.is_empty() {
            // The interest of the months that began since comes first, whatever waits (R32).
            let now = self.clock().now();
            self.add_all_interest(store, now, now.today)?;
        }
        while !rows.is_empty() {
            for row in rows {
                // One before it may have taken it out of the queue (R29).
                let row = held(&self.machine).queued(row.id).map_err(problem)?;
                if let Some(row) = row.filter(|row| row.state.waits()) {
                    self.make_what_waited(store, &row)?;
                }
            }
            rows = waiting()?;
        }
        Ok(())
    }

    /// Makes one change that waits on this main server, or says what became of it.
    fn make_what_waited(&self, store: &mut Store, row: &QueueRow) -> Result<(), Problem> {
        let now = self.clock().now();
        let day = ThatDay {
            at: now.at,
            today: now.today,
        };
        let asks = self.steadily(store, |store| self.asks_here(store, row, Some(day)))?;
        let Some((operation, input, made)) = asks else {
            return Ok(());
        };
        if !self.still_fits(store, row, operation, (made, now.today), input.clone())? {
            return Ok(());
        }
        // First, or after a crash R14 would take it for the change of another machine.
        held(&self.machine).mark_sent(row.id).map_err(problem)?;
        let write = self.write_of(row, operation, made);
        let answer = self.make_in(store, &write, input, |_, _| Ok(()))?;
        step("the change that waited is saved");
        self.ends_its_row(store, &write, &answer);
        Ok(())
    }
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
