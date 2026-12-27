//! What is set aside and what waits for it, until a person chooses or the log has the change (R14 and
//! R28 to R31 in `docs/architecture/sync.md`).
//!
//! Which change depends on which is worked out here, from what each of them touches and from the temporary
//! numbers that its input has. `kanz-commands` reads those, since it knows what an input means.

use std::collections::{BTreeMap, BTreeSet};

use kanz_core::{Entity, Id};
use rusqlite::{Connection, params};

use crate::log::{entity_word, number};
use crate::numbers::{read_given, real};
use crate::queue::{ASIDE, DEPENDS, NOT_OVER, read_one, read_rows};
use crate::step::step;
use crate::touches::{Touch, as_given, depend, in_the_numbers_of};
use crate::{Machine, QueueRow, Result, RowState, StoreError, Why};

/// The temporary numbers that the input of a row has.
pub type Uses<'a> = &'a dyn Fn(&QueueRow) -> BTreeSet<Id>;

/// The `offline.db` that a change is made on.
pub struct MadeOn<'a> {
    /// Whether it has the change with a key.
    pub shows: &'a dyn Fn(&str) -> Result<bool>,
    pub uses: Uses<'a>,
}

/// The last place in the queue that was given.
pub(crate) fn last_place(sql: &Connection) -> Result<i64> {
    Ok(sql
        .prepare_cached("SELECT coalesce(max(position), 0) FROM queue")?
        .query_row([], |row| row.get(0))?)
}

impl QueueRow {
    /// Whether this one was in the budget here when `last` was the last place that was given. One that was taken
    /// out by then was not, and gets a new place when it is queued again.
    pub fn was_there_at(&self, last: i64) -> bool {
        let is_out = (self.until).is_some_and(|until| (self.position..=last).contains(&until));
        self.position <= last && !is_out
    }

    /// How it is once a person keeps it at a place, which is the last one: see [`Machine::keep`].
    #[must_use]
    pub fn if_kept(mut self, place: i64, based_on: u64) -> Self {
        self.position = place;
        self.seen = place;
        self.did.based_on = based_on;
        self.state = RowState::Queued;
        self.why = None;
        self.problem = None;
        self.dropped_with.clear();
        self.ended = None;
        self
    }

    /// How it is once it waits for nothing any more and has no reason of its own. It gets a place behind
    /// the others.
    #[must_use]
    pub fn if_let_go(mut self, place: i64) -> Self {
        self.position = place;
        self.waits_for.clear();
        self.state = RowState::Queued;
        self.why = None;
        self
    }
}

/// Writes where a row is now, and why.
fn write(sql: &Connection, row: &QueueRow) -> Result<()> {
    let ids = |ids: &[Id]| serde_json::Value::from(ids).to_string();
    sql.prepare_cached(
        "UPDATE queue SET position = ?2, seen = ?3, until = ?4, based_on = ?5, state = ?6, why = ?7,
             problem = ?8, waits_for = ?9, dropped_with = ?10, ended = ?11 WHERE id = ?1",
    )?
    .execute(params![
        row.id,
        row.position,
        row.seen,
        row.until,
        number(row.did.based_on),
        row.state.word(),
        row.why.map(Why::word),
        row.problem,
        ids(&row.waits_for),
        ids(&row.dropped_with),
        row.ended,
    ])?;
    Ok(())
}

/// A change that can still be made.
fn not_over(sql: &Connection, id: Id) -> Result<QueueRow> {
    let which = "WHERE id = ?1 AND version IS NULL AND input IS NOT NULL";
    read_one(sql, which, params![id])?
        .ok_or_else(|| StoreError::Unreadable("no such change".to_owned()))
}

/// The change that made each temporary number, among those that can still be made.
fn makers(sql: &Connection) -> Result<BTreeMap<Id, Id>> {
    Ok(sql
        .prepare_cached(
            "SELECT n.temporary, q.id FROM queue q JOIN numbers n ON n.key = q.key
             WHERE q.version IS NULL AND q.input IS NOT NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

/// What a change touches, by one number for each thing: the one that `kanz.db` has, and the temporary one
/// while it has none.
fn touched(sql: &Connection, row: &QueueRow) -> Result<Vec<Touch>> {
    let touches = as_given(&row.did.touches, &read_given(sql, &row.key)?);
    let mut known = BTreeMap::new();
    for touch in &touches {
        let id = touch.on.number();
        let real = real(sql, id)?.map(|real| real.number);
        known.insert(id, real.unwrap_or(id));
    }
    Ok(in_the_numbers_of(&touches, |id| known.get(&id).copied()))
}

/// These changes are in no budget here from now on, for a reason of their own. What depends on one of them
/// is not there without it: it waits, and what depends on that one waits too (R29).
///
/// It says the same whichever of them went first. What has a reason of its own waits only for what it could
/// not be made without, which is what gave it a number.
pub(crate) fn take_out(sql: &Connection, out: &BTreeSet<Id>, uses: Uses<'_>) -> Result<()> {
    let (makers, last) = (makers(sql)?, last_place(sql)?);
    let (mut aside, mut dropped) = (BTreeSet::new(), BTreeSet::new());
    // Those that go now, and what they touch.
    let mut go: Vec<(Id, Vec<Touch>)> = Vec::new();
    // What a change depends on is before it.
    for mut row in read_rows(sql, NOT_OVER, &[])? {
        let before = row.waits_for.clone();
        let needs = uses(&row);
        let needs = needs.iter().filter_map(|number| makers.get(number));
        // What was dropped can only be kept after what it needs, whatever became of that. What was not is
        // in the list by itself when it needs something that a person dropped.
        let was_dropped = row.state == RowState::Dropped;
        let is_there = |id: &&Id| aside.contains(*id) || (was_dropped && dropped.contains(*id));
        let mut waits_for: BTreeSet<Id> = needs.filter(is_there).copied().collect();
        waits_for.extend(&before);
        if out.contains(&row.id) {
            go.push((row.id, touched(sql, &row)?));
        } else if row.state.waits() || row.only_waits() {
            let touches = match go.is_empty() {
                true => Vec::new(),
                false => touched(sql, &row)?,
            };
            let on = go.iter().filter(|(_, others)| depend(&touches, others));
            waits_for.extend(on.map(|(id, _)| *id));
            if row.state.waits() && !waits_for.is_empty() {
                row.state = RowState::Conflict;
                row.why = Some(Why::Waits);
                row.until.get_or_insert(last);
                go.push((row.id, touches));
            }
        }
        match row.state {
            RowState::Conflict => aside.insert(row.id),
            RowState::Dropped => dropped.insert(row.id),
            _ => false,
        };
        row.waits_for = waits_for.into_iter().collect();
        if row.waits_for != before {
            write(sql, &row)?;
        }
    }
    Ok(())
}

/// A change was made on an `offline.db` that may still show what was set aside since. What depends on that
/// waits for it like what was made before (R29).
pub(crate) fn made_with_what_is_aside(
    sql: &Connection,
    id: Id,
    made_on: &MadeOn<'_>,
) -> Result<()> {
    let mut shown = Vec::new();
    for row in read_rows(sql, ASIDE, &[])? {
        if (made_on.shows)(&row.key)? {
            shown.push(row);
        }
    }
    if shown.is_empty() {
        return Ok(());
    }
    let mut new = not_over(sql, id)?;
    let (makers, touches) = (makers(sql)?, touched(sql, &new)?);
    let needs = (made_on.uses)(&new);
    let needs: BTreeSet<_> = needs
        .iter()
        .filter_map(|number| makers.get(number))
        .collect();
    for mut row in shown {
        if needs.contains(&row.id) || depend(&touches, &touched(sql, &row)?) {
            new.waits_for.push(row.id);
        }
        // It was in the budget here until now. One that went out once before and came back has a later
        // place, which says that already.
        if row.until.is_some_and(|until| until >= row.position) {
            row.until = Some(new.position);
            write(sql, &row)?;
        }
    }
    if !new.waits_for.is_empty() {
        new.waits_for.sort_unstable();
        new.state = RowState::Conflict;
        new.why = Some(Why::Waits);
        new.until = Some(new.position);
        write(sql, &new)?;
    }
    Ok(())
}

/// This change is in the budget here, or nothing is left to do of it. What waited for it goes to the end of
/// the queue, with all that waits for that in turn and in the order it had (R29). What waits for nothing
/// any more and has no reason of its own is queued again. Answers with those.
pub(crate) fn let_go(sql: &Connection, id: Id) -> Result<Vec<Id>> {
    let mut done = BTreeSet::from([id]);
    let mut moved = done.clone();
    let mut queued = Vec::new();
    for mut row in read_rows(sql, DEPENDS, &[])? {
        if !row.waits_for.iter().any(|one| moved.contains(one)) {
            continue;
        }
        moved.insert(row.id);
        row.waits_for.retain(|one| !done.contains(one));
        row.position = last_place(sql)? + 1;
        if row.waits_for.is_empty() && row.only_waits() {
            let place = row.position;
            row = row.if_let_go(place);
            done.insert(row.id);
            queued.push(row.id);
        }
        write(sql, &row)?;
    }
    Ok(queued)
}

/// What was dropped with a change comes back into the list with it, but for what was dropped with another
/// one too.
fn bring_back(sql: &Connection, id: Id) -> Result<()> {
    for mut row in read_rows(sql, NOT_OVER, &[])? {
        if !row.dropped_with.contains(&id) {
            continue;
        }
        row.dropped_with.retain(|one| *one != id);
        if row.dropped_with.is_empty() {
            row.state = RowState::Conflict;
            row.ended = None;
        }
        write(sql, &row)?;
    }
    Ok(())
}

impl Machine {
    /// The last place in the queue that was given.
    pub fn last_place(&self) -> Result<i64> {
        self.with(last_place)
    }

    /// Sets a change aside, for a person to choose, with all that depends on it (R29). `problem` is the
    /// refusal, as JSON. One that was dropped is in the list again then, with what was dropped with it.
    pub fn set_aside(&self, id: Id, why: Why, problem: &str, uses: Uses<'_>) -> Result<()> {
        self.at_once(|all| {
            let mut row = not_over(all, id)?;
            if row.state.waits() {
                row.until.get_or_insert(last_place(all)?);
            }
            if row.state == RowState::Dropped {
                bring_back(all, id)?;
                row.dropped_with.clear();
                row.ended = None;
            }
            row.state = RowState::Conflict;
            row.why = Some(why);
            row.problem = Some(problem.to_owned());
            // What it needs is found again.
            row.waits_for.clear();
            write(all, &row)?;
            take_out(all, &BTreeSet::from([id]), uses)
        })?;
        step("it is set aside");
        Ok(())
    }

    /// A person keeps a change that is in no budget here. It goes to the end of the queue, since it is what
    /// they decided last, and is compared from the version `based_on` of `kanz.db`, which they had in front
    /// of them. What was dropped with it comes back. What waited for it goes with it, and is compared from
    /// where it was: they were asked about this one alone.
    ///
    /// Answers with the changes that are queued now. One that waits for another cannot be kept.
    pub fn keep(&self, id: Id, based_on: u64) -> Result<Vec<Id>> {
        let queued = self.at_once(|all| {
            let kept = not_over(all, id)?;
            if kept.state.waits() || !kept.waits_for.is_empty() {
                return Err(StoreError::Unreadable(
                    "a change that cannot be kept".to_owned(),
                ));
            }
            write(all, &kept.if_kept(last_place(all)? + 1, based_on))?;
            bring_back(all, id)?;
            let mut queued = vec![id];
            queued.extend(let_go(all, id)?);
            Ok(queued)
        })?;
        step("it is kept");
        Ok(queued)
    }

    /// Every change that can still be made, whatever became of it, for [`Self::put_back`].
    pub fn not_over(&self) -> Result<Vec<QueueRow>> {
        self.rows_not_over(NOT_OVER, &[])
    }

    /// A change that was kept could not be made, for something that is wrong with this machine. It is in the
    /// list again as it was `before`, with all that went into the queue with it. Answers whether it still
    /// waited: one that is over, or was set aside since, stays as it is.
    pub fn put_back(&self, id: Id, before: &[QueueRow]) -> Result<bool> {
        self.at_once(|all| {
            let now = read_one(all, "WHERE id = ?1", params![id])?;
            if !now.is_some_and(|now| now.state.waits()) {
                return Ok(false);
            }
            let mut back = BTreeSet::from([id]);
            for row in before {
                let went_with_it = row.waits_for.iter().any(|one| back.contains(one));
                if row.id == id || went_with_it || row.dropped_with.contains(&id) {
                    back.insert(row.id);
                    write(all, row)?;
                }
            }
            Ok(true)
        })
    }

    /// A person goes on without a change that was set aside, and so without all that waits for it. Answers
    /// with how many changes that are. None for one that they dropped before: nothing is done then.
    pub fn leave_out(&self, id: Id, at: i64) -> Result<usize> {
        let count = self.at_once(|all| {
            let mut count = 0;
            let mut leave = |mut row: QueueRow| {
                row.dropped_with.push(id);
                row.dropped_with.sort_unstable();
                if row.state == RowState::Conflict {
                    row.state = RowState::Dropped;
                    row.ended = Some(at);
                    count += 1;
                }
                write(all, &row)
            };
            // One whose input is gone can only be left out.
            let which = "WHERE id = ?1 AND version IS NULL";
            let first = read_one(all, which, params![id])?
                .ok_or_else(|| StoreError::Unreadable("no such change".to_owned()))?;
            if first.state != RowState::Conflict {
                return Ok(0);
            }
            leave(first)?;
            let mut left = BTreeSet::from([id]);
            for row in read_rows(all, DEPENDS, &[])? {
                if row.waits_for.iter().any(|one| left.contains(one)) {
                    left.insert(row.id);
                    leave(row)?;
                }
            }
            Ok(count)
        })?;
        step("it is left out");
        Ok(count)
    }

    /// A new group or category is the one that somebody else gave the same name (R28). Its number stands for
    /// that one from the version `since` of `kanz.db` on, and nothing is left to do of the change itself.
    /// Answers with those that waited for it alone, which are queued again.
    pub fn counts_as(
        &self,
        id: Id,
        (entity, number_there): (Entity, Id),
        since: u64,
        at: i64,
    ) -> Result<Vec<Id>> {
        let released = self.at_once(|all| {
            all.prepare_cached(
                "UPDATE numbers SET real = ?3, since = ?4
                 WHERE key = (SELECT key FROM queue WHERE id = ?1) AND kind = ?2 AND place = 0",
            )?
            .execute(params![
                id,
                entity_word(entity)?,
                number_there,
                number(since)
            ])?;
            all.prepare_cached(
                "UPDATE queue SET state = 'saved', input = NULL, why = NULL, problem = NULL,
                     ended = ?2 WHERE id = ?1",
            )?
            .execute(params![id, at])?;
            let_go(all, id)
        })?;
        step("it had nothing to do");
        Ok(released)
    }
}
