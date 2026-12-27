//! Whether a change that waited still means what its maker meant (R23 to R28 in
//! `docs/architecture/sync.md`). It is planned on the budget as it is now, and what others did since to
//! something it rests on is looked for in the log.
//!
//! It is asked before a change is sent, when `offline.db` is made again, on a main server that was a copy,
//! and for the list of conflicts. A main server compares one number and leaves the rest to the copy (R26).

use std::collections::{BTreeMap, BTreeSet};

use kanz_core::{Change, Counts, Entity, Id, fold};
use kanz_ops::{Code, Problem};
use kanz_store::log::{self, Later};
use kanz_store::{
    ChangeHead, Does, QueueRow, REAL_NUMBERS_END, Real, RowState, Store, Subject, Touch, guessed,
};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::commands::{Worked, Write, held};
use crate::gone::{Gone, gone};
use crate::queue::{asks, is_of_the_machine};
use crate::{Commands, Operation, problem, temporary_numbers};

/// What there is to say of a change on a budget.
pub(crate) enum Compared {
    /// It can be made there.
    Fits(Box<Worked>),
    /// Every record is already as it would leave it (R27).
    NothingToDo,
    /// It makes a group or a category that somebody else made too, and counts as that one (R28).
    CountsAs((Entity, Id)),
    Refused(Problem),
    /// Somebody changed what it rests on, newest first.
    Changed(Vec<ChangeHead>),
}

/// What is only tried on a budget and thrown away again, for the list of conflicts.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tried {
    /// What the temporary numbers of it stand for there.
    pub(crate) numbers: BTreeMap<Id, Real>,
    /// Its rows, by their keys, as they are by then.
    pub(crate) rows: BTreeMap<String, QueueRow>,
    /// The numbers that its changes got there, and the temporary ones that they had before, if any.
    pub(crate) changes: BTreeMap<Id, Option<Id>>,
    /// The last place in the queue when it was read for this. Nothing when the budget has all that waits.
    pub(crate) last: Option<i64>,
}

/// How whoever made a change knew something that it rests on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Knew {
    /// It is the thing that was in front of them.
    It,
    /// They made a group or a category that counts as one of somebody else since (R28). They knew it, and
    /// what is about it, by this temporary number, and as something new.
    AsNew(Id),
    /// It is about such a group or category, and they never saw it.
    Nothing,
}

/// What a change touches, and whether it adds to that or replaces it (R23). What is worked out from every
/// transaction of an account rests on all of them (R24). An undo rests on what the change did that it takes
/// back, but for assigned amounts: those go back by their difference, whatever they are by then.
pub(crate) fn touches(operation: &Operation, worked: &Worked) -> Vec<Touch> {
    let takes_back = &worked.takes_back.did;
    touches_of(operation, &worked.exact, &worked.changes, takes_back)
}

/// The same for what is in the log. `takes_back` is what the change did that an undo or a redo is about.
pub(crate) fn touches_of(
    operation: &Operation,
    exact: &Value,
    changes: &[Change],
    takes_back: &[Change],
) -> Vec<Touch> {
    let given = |field: &str| exact.get(field).is_some_and(|value| !value.is_null());
    let sets = operation.name() == "assign" && (given("amount") || given("like"));
    // What comes back has the number that it had, and nobody else can have that one.
    let is_again = ["undo", "redo"].contains(&operation.name());
    // The transaction that balances an undo is a new one all the same.
    let balances = is_again && exact["choice"] == json!("balance");
    let of = |change: &Change| Touch::of(change, Does::Makes).on;
    let comes_back = |change: &Change| {
        is_again && !(balances && takes_back.iter().all(|one| of(one) != of(change)))
    };
    let does = |change: &Change| match change.entity() {
        Entity::Assignment if !sets => Does::Adds,
        _ if !change.makes_a_record() => Does::Replaces,
        _ if comes_back(change) => Does::Adds,
        _ => Does::Makes,
    };
    let mut touches: Vec<_> = (changes.iter())
        .map(|change| Touch::of(change, does(change)))
        .collect();
    let goes_back = takes_back
        .iter()
        .filter(|change| change.entity() != Entity::Assignment);
    touches.extend(goes_back.map(|change| Touch::of(change, Does::Replaces)));
    let adjusts = operation.name() == "reconcile" && exact["adjust"] == json!(true);
    let counted = exact["account"].as_i64().filter(|_| adjusts);
    let accounts = changes.iter().flat_map(|change| match change {
        Change::Transaction(delta) => [delta.before.as_ref(), delta.after.as_ref()],
        _ => [None, None],
    });
    let mut accounts: BTreeSet<Id> = accounts.flatten().map(|one| one.account).collect();
    accounts.extend(counted);
    touches.extend(accounts.into_iter().map(|account| Touch {
        on: Subject::TransactionsOf(account),
        does: match counted == Some(account) {
            true => Does::Replaces,
            false => Does::Adds,
        },
    }));
    touches
}

/// The temporary numbers that a row needs others for (R29).
pub(crate) fn uses(row: &QueueRow) -> BTreeSet<Id> {
    asks(row).map_or_else(BTreeSet::new, |(operation, input)| {
        temporary_numbers(operation, &input)
    })
}

/// Whether a change takes something from a group or a category, or from what is about it.
fn is_about(change: &Change, id: Id) -> bool {
    let had = match change {
        Change::Category(delta) => (delta.before.as_ref()).is_some_and(|one| one.group == id),
        Change::Loan(delta) => (delta.before.as_ref()).is_some_and(|one| one.category == Some(id)),
        Change::Transaction(delta) => (delta.before.as_ref()).is_some_and(|one| {
            let mut lines = one.lines.iter();
            lines.any(|line| line.category == Counts::Category(id))
        }),
        Change::Settings(_)
        | Change::Account(_)
        | Change::Group(_)
        | Change::Target(_)
        | Change::Assignment(_)
        | Change::Note(_) => false,
    };
    had || Touch::of(change, Does::Replaces).on.number() == id
}

/// The name of an account, a group or a category before a change of it, and after. The categories of each
/// group have names of their own, so that is there too.
fn names(change: &Change) -> [Option<(Option<Id>, String)>; 2] {
    match change {
        Change::Account(delta) => {
            [&delta.before, &delta.after].map(|one| Some((None, fold(&one.as_ref()?.name))))
        }
        Change::Group(delta) => {
            [&delta.before, &delta.after].map(|one| Some((None, fold(&one.as_ref()?.name))))
        }
        Change::Category(delta) => [&delta.before, &delta.after].map(|one| {
            let one = one.as_ref()?;
            Some((Some(one.group), fold(&one.name)))
        }),
        _ => [None, None],
    }
}

/// Refuses a form whose records were changed since `based_on`, up to the version `seen`. What is about a
/// group or a category in `of_others` was never on the screen it was opened from (R28).
pub(crate) fn unchanged_since(
    store: &Store,
    changes: &[Change],
    based_on: u64,
    seen: u64,
    of_others: &BTreeSet<Id>,
) -> Result<(), Problem> {
    let is_new = |change: &Change| of_others.iter().any(|id| is_about(change, *id));
    let (new, known): (Vec<_>, Vec<_>) = changes.iter().cloned().partition(is_new);
    store
        .unchanged_since(&known, based_on, seen)
        .map_err(problem)?;
    store.unchanged_since(&new, 0, seen).map_err(problem)
}

impl Commands {
    /// What there is to say of a change of the queue on this budget, for one that nobody waits for. `input`
    /// has the numbers of the file that it is planned on, and `tried` what is only tried there.
    ///
    /// It fails only for what is wrong with this machine.
    pub(crate) fn compare(
        &self,
        store: &Store,
        row: &QueueRow,
        write: &Write<'_>,
        input: Value,
        tried: &Tried,
    ) -> Result<Compared, Problem> {
        match self.work_out(store, store.budget().version, write, input.clone()) {
            Ok(worked) => {
                let others =
                    self.done_by_others(store, row, write.operation, Some(&worked), tried)?;
                Ok(match others.is_empty() {
                    true => Compared::Fits(Box::new(worked)),
                    false => Compared::Changed(newest_first(store, &others)?),
                })
            }
            Err(refused) => self.refused(store, row, write.operation, &input, refused, tried),
        }
    }

    /// The same for one that was refused.
    pub(crate) fn refused(
        &self,
        store: &Store,
        row: &QueueRow,
        operation: &Operation,
        input: &Value,
        refused: Problem,
        tried: &Tried,
    ) -> Result<Compared, Problem> {
        if refused.code == Code::NothingToDo {
            return Ok(Compared::NothingToDo);
        }
        if is_of_the_machine(&refused) {
            return Err(refused);
        }
        let is_new = operation.name() == "manage_setup" && input["action"] == json!("add");
        let same = refused.clue.as_ref().and_then(|clue| clue.has_the_name);
        let same =
            same.filter(|(entity, _)| is_new && [Entity::Group, Entity::Category].contains(entity));
        Ok(match same {
            Some(same) if self.is_the_same_one(store, row, same, tried)? => {
                Compared::CountsAs(same)
            }
            _ => match gone(store.connection(), operation, input, refused)? {
                Gone::AsAsked => Compared::NothingToDo,
                Gone::Refused(refused) => Compared::Refused(refused),
            },
        })
    }

    /// What was done to something that a change rests on, since it was made and by somebody whose changes
    /// its maker had not in front of them (R24, R25). `worked` is what it does now, when that is not refused.
    pub(crate) fn done_by_others(
        &self,
        store: &Store,
        row: &QueueRow,
        operation: &Operation,
        worked: Option<&Worked>,
        tried: &Tried,
    ) -> Result<Vec<Later>, Problem> {
        let mut found = Vec::new();
        for (on, knew) in self.rests_on(row, operation, worked, tried)? {
            let since = match knew {
                Knew::It => row.did.based_on,
                Knew::AsNew(_) | Knew::Nothing => 0,
            };
            let later = log::done_to(store.connection(), on, since).map_err(problem)?;
            found.extend(self.not_known(store, row, (on, knew), later, tried)?);
        }
        // An undo takes later changes with it. Those that its maker had not in front of them are somebody else's
        // work, whatever they did.
        for version in worked.iter().flat_map(|worked| &worked.takes_back.with) {
            let done = log::done_at(store.connection(), *version).map_err(problem)?;
            let Some(done) = done.filter(|done| done.version > row.did.based_on) else {
                continue;
            };
            let own = self.own(done.key.as_deref(), tried)?;
            if !own.is_some_and(|own| row.was_made_with(&own)) && !found.contains(&done) {
                found.push(done);
            }
        }
        Ok(found)
    }

    /// The change of this machine that has a key, as it is by now.
    pub(crate) fn own(
        &self,
        key: Option<&str>,
        tried: &Tried,
    ) -> Result<Option<QueueRow>, Problem> {
        let Some(key) = key else { return Ok(None) };
        match tried.rows.get(key) {
            Some(row) => Ok(Some(row.clone())),
            None => held(&self.machine).queued_as(key).map_err(problem),
        }
    }

    /// What temporary numbers stand for, with those of what is only tried.
    pub(crate) fn numbers_there(
        &self,
        mut temporary: BTreeSet<Id>,
        tried: &Tried,
    ) -> Result<BTreeMap<Id, Real>, Problem> {
        let known = |id: &Id| Some((*id, *tried.numbers.get(id)?));
        let mut found = BTreeMap::from_iter(temporary.iter().filter_map(known));
        temporary.retain(|id| !found.contains_key(id));
        found.extend(self.numbers_here(temporary)?);
        Ok(found)
    }

    /// Everything that a change rests on: what it replaced when it was made, and what it would replace now
    /// (R24). It has the numbers of the file here.
    fn rests_on(
        &self,
        row: &QueueRow,
        operation: &Operation,
        worked: Option<&Worked>,
        tried: &Tried,
    ) -> Result<BTreeMap<Subject, Knew>, Problem> {
        let mut numbers = uses(row);
        numbers.extend(row.did.touches.iter().map(|touch| touch.on.number()));
        let known = self.numbers_there(numbers, tried)?;
        let is_new = |real: &&Real| real.is_of_another && real.since > row.did.based_on;
        let guessed = guessed(&row.did.touches);
        let mut rests_on = BTreeMap::new();
        for touch in row.did.touches.iter().filter(|touch| touch.replaces()) {
            let number = touch.on.number();
            if guessed.contains(&number) {
                continue;
            }
            if number <= REAL_NUMBERS_END {
                rests_on.entry(touch.on).or_insert(Knew::It);
            } else if let Some(real) = known.get(&number)
                && let Some(on) = touch.on.numbered(|_| Some(real.number))
            {
                let knew = match is_new(&real) {
                    true => Knew::AsNew(number),
                    false => Knew::It,
                };
                rests_on.insert(on, knew);
            }
        }
        let Some(worked) = worked else {
            return Ok(rests_on);
        };
        let of_others = BTreeSet::from_iter(known.values().filter(is_new).map(|real| real.number));
        let now = touches(operation, worked);
        let mut never_seen = BTreeSet::new();
        for change in &worked.changes {
            if of_others.iter().any(|id| is_about(change, *id)) {
                never_seen.insert(Touch::of(change, Does::Replaces).on);
            }
        }
        for touch in now.into_iter().filter(|touch| touch.replaces()) {
            let knew = match never_seen.contains(&touch.on) {
                true => Knew::Nothing,
                false => Knew::It,
            };
            rests_on.entry(touch.on).or_insert(knew);
        }
        Ok(rests_on)
    }

    /// Those that whoever made a change did not know of, among the later changes of something it rests on.
    ///
    /// They knew what this machine had done before them. They also knew what was there when an earlier
    /// change of this machine replaced the same thing, once that one was sent: a person chose it over the
    /// others, and this one was made on top of it. That goes for a change without a reason of its own. One
    /// that a person has to choose about shows everything.
    fn not_known(
        &self,
        store: &Store,
        row: &QueueRow,
        (on, knew): (Subject, Knew),
        later: Vec<Later>,
        tried: &Tried,
    ) -> Result<Vec<Later>, Problem> {
        let is_asked_about = !(row.state.waits() || row.only_waits());
        let mut until = 0;
        let mut others = Vec::new();
        for one in later {
            let own = self.own(one.key.as_deref(), tried)?;
            let Some(own) = own.filter(|own| knew != Knew::Nothing && row.was_made_with(own))
            else {
                others.push(one);
                continue;
            };
            let same = self.does_to(&own, on, knew, tried)?;
            if matches!(knew, Knew::AsNew(_)) && same.is_none() {
                // It was done to the one of somebody else, by the number of that one.
                others.push(one);
                continue;
            }
            let is_out = matches!(own.state, RowState::Conflict | RowState::Dropped);
            if !is_asked_about && !is_out && same == Some(Does::Replaces) {
                until = until.max(one.version);
            }
        }
        if !is_asked_about && knew == Knew::It && !others.is_empty() {
            // The log has nothing of one that was kept when the budget had it already.
            for own in self.kept_for_nothing(store, row.did.based_on, tried)? {
                if row.was_made_with(&own)
                    && self.does_to(&own, on, knew, tried)? == Some(Does::Replaces)
                {
                    until = until.max(own.did.based_on);
                }
            }
        }
        others.retain(|one| one.version > until);
        Ok(others)
    }

    /// Those that had nothing to do. An `offline.db` is made with all that waits, so there it is what waits and is
    /// not in the file too.
    fn kept_for_nothing(
        &self,
        store: &Store,
        after: u64,
        tried: &Tried,
    ) -> Result<Vec<QueueRow>, Problem> {
        let mut kept = Vec::new();
        let rows = held(&self.machine).kept_without_a_version(after);
        for row in rows.map_err(problem)? {
            let is_there = log::by_key(store.connection(), &row.key).map_err(problem)?;
            let had_nothing = row.state == RowState::Saved || self.is_offline();
            if is_there.is_none() && had_nothing {
                kept.push(row);
            }
        }
        let of_the_try = tried.rows.values();
        let of_the_try = of_the_try.filter(|row| row.state == RowState::Saved);
        kept.extend(of_the_try.filter(|row| row.did.based_on > after).cloned());
        Ok(kept)
    }

    /// What a change of this machine does to something, by the number that `knew` says.
    fn does_to(
        &self,
        own: &QueueRow,
        on: Subject,
        knew: Knew,
        tried: &Tried,
    ) -> Result<Option<Does>, Problem> {
        let numbers = own.did.touches.iter().map(|touch| touch.on.number());
        let known = self.numbers_there(numbers.collect(), tried)?;
        let guessed = guessed(&own.did.touches);
        let by = |touch: &&Touch| match knew {
            Knew::AsNew(number) => touch.on.number() == number,
            Knew::It | Knew::Nothing => !guessed.contains(&touch.on.number()),
        };
        let number = |id| match id > REAL_NUMBERS_END {
            true => known.get(&id).map(|real| real.number),
            false => Some(id),
        };
        let same = own.did.touches.iter().filter(by);
        let same = same.filter(|touch| touch.on.numbered(number) == Some(on));
        Ok(same
            .map(|touch| touch.does)
            .max_by_key(|does| *does == Does::Replaces))
    }

    /// Whether a new group or category, which is refused because of its name, is the one of somebody else
    /// that has it: it was given that name since, and whoever made the change had not seen it (R28).
    fn is_the_same_one(
        &self,
        store: &Store,
        row: &QueueRow,
        (entity, id): (Entity, Id),
        tried: &Tried,
    ) -> Result<bool, Problem> {
        // They made the group too, and so they saw nothing that is in the one of somebody else.
        let known = self.numbers_there(uses(row), tried)?;
        let mut groups = known.values();
        if entity == Entity::Category
            && groups.any(|real| real.is_of_another && real.since > row.did.based_on)
        {
            return Ok(true);
        }
        let named = named_by(store.connection(), (entity, id), false)?;
        let Some(named) = named.filter(|named| named.version > row.did.based_on) else {
            return Ok(false);
        };
        let own = self.own(named.key.as_deref(), tried)?;
        Ok(!own.is_some_and(|own| row.was_made_with(&own)))
    }
}

/// The changes of these, for a person.
pub(crate) fn newest_first(store: &Store, later: &[Later]) -> Result<Vec<ChangeHead>, Problem> {
    let changes = later.iter().map(|one| one.change).collect();
    log::newest_first(store.connection(), changes).map_err(problem)
}

/// What gave an account, a group or a category the name that it has. With `or_put_there` it is what moved a
/// category into its group, when that was later.
pub(crate) fn named_by(
    sql: &Connection,
    (entity, id): (Entity, Id),
    or_put_there: bool,
) -> Result<Option<Later>, Problem> {
    let mut all = log::done_to(sql, Subject::Record(entity, id), 0).map_err(problem)?;
    all.sort_by_key(|one| std::cmp::Reverse(one.version));
    for one in all {
        let rows = log::rows(sql, one.version).map_err(problem)?;
        let did = (rows.iter()).find(|change| (change.entity(), change.id()) == (entity, id));
        let [before, after] = did.map(names).unwrap_or_default();
        let name = |name: &Option<(Option<Id>, String)>| name.clone().map(|(_, name)| name);
        if name(&before) != name(&after) || (or_put_there && before != after) {
            return Ok(Some(one));
        }
    }
    Ok(None)
}
