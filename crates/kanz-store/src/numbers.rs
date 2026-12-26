//! The numbers a budget gives to what is made in it, where the temporary ones begin, and what each
//! temporary one was given for (R20 to R22 in `docs/architecture/sync.md`).

use std::collections::BTreeMap;
use std::sync::Arc;

use kanz_core::{Entity, Id, made};
use rusqlite::{Connection, OptionalExtension, params};

use crate::log::{self, ApplicationKind, entity_word, number, read_version};
use crate::step::step;
use crate::{Machine, Result, Store, StoreError};

/// No real number is above this one. What a copy makes while its main server is away has temporary
/// ones, from three ranges.
pub const REAL_NUMBERS_END: Id = 4_000_000_000_000;

/// The number the next of each kind gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numbers {
    /// For an account, a group, a category or a transaction.
    pub record: Id,
    pub change: Id,
    pub version: u64,
}

impl Numbers {
    /// The first temporary ones. Each kind has a range of its own, so that no number can be taken
    /// for one of another kind.
    pub const TEMPORARY: Self = Self {
        record: 4_000_000_000_001,
        change: 5_000_000_000_001,
        version: 6_000_000_000_001,
    };
}

/// The numbers that the next change had when it was made before, and gets again (R20). A write that is
/// planned outside the store has those of its records in the plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub change: Option<Id>,
    /// Those of the transactions that a balance adds, in their order.
    pub transactions: Vec<Id>,
}

impl Store {
    /// The numbers the next ones get.
    pub fn next_numbers(&self) -> Result<Numbers> {
        let change = match self.next_change {
            Some(next) => next,
            None => self.connection.query_row(
                "SELECT coalesce(max(id), 0) + 1 FROM changes",
                [],
                |row| row.get(0),
            )?,
        };
        Ok(Numbers {
            record: self.next_id,
            change,
            version: self.budget.version + 1,
        })
    }

    /// Gives what is made from here on these numbers, for an `offline.db`.
    ///
    /// The budget takes the version for itself, and the first change the one after it. So its
    /// version is a temporary one before there is a change, and whoever follows it misses none.
    /// Versions only go up.
    pub fn number_from(&mut self, first: Numbers) {
        self.next_id = first.record;
        self.next_change = Some(first.change);
        if self.budget.version < first.version {
            Arc::make_mut(&mut self.budget).version = first.version;
        }
    }

    /// The records and changes before these have their numbers. Nothing else in this `offline.db` gets one of
    /// those, whatever becomes of what they were given for: it may not be saved, as on a full disk, or
    /// only be tried ([`Store::attempt`]).
    ///
    /// The versions stay. Nobody has seen the one of a change that is not here, and they come one after
    /// the other.
    pub fn given_until(&mut self, next: Numbers) {
        self.next_id = self.next_id.max(next.record);
        self.next_change = self.next_change.map(|change| change.max(next.change));
    }

    /// Gives the next change that is written the numbers it had, before new ones. Those after it get new
    /// ones again.
    pub fn keep(&mut self, kept: Kept) {
        self.kept = kept;
    }
}

/// What a temporary number was given for. A version is no part of a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Numbered {
    Record(Entity),
    Change,
}

/// The word for the number of a version in `queue.db`.
const VERSION: &str = "version";
const CHANGE: &str = "change";

impl Numbered {
    fn word(self) -> Result<String> {
        match self {
            Self::Record(entity) => entity_word(entity),
            Self::Change => Ok(CHANGE.to_owned()),
        }
    }

    fn read(word: &str) -> Result<Self> {
        if word == CHANGE {
            return Ok(Self::Change);
        }
        let entity = serde_json::from_value(word.into());
        Ok(Self::Record(entity.map_err(StoreError::from)?))
    }
}

/// The temporary numbers that one change has, or the interest of one month: by what each is the number
/// of, and by its place among those.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given(BTreeMap<(Numbered, usize), Id>);

impl Given {
    pub fn get(&self, what: Numbered, place: usize) -> Option<Id> {
        self.0.get(&(what, place)).copied()
    }

    pub fn give(&mut self, what: Numbered, place: usize, number: Id) {
        self.0.insert((what, place), number);
    }

    /// Those of another one too.
    pub fn add(&mut self, others: Self) {
        self.0.extend(others.0);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every one of them, whatever it is of.
    pub fn numbers(&self) -> impl Iterator<Item = Id> + '_ {
        self.0.values().copied()
    }

    /// Each with what it is of and its place.
    pub(crate) fn each(&self) -> impl Iterator<Item = (Numbered, usize, Id)> + '_ {
        let all = self.0.iter();
        all.map(|(&(what, place), number)| (what, place, *number))
    }

    /// Those of one kind, in their order.
    pub fn of(&self, what: Numbered) -> impl Iterator<Item = Id> + '_ {
        let of = self.0.range((what, 0)..=(what, usize::MAX));
        of.map(|(_, number)| *number)
    }
}

/// The number that a temporary one stands for in `kanz.db`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Real {
    pub number: Id,
    /// The version of `kanz.db` that has it since.
    pub since: u64,
    /// Whether it is a group or a category of somebody else, which this machine made too (R28). Whoever used
    /// the temporary one has never seen that one.
    pub is_of_another: bool,
}

impl Machine {
    /// The numbers that were given for a change, by its key, or for the interest of a month (R20).
    pub fn given(&self, key: &str) -> Result<Given> {
        self.with(|sql| read_given(sql, key))
    }

    /// Notes numbers before anybody can see them, and that those before `next` are given. A crash after
    /// this leaves some that nothing ever has.
    pub fn give(&self, given: &[(String, Given)], next: Numbers) -> Result<()> {
        self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            for (key, given) in given {
                write_given(&all, key, given)?;
            }
            write_next(&all, next)?;
            Ok(all.commit()?)
        })?;
        step("the numbers are given");
        Ok(())
    }

    /// The same for a new `offline.db`, whose budget has the version `at` before its first change. It was
    /// made from the version `from` of `kanz.db` (R49).
    pub fn give_to_a_file(
        &self,
        at: u64,
        from: u64,
        given: &[(String, Given)],
        next: Numbers,
    ) -> Result<()> {
        self.with(|sql| {
            let all = sql.unchecked_transaction()?;
            all.prepare_cached(
                "INSERT INTO numbers (temporary, kind, key, place, real) VALUES (?1, ?2, ?3, 0, ?4)",
            )?
            .execute(params![
                number(at),
                VERSION,
                format!("offline/{at}"),
                number(from)
            ])?;
            for (key, given) in given {
                write_given(&all, key, given)?;
            }
            write_next(&all, next)?;
            Ok(all.commit()?)
        })?;
        step("the numbers are given");
        Ok(())
    }

    /// The number that `kanz.db` has for a temporary one. Nothing while it has none.
    pub fn real(&self, temporary: Id) -> Result<Option<Real>> {
        self.with(|sql| real(sql, temporary))
    }

    /// The version of `kanz.db` that the budget with a temporary version was made from: that of the last
    /// file which began at this version or before it.
    pub fn made_from(&self, version: u64) -> Result<Option<u64>> {
        self.with(|sql| {
            Ok(sql
                .prepare_cached(
                    "SELECT real FROM numbers WHERE temporary BETWEEN ?1 AND ?2
                     ORDER BY temporary DESC LIMIT 1",
                )?
                .query_row(
                    [number(Numbers::TEMPORARY.version), number(version)],
                    |row| read_version(row, 0),
                )
                .optional()?)
        })
    }
}

pub(crate) fn real(sql: &Connection, temporary: Id) -> Result<Option<Real>> {
    if temporary <= REAL_NUMBERS_END {
        return Ok(None);
    }
    Ok(sql
        .prepare_cached(
            "SELECT n.real, coalesce(n.since, q.version), n.since IS NOT NULL
             FROM numbers n JOIN queue q ON q.key = n.key
             WHERE n.temporary = ?1 AND n.real IS NOT NULL
                 AND coalesce(n.since, q.version) IS NOT NULL",
        )?
        .query_row([temporary], |row| {
            Ok(Real {
                number: row.get(0)?,
                since: read_version(row, 1)?,
                is_of_another: row.get(2)?,
            })
        })
        .optional()?)
}

/// Notes in a transaction that the numbers before these were given. One that was given once is never given
/// again, so they only go up.
pub(crate) fn write_next(sql: &Connection, next: Numbers) -> Result<()> {
    sql.prepare_cached(
        "UPDATE machine SET next_record = max(next_record, ?1),
             next_change = max(next_change, ?2), next_version = max(next_version, ?3)",
    )?
    .execute(params![next.record, next.change, number(next.version)])?;
    Ok(())
}

/// Notes what numbers were given for. A second one for the same thing takes the place of the first: interest
/// that could not be saved gets others the next time. One number for two things is an error.
pub(crate) fn write_given(sql: &Connection, key: &str, given: &Given) -> Result<()> {
    let mut insert = sql.prepare_cached(
        "INSERT INTO numbers (temporary, kind, key, place) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (key, kind, place) DO UPDATE
             SET temporary = excluded.temporary, real = NULL, since = NULL",
    )?;
    for (&(what, place), temporary) in &given.0 {
        let place = i64::try_from(place).unwrap_or(i64::MAX);
        insert.execute(params![temporary, what.word()?, key, place])?;
    }
    Ok(())
}

pub(crate) fn read_given(sql: &Connection, key: &str) -> Result<Given> {
    let mut given = Given::default();
    let mut found =
        sql.prepare_cached("SELECT kind, place, temporary FROM numbers WHERE key = ?1")?;
    let mut rows = found.query([key])?;
    while let Some(row) = rows.next()? {
        let what = Numbered::read(row.get_ref(0)?.as_str().unwrap_or_default())?;
        let place: i64 = row.get(1)?;
        given.give(
            what,
            usize::try_from(place).unwrap_or(usize::MAX),
            row.get(2)?,
        );
    }
    Ok(given)
}

/// `budget` has a change since a version. The numbers it has there are those that the ones given here
/// stand for from now on: in order, within each kind (R21). One that has no counterpart gets none.
pub(crate) fn pair(sql: &Connection, budget: &Connection, key: &str, version: u64) -> Result<()> {
    let given = read_given(sql, key)?;
    if given.is_empty() {
        return Ok(());
    }
    let (change, kind): (Id, String) = budget
        .prepare_cached("SELECT change_id, kind FROM applications WHERE version = ?1")?
        .query_row([number(version)], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut pairs: Vec<_> = made(&log::rows(budget, version)?)
        .into_iter()
        .map(|(entity, place, id)| (Numbered::Record(entity), place, id))
        .collect();
    if ApplicationKind::read(&kind)? == ApplicationKind::Do {
        pairs.push((Numbered::Change, 0, change));
    }
    let set = "UPDATE numbers SET real = ?2, since = NULL WHERE temporary = ?1";
    let mut set = sql.prepare_cached(set)?;
    for (what, place, real) in pairs {
        if let Some(temporary) = given.get(what, place) {
            set.execute([temporary, real])?;
        }
    }
    Ok(())
}

/// No number that was given after the version `common` means anything in the history that comes (R44). A budget
/// that was made from the old one is compared from the beginning.
pub(crate) fn undo_the_pairs(sql: &Connection, common: i64) -> Result<()> {
    sql.execute(
        "UPDATE numbers SET real = iif(kind = ?1, 0, NULL), since = NULL
         WHERE real IS NOT NULL
             AND iif(kind = ?1, real,
                 coalesce(since, (SELECT version FROM queue WHERE queue.key = numbers.key), 0)) > ?2",
        params![VERSION, common],
    )?;
    Ok(())
}
