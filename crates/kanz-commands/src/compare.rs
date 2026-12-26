//! Whether a change that waited still means what its maker meant (R23 to R28 in
//! `docs/architecture/sync.md`). It is planned on the budget as it is now, and what others did since to
//! something it rests on is looked for in the log.
//!
//! It is asked before a change is sent, when `offline.db` is made again, on a main server that was a copy,
//! and for the list of conflicts. A main server compares one number and leaves the rest to the copy (R26).

use std::collections::{BTreeMap, BTreeSet};

use kanz_core::{Change, Counts, Entity, Id, fold};
use kanz_ops::writes::{ManageSetupInput, namesake};
use kanz_ops::{Code, Problem};
use kanz_store::log::{self, Later};
use kanz_store::{
    ChangeHead, Does, QueueRow, REAL_NUMBERS_END, Real, RowState, Store, StoreError, Subject,
    Touch, guessed,
};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::commands::{Worked, Write, held};
use crate::queue::{asks, is_of_the_machine};
use crate::{Commands, Operation, problem, temporary_numbers};

/// What there is to say of a change on a budget.
pub(crate) enum Compared {
    /// It can be made there.
    Fits(Worked),
    /// Every record is already as it would leave it (R27).
    NothingToDo,
    /// It makes a group or a category that somebody else made too, and counts as that one (R28).
    CountsAs((Entity, Id)),
    Refused(Problem),
    /// Somebody changed what it rests on, newest first.
    Changed(Vec<ChangeHead>),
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
/// transaction of an account rests on all of them (R24).
pub(crate) fn touches(operation: &Operation, exact: &Value, changes: &[Change]) -> Vec<Touch> {
    let given = |field: &str| exact.get(field).is_some_and(|value| !value.is_null());
    let sets = operation.name() == "assign" && (given("amount") || given("like"));
    // What comes back has the number that it had, and nobody else can have that one.
    let is_again = ["undo", "redo"].contains(&operation.name());
    let does = |change: &Change| match change.entity() {
        Entity::Assignment if !sets => Does::Adds,
        _ if !change.makes_a_record() => Does::Replaces,
        _ if is_again => Does::Adds,
        _ => Does::Makes,
    };
    let mut touches: Vec<_> = (changes.iter())
        .map(|change| Touch::of(change, does(change)))
        .collect();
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

/// The name of a group or a category before a change of it, and after.
fn names(change: &Change) -> [Option<&str>; 2] {
    match change {
        Change::Group(delta) => {
            [&delta.before, &delta.after].map(|one| one.as_ref().map(|one| &*one.name))
        }
        Change::Category(delta) => {
            [&delta.before, &delta.after].map(|one| one.as_ref().map(|one| &*one.name))
        }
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
    /// has the numbers of the file that it is planned on.
    ///
    /// It fails only for what is wrong with this machine.
    pub(crate) fn compare(
        &self,
        store: &Store,
        row: &QueueRow,
        write: &Write<'_>,
        input: Value,
    ) -> Result<Compared, Problem> {
        match self.work_out(store, store.budget().version, write, input.clone()) {
            Ok(worked) => {
                let others = self.done_by_others(store, row, write.operation, &worked)?;
                Ok(match others.is_empty() {
                    true => Compared::Fits(worked),
                    false => Compared::Changed(others),
                })
            }
            Err(refused) => self.refused(store, row, write.operation, input, refused),
        }
    }

    /// The same for one that was refused.
    pub(crate) fn refused(
        &self,
        store: &Store,
        row: &QueueRow,
        operation: &Operation,
        input: Value,
        refused: Problem,
    ) -> Result<Compared, Problem> {
        if refused.code == Code::NothingToDo {
            return Ok(Compared::NothingToDo);
        }
        if is_of_the_machine(&refused) {
            return Err(refused);
        }
        let same = self.of_the_same_name(store, row, operation, input)?;
        Ok(same.map_or(Compared::Refused(refused), Compared::CountsAs))
    }

    /// What was done to something that a change rests on, since it was made and by somebody whose changes
    /// its maker had not in front of them, newest first (R24, R25).
    pub(crate) fn done_by_others(
        &self,
        store: &Store,
        row: &QueueRow,
        operation: &Operation,
        worked: &Worked,
    ) -> Result<Vec<ChangeHead>, Problem> {
        let sql = store.connection();
        let mut found = Vec::new();
        for (on, knew) in self.rests_on(row, operation, worked)? {
            let since = match knew {
                Knew::It => row.did.based_on,
                Knew::AsNew(_) | Knew::Nothing => 0,
            };
            let later = log::done_to(sql, on, since).map_err(problem)?;
            found.extend(self.not_known(row, on, knew, later)?);
        }
        log::newest_first(sql, found).map_err(problem)
    }

    /// Everything that a change rests on: what it replaced when it was made, and what it would replace now
    /// (R24). It has the numbers of the file here.
    fn rests_on(
        &self,
        row: &QueueRow,
        operation: &Operation,
        worked: &Worked,
    ) -> Result<BTreeMap<Subject, Knew>, Problem> {
        let mut numbers = uses(row);
        numbers.extend(row.did.touches.iter().map(|touch| touch.on.number()));
        let known = self.numbers_here(numbers)?;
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
        let of_others = BTreeSet::from_iter(known.values().filter(is_new).map(|real| real.number));
        let now = touches(operation, &worked.exact, &worked.changes);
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
        row: &QueueRow,
        on: Subject,
        knew: Knew,
        later: Vec<Later>,
    ) -> Result<Vec<Id>, Problem> {
        let mut until = 0;
        let mut others = Vec::new();
        for one in later {
            let own = match &one.key {
                Some(key) => held(&self.machine).queued_as(key).map_err(problem)?,
                None => None,
            };
            let Some(own) = own.filter(|own| knew != Knew::Nothing && row.was_made_with(own))
            else {
                others.push(one);
                continue;
            };
            let same = self.does_to(&own, on, knew)?;
            if matches!(knew, Knew::AsNew(_)) && same.is_none() {
                // It was done to the one of somebody else, by the number of that one.
                others.push(one);
                continue;
            }
            let is_chosen = (row.state.waits() || row.only_waits())
                && !matches!(own.state, RowState::Conflict | RowState::Dropped);
            if is_chosen && same == Some(Does::Replaces) {
                until = until.max(one.version);
            }
        }
        let others = others.into_iter().filter(|one| one.version > until);
        Ok(others.map(|one| one.change).collect())
    }

    /// What a change of this machine does to something, by the number that `knew` says.
    fn does_to(&self, own: &QueueRow, on: Subject, knew: Knew) -> Result<Option<Does>, Problem> {
        let numbers = own.did.touches.iter().map(|touch| touch.on.number());
        let known = self.numbers_here(numbers.collect())?;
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

    /// The group or the category of somebody else that a refused change made too: it was given that name
    /// since, and whoever made the change had not seen it (R28).
    fn of_the_same_name(
        &self,
        store: &Store,
        row: &QueueRow,
        operation: &Operation,
        input: Value,
    ) -> Result<Option<(Entity, Id)>, Problem> {
        if operation.name() != "manage_setup" {
            return Ok(None);
        }
        let input = kanz_ops::read_input::<ManageSetupInput>(input).ok();
        let same = input.and_then(|input| namesake(&input, &store.budget()));
        let Some((entity, id)) = same else {
            return Ok(None);
        };
        // They made the group too, and so they saw nothing that is in the one of somebody else.
        let known = self.numbers_here(uses(row))?;
        let mut groups = known.values();
        if entity == Entity::Category
            && groups.any(|real| real.is_of_another && real.since > row.did.based_on)
        {
            return Ok(Some((entity, id)));
        }
        let named = named_by(store.connection(), entity, id).map_err(problem)?;
        let Some(named) = named.filter(|named| named.version > row.did.based_on) else {
            return Ok(None);
        };
        let own = match &named.key {
            Some(key) => held(&self.machine).queued_as(key).map_err(problem)?,
            None => None,
        };
        let had_seen = own.is_some_and(|own| row.was_made_with(&own));
        Ok((!had_seen).then_some((entity, id)))
    }
}

/// What gave a group or a category the name that it has.
fn named_by(sql: &Connection, entity: Entity, id: Id) -> Result<Option<Later>, StoreError> {
    let mut all = log::done_to(sql, Subject::Record(entity, id), 0)?;
    all.sort_by_key(|one| std::cmp::Reverse(one.version));
    for one in all {
        let rows = log::rows(sql, one.version)?;
        let did = (rows.iter()).find(|change| (change.entity(), change.id()) == (entity, id));
        let [before, after] = did
            .map(names)
            .unwrap_or_default()
            .map(|name| name.map(fold));
        if before != after {
            return Ok(Some(one));
        }
    }
    Ok(None)
}
