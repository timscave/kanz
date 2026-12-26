//! What was set aside, for a person to choose about (R23 to R31 in `docs/architecture/sync.md`). The
//! sentences are those of `docs/plan.md`, "The words of syncing".
//!
//! **What would come of a choice is tried on the budget as it is shown,** in a transaction that is thrown
//! away: a change is planned and made there like any other one, and so is what waited for it.

use std::collections::{BTreeMap, BTreeSet};

use kanz_core::{Id, Month, made, month_and_year};
use kanz_ops::{Code, Problem, effect};
use kanz_store::log::{self, Later};
use kanz_store::{Made, Numbered, QueueRow, Real, RowState, Store, StoreError, Why};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::admin::Moment;
use crate::commands::{Role, Way, Write, held, said};
use crate::compare::{Compared, Tried, named_by, newest_first};
use crate::queue::{TakesBack, ThatDay, asks};
use crate::{Commands, DATA_FORMAT, Who, offline, problem};

/// Why a change waits for somebody to choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Somebody changed what it replaces.
    Changed,
    /// The main server did not allow it.
    Refused,
    /// It was made on a main server that was replaced, or taken away by a backup.
    OnlyHere,
    /// It cannot be sent as it is.
    Unreadable,
}

/// The two sides of a choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// The change is made on top of the budget as it is now, with those that wait for it.
    Mine,
    /// The budget stays as it is, without the change and without those that wait for it.
    Theirs,
}

/// The change that waits for a choice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mine {
    pub operation: String,
    /// What it asks, with a number for each name. Nothing when this computer did not keep it. When `why` is
    /// `unreadable`, a number may stand for something else by now.
    pub input: Option<Map<String, Value>>,
    pub did: String,
    pub when: Moment,
    /// Whether it was made on this computer.
    pub here: bool,
    /// What there is left once it is kept, with those under `with` that are made at once.
    pub leaves: Option<String>,
}

/// Something that was done since to what the change is about. The budget has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Theirs {
    /// Its number in History. Nothing while it waits for the main server and has none.
    pub change: Option<Id>,
    pub did: String,
    pub when: Moment,
    /// Whether it was made on this computer.
    pub here: bool,
}

/// A later change that waits for the choice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct With {
    pub conflict: Id,
    pub did: String,
    pub when: Moment,
    /// Its own reason to wait, so that it stays in the list when the other one is kept.
    pub why: Option<Reason>,
    /// The other conflicts in the list that it waits for.
    pub also_needs: Vec<Id>,
    /// What becomes of it after each choice.
    pub then: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Conflict {
    /// Its number, for `settle_conflict`.
    pub conflict: Id,
    pub why: Reason,
    /// The same in a few words.
    pub short: String,
    /// What happened.
    pub message: String,
    /// What can be done.
    pub next: String,
    pub mine: Mine,
    /// The oldest first. Empty when nothing was done to the same thing.
    pub theirs: Vec<Theirs>,
    /// The figures of `mine.leaves` as they are without it.
    pub theirs_leaves: Option<String>,
    pub with: Vec<With>,
    pub choices: Vec<Keep>,
    /// Why `mine` is not among the choices.
    pub cannot_keep: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConflictList {
    /// The version of the budget that this was looked at on. `settle_conflict` takes it as `based_on`.
    pub version: u64,
    /// The newest change first.
    pub conflicts: Vec<Conflict>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettleConflictInput {
    /// The number of the conflict, or of a change that was left out before.
    pub conflict: Id,
    pub keep: Keep,
    /// The `version` of the list. `mine` is refused when something was done since that is not in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<u64>,
}

/// What came of a choice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Settled {
    pub did: String,
    /// The changes that were made of it, in their order. `undo` takes them.
    pub changes: Vec<Id>,
    /// Whether some of it still waits for the main server.
    pub queued: bool,
    /// How many conflicts are left.
    pub conflicts: u32,
}

/// What is done about a choice.
#[derive(Clone, Debug)]
pub enum Chosen {
    /// These are in the queue again, the one that was kept first. See [`Commands::settled`].
    Kept(Vec<Id>),
    /// Nothing of it is left to do.
    LeftOut(Settled),
}

const EITHER: &str = "Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it.";
pub(crate) const MAKE_IT_AGAIN: &str =
    "If you still want it, make it again yourself. Then keep theirs to take it off this list.";
pub(crate) const TRY_AGAIN: &str = "Keep mine to try again, or keep theirs to go on without it.";
pub(crate) const CANNOT_FIND: &str = "What this change was about cannot be found any more.";
pub(crate) const CANNOT_READ: &str = "This version of Kanz cannot read this change.";
pub(crate) const NOT_BEFORE: &str = "This change could not be made before.";
const NOT_THERE: &str = "The budget does not have this change.";
const THE_SAME: &str = "The same thing was changed twice.";
const NOT_IN_THE_BUDGET: &str = "Not in the budget";
const CHANGED_TWICE: &str = "Changed twice";
const NOT_NOW: &str = "Not possible now";

/// Whether a change can be kept on the budget as it is.
enum Can {
    Be,
    /// Something is in its way.
    NotNow(Problem),
    /// This main server was replaced (R41).
    NotHere,
    /// It means nothing. With the sentence that says so.
    Never(&'static str),
}

/// A conflict that waits for no other one, as it was found.
struct Found {
    row: QueueRow,
    why: Reason,
    can: Can,
    theirs: Vec<Later>,
}

/// All that was set aside, in the order of the queue.
struct Aside<'a> {
    /// Those that a person can choose about now.
    found: &'a [Found],
    /// Those that wait for one of them.
    waiting: &'a [QueueRow],
    /// Why some of those would not be made when all the others are kept.
    in_the_end: BTreeMap<Id, (Reason, String)>,
}

/// What is said of a conflict.
struct Says {
    short: &'static str,
    message: String,
    next: String,
    cannot_keep: Option<&'static str>,
}

fn reason(why: Option<Why>) -> Reason {
    match why {
        Some(Why::Changed) => Reason::Changed,
        Some(Why::OnlyHere) => Reason::OnlyHere,
        Some(Why::Unreadable) => Reason::Unreadable,
        // One that waited for another one, which is gone, has nothing else to say either.
        Some(Why::Refused | Why::Waits) | None => Reason::Refused,
    }
}

/// Whether the history of the budget was replaced since, so that no number in a change means anything (R44).
fn has_no_meaning(row: &QueueRow) -> bool {
    row.why == Some(Why::Unreadable) && row.problem.is_none()
}

fn lost(row: &QueueRow) -> &'static str {
    if row.input.is_none() {
        "The budget does not have this change any more, and this computer did not keep what it needs to make \
         it again."
    } else if row.format != DATA_FORMAT {
        CANNOT_READ
    } else {
        CANNOT_FIND
    }
}

fn says(found: &Found, are_all_here: bool) -> Says {
    let refused = |message: String, next: String, cannot_keep| Says {
        short: NOT_NOW,
        message,
        next,
        cannot_keep: Some(cannot_keep),
    };
    let choose = |short, message: &str, next: &str| Says {
        short,
        message: message.to_owned(),
        next: next.to_owned(),
        cannot_keep: None,
    };
    match &found.can {
        Can::Never(message) => Says {
            short: "Cannot be kept",
            message: (*message).to_owned(),
            next: MAKE_IT_AGAIN.to_owned(),
            cannot_keep: Some("It cannot be kept."),
        },
        Can::NotHere => refused(
            "This computer is not the main server any more.".to_owned(),
            "Connect it with the new main server, then choose. Or keep theirs to go on without it."
                .to_owned(),
            "It can be kept again once this computer is connected.",
        ),
        Can::NotNow(problem) => {
            let first = problem.clue.as_ref().and_then(|clue| clue.first.as_ref());
            let next = match first {
                Some(first) => {
                    format!("{first} Then keep mine, or keep theirs to go on without it.")
                }
                None => {
                    "Make it again the way you want it. Then keep theirs to take this one off the \
                         list."
                        .to_owned()
                }
            };
            refused(
                problem.message.clone(),
                next,
                "It cannot be kept as the budget is now. When that changes, the choice is there again.",
            )
        }
        Can::Be => match (found.why, found.theirs.is_empty()) {
            (Reason::Changed, false) => choose(CHANGED_TWICE, THE_SAME, EITHER),
            (Reason::OnlyHere, true) => choose(NOT_IN_THE_BUDGET, NOT_THERE, EITHER),
            (Reason::OnlyHere, false) => {
                let since = match are_all_here {
                    true => "since",
                    false => "there too",
                };
                let message = format!(
                    "The budget does not have this change, and the same thing was changed {since}."
                );
                choose(CHANGED_TWICE, &message, EITHER)
            }
            // What was in its way may be gone by now.
            (Reason::Changed, true) | (Reason::Refused | Reason::Unreadable, _) => {
                choose(NOT_IN_THE_BUDGET, NOT_BEFORE, TRY_AGAIN)
            }
        },
    }
}

/// How a change stands that waits for another one, once that one was tried.
struct Waits {
    /// The conflicts that it needs beside that one.
    needs: BTreeSet<Id>,
    /// A reason of its own, and how it is said.
    own: Option<(Reason, String)>,
}

/// "“Added the category Sports in Everyday” and 1 more"
fn first_of(did: &str, how_many: usize) -> String {
    match how_many {
        ..=1 => format!("“{did}”"),
        more => format!("“{did}” and {} more", more - 1),
    }
}

/// What was in a list: the budget at a version, and what waited here up to a place in the queue. When the list
/// is made on `kanz.db`, what waits is only tried there and has no version that stays. So the `version` of such
/// a list says both, as a number behind every version that there is.
struct Seen {
    version: Option<u64>,
    last: Option<i64>,
}

impl Seen {
    /// Every number up to twice this is exact in the page too.
    const BOTH: u64 = 1 << 52;
    const PLACE: u64 = 1 << 30;

    /// Only the version when one of them is too large. Then what waits counts as not seen.
    fn with(version: u64, last: i64) -> u64 {
        let place = u64::try_from(last).ok();
        let place = place.filter(|place| *place < Self::BOTH / Self::PLACE);
        match place {
            Some(place) if version < Self::PLACE => Self::BOTH + place * Self::PLACE + version,
            _ => version,
        }
    }

    fn read(based_on: Option<u64>) -> Self {
        let both = based_on.and_then(|both| both.checked_sub(Self::BOTH));
        match both.filter(|both| *both < Self::BOTH) {
            Some(both) => Self {
                version: Some(both % Self::PLACE),
                last: i64::try_from(both / Self::PLACE).ok(),
            },
            None => Self {
                version: based_on,
                last: None,
            },
        }
    }
}

/// The first of the places that no queue ever gets to.
const PLACES: i64 = i64::MAX / 2;

impl Tried {
    /// A place behind all others.
    fn place(&self) -> i64 {
        PLACES + i64::try_from(self.rows.len()).unwrap_or(0)
    }
}

impl Commands {
    /// What was set aside, for a person to choose about, on the budget as it is shown.
    pub fn list_conflicts(&self) -> Result<ConflictList, Problem> {
        self.needs_a_budget()?;
        self.on_what_is_shown(|here, store, aside| {
            let mut version = store.budget().version;
            if aside.is_empty() {
                let conflicts = Vec::new();
                return Ok(ConflictList { version, conflicts });
            }
            let conflicts = here.trying(store, |store, tried| {
                if let Some(last) = tried.last.filter(|_| !tried.rows.is_empty()) {
                    version = Seen::with(version, last);
                }
                here.look_at_all(store, tried, aside)
            })?;
            Ok(ConflictList { version, conflicts })
        })
    }

    /// Runs something on the budget that a choice is made on. That is the file that is served, unless it is
    /// an `offline.db` which is not what it would be when it was made now. Then it is `kanz.db`.
    fn on_what_is_shown<T>(
        &self,
        run: impl FnOnce(&Self, &mut Store, Vec<QueueRow>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let mut store = held(&self.store);
        let aside = || held(&self.machine).aside().map_err(problem);
        if let Some(offline) = &self.offline
            && !self.is_as_it_would_be_now(offline, &store, &aside()?)?
        {
            drop(store);
            let confirmed = &offline.confirmed;
            let mut store = held(&confirmed.store);
            let aside = aside()?;
            return run(confirmed, &mut store, aside);
        }
        let aside = aside()?;
        run(self, &mut store, aside)
    }

    /// Runs something in an attempt that is thrown away. What waits for the main server is there by then:
    /// an `offline.db` has it, and on `kanz.db` it is made first.
    fn trying<T>(
        &self,
        store: &mut Store,
        run: impl FnOnce(&mut Store, &Tried) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let done = store.attempt(false, |store| {
            let mut tried = Tried::default();
            if !self.is_offline() {
                let waiting = {
                    // Both at the same moment: a change that is queued while these are tried is not among them, so
                    // its place has to come after the last one, or it would count as seen (R25).
                    let machine = held(&self.machine);
                    tried.last = Some(machine.last_place().map_err(problem)?);
                    machine.waiting().map_err(problem)?
                };
                for row in waiting {
                    // The log may be ahead of the row.
                    let is_there = log::by_key(store.connection(), &row.key).map_err(problem)?;
                    if is_there.is_none() {
                        self.try_out(store, &mut tried, row)?;
                    }
                }
            }
            run(store, &tried)
        });
        done.map_err(problem)?
    }

    /// What there is to say of a change where others were only tried. Nothing for one that means nothing
    /// there.
    fn plan_there(
        &self,
        store: &Store,
        tried: &Tried,
        row: &QueueRow,
    ) -> Result<Option<(Write<'static>, Compared)>, Problem> {
        let known = match self.asks_there(row, tried)? {
            None if self.takes_back(store, row, tried)? == TakesBack::Nothing => {
                asks(row).map(|(operation, input)| (operation, input, true))
            }
            known => known.map(|(operation, input)| (operation, input, false)),
        };
        let Some((operation, input, has_nothing_to_do)) = known else {
            return Ok(None);
        };
        let now = self.clock().now();
        let made = Made {
            at: Some(row.made_at),
            on: row.made_on,
        };
        // A copy knows no other day than its own while its main server is away.
        let main = (self.role() == Role::Main).then_some(ThatDay {
            at: now.at,
            today: now.today,
        });
        let made = self.made_there(store, made, main)?;
        let write = Write {
            had: held(&self.machine).given(&row.key).map_err(problem)?,
            ..self.write_of(row, operation, made)
        };
        let compared = match has_nothing_to_do {
            true => Compared::NothingToDo,
            false => self.compare(store, row, &write, input, tried)?,
        };
        Ok(Some((write, compared)))
    }

    /// Makes a change there, when it fits.
    fn make_there(
        &self,
        store: &mut Store,
        tried: &mut Tried,
        mut row: QueueRow,
        write: &Write<'_>,
        compared: Compared,
    ) -> Result<(), Problem> {
        let had = |what, place| write.had.get(what, place);
        match compared {
            Compared::Fits(worked) => {
                if self.is_offline() {
                    offline::keep(store, &write.had);
                }
                let records = made(&worked.changes);
                let is_new = matches!(worked.way, Way::New(_));
                let (_, answer) = self.save(store, write, *worked)?;
                let mut stands = |temporary: Option<Id>, number| {
                    let real = Real {
                        number,
                        since: 0,
                        is_of_another: false,
                    };
                    tried.numbers.extend(temporary.map(|id| (id, real)));
                };
                for (entity, place, id) in records {
                    stands(had(Numbered::Record(entity), place), id);
                }
                if let Some(change) = answer.change.filter(|_| is_new) {
                    let temporary = had(Numbered::Change, 0);
                    stands(temporary, change);
                    tried.changes.insert(change, temporary);
                }
            }
            Compared::CountsAs((entity, number)) => {
                let real = Real {
                    number,
                    since: store.budget().version,
                    is_of_another: true,
                };
                let own = had(Numbered::Record(entity), 0);
                tried.numbers.extend(own.map(|own| (own, real)));
                row.state = RowState::Saved;
            }
            Compared::NothingToDo => row.state = RowState::Saved,
            Compared::Refused(_) | Compared::Changed(_) => return Ok(()),
        }
        tried.rows.insert(row.key.clone(), row);
        Ok(())
    }

    /// Both at once. Answers with the reason why it was not made.
    fn try_out(
        &self,
        store: &mut Store,
        tried: &mut Tried,
        row: QueueRow,
    ) -> Result<Option<(Reason, String)>, Problem> {
        let Some((write, compared)) = self.plan_there(store, tried, &row)? else {
            return Ok(Some((Reason::Unreadable, lost(&row).to_owned())));
        };
        let own = match &compared {
            Compared::Changed(_) => Some((Reason::Changed, THE_SAME.to_owned())),
            Compared::Refused(refused) => Some((Reason::Refused, refused.message.clone())),
            Compared::Fits(_) | Compared::NothingToDo | Compared::CountsAs(_) => None,
        };
        self.make_there(store, tried, row, &write, compared)?;
        Ok(own)
    }

    /// Looks whether a change could be kept on the budget as it is, and at what was done to the same thing.
    fn look_at(&self, store: &Store, tried: &Tried, row: QueueRow) -> Result<Found, Problem> {
        let kept = row.clone().if_kept(tried.place(), store.budget().version);
        let planned = match has_no_meaning(&row) {
            true => None,
            false => self.plan_there(store, tried, &kept)?,
        };
        let Some((write, compared)) = planned else {
            return Ok(Found {
                why: Reason::Unreadable,
                can: Can::Never(lost(&row)),
                theirs: Vec::new(),
                row,
            });
        };
        let worked = match &compared {
            Compared::Fits(worked) => Some(&**worked),
            _ => None,
        };
        let sql = store.connection();
        let mut theirs = self.done_by_others(store, &row, write.operation, worked, tried)?;
        let mut has_the_name = None;
        let mut can = Can::Be;
        match compared {
            Compared::Refused(refused) => {
                has_the_name = refused.clue.as_ref().and_then(|clue| clue.has_the_name);
                for named in &refused.changes {
                    let version = log::head(sql, named.change).map_err(problem)?.version;
                    theirs.extend(log::done_at(sql, version).map_err(problem)?);
                }
                can = Can::NotNow(refused);
            }
            Compared::CountsAs(the_same) => has_the_name = Some(the_same),
            // Nothing is later than the version that it was compared from.
            Compared::Fits(_) | Compared::NothingToDo | Compared::Changed(_) => {}
        }
        if let Some(that_one) = has_the_name {
            theirs.extend(named_by(sql, that_one, true)?);
        }
        if self.role() == Role::Replaced {
            can = Can::NotHere;
        }
        // What was done with one change several times is said once: how it is now.
        let mut last = BTreeMap::<Id, Later>::new();
        for one in theirs {
            let known = last.entry(one.change).or_insert_with(|| one.clone());
            if one.version > known.version {
                *known = one;
            }
        }
        let mut theirs: Vec<_> = last.into_values().collect();
        theirs.sort_by_key(|one| one.version);
        Ok(Found {
            why: match reason(row.why) {
                // Another version of Kanz reads it, or what it is about is there again.
                Reason::Unreadable => Reason::Refused,
                why => why,
            },
            can,
            theirs,
            row,
        })
    }

    fn look_at_all(
        &self,
        store: &mut Store,
        tried: &Tried,
        aside: Vec<QueueRow>,
    ) -> Result<Vec<Conflict>, Problem> {
        let (first, waiting): (Vec<_>, Vec<_>) =
            (aside.into_iter()).partition(|row| row.waits_for.is_empty());
        let first = first.into_iter();
        let found: Vec<_> = first
            .map(|row| self.look_at(store, tried, row))
            .collect::<Result<_, _>>()?;
        let in_the_end = match found.len() > 1 && !waiting.is_empty() {
            true => {
                let end = store.attempt(false, |store| {
                    self.try_all(store, tried.clone(), &found, &waiting)
                });
                end.map_err(problem)??
            }
            false => BTreeMap::new(),
        };
        let aside = Aside {
            found: &found,
            waiting: &waiting,
            in_the_end,
        };
        let mut conflicts = Vec::new();
        for one in &found {
            let view = store.attempt(false, |store| {
                self.try_one(store, tried.clone(), one, &aside)
            });
            conflicts.push(view.map_err(problem)??);
        }
        conflicts.sort_by_key(|one| std::cmp::Reverse((one.mine.when.at, one.conflict)));
        Ok(conflicts)
    }

    /// Keeps a conflict there, and answers with the month that it is about.
    fn keep_there(
        &self,
        store: &mut Store,
        tried: &mut Tried,
        one: &Found,
    ) -> Result<Option<Month>, Problem> {
        let kept = one.row.clone();
        let kept = kept.if_kept(tried.place(), store.budget().version);
        let Some((write, compared)) = self.plan_there(store, tried, &kept)? else {
            return Ok(None);
        };
        let month = match &compared {
            Compared::Fits(worked) => Some(worked.effect.month),
            _ => None,
        };
        self.make_there(store, tried, kept, &write, compared)?;
        Ok(month)
    }

    /// Keeps all that can be kept, and answers with the reasons why some of those that waited are not made
    /// all the same.
    fn try_all(
        &self,
        store: &mut Store,
        mut tried: Tried,
        found: &[Found],
        waiting: &[QueueRow],
    ) -> Result<BTreeMap<Id, (Reason, String)>, Problem> {
        let mut made = BTreeSet::new();
        for one in found.iter().filter(|one| matches!(one.can, Can::Be)) {
            self.keep_there(store, &mut tried, one)?;
            made.insert(one.row.id);
        }
        let mut in_the_end = BTreeMap::new();
        for row in waiting.iter().filter(|row| row.only_waits()) {
            if !row.waits_for.iter().all(|id| made.contains(id)) {
                continue;
            }
            let row = row.clone().if_let_go(tried.place());
            let id = row.id;
            match self.try_out(store, &mut tried, row)? {
                None => _ = made.insert(id),
                Some(reason) => _ = in_the_end.insert(id, reason),
            }
        }
        Ok(in_the_end)
    }

    /// Keeps one, with what waits for it, and says what comes of that.
    fn try_one(
        &self,
        store: &mut Store,
        mut tried: Tried,
        one: &Found,
        aside: &Aside<'_>,
    ) -> Result<Conflict, Problem> {
        let before = store.budget();
        let theirs = self.theirs(store, &tried, &one.theirs)?;
        let can_be = matches!(one.can, Can::Be);
        let month = match can_be {
            true => self.keep_there(store, &mut tried, one)?,
            false => None,
        };
        let month = month.unwrap_or_else(|| self.clock().now().today.month());
        let with = self.those_with_it(store, &mut tried, one, aside)?;
        let is_this_month = month == self.clock().now().today.month();
        let sides = match can_be {
            true => effect(&before, &store.budget(), month, Vec::new()).sides(),
            false => [None, None],
        };
        // The month on the screen has other figures.
        let [leaves, theirs_leaves] = sides.map(|side| match side {
            Some(says) if !is_this_month => Some(format!(
                "{}, in {}.",
                says.trim_end_matches('.'),
                month_and_year(month)
            )),
            side => side,
        });
        let says = says(one, theirs.iter().all(|one| one.here));
        let row = &one.row;
        Ok(Conflict {
            conflict: row.id,
            why: one.why,
            short: says.short.to_owned(),
            message: says.message,
            next: says.next,
            mine: Mine {
                operation: row.operation.clone(),
                input: self.input_of(row)?,
                did: row.did.did.clone(),
                when: self.moment(row.made_at),
                here: self.is_from_here(&row.key),
                leaves,
            },
            theirs,
            theirs_leaves,
            with,
            choices: match can_be {
                true => vec![Keep::Mine, Keep::Theirs],
                false => vec![Keep::Theirs],
            },
            cannot_keep: says.cannot_keep.map(str::to_owned),
        })
    }

    /// What becomes of the changes that wait for one, directly or not. Those that need nothing else are made
    /// where it was made.
    fn those_with_it(
        &self,
        store: &mut Store,
        tried: &mut Tried,
        one: &Found,
        aside: &Aside<'_>,
    ) -> Result<Vec<With>, Problem> {
        let can_be = matches!(one.can, Can::Be);
        // What each of the others needs to be made at all, itself included when it has a reason of its own.
        let mut elsewhere: BTreeMap<Id, BTreeSet<Id>> = (aside.found.iter())
            .map(|other| (other.row.id, BTreeSet::from([other.row.id])))
            .collect();
        elsewhere.insert(one.row.id, BTreeSet::new());
        let mut with = Vec::new();
        let mut under = BTreeSet::from([one.row.id]);
        for row in aside.waiting {
            let needs = (row.waits_for.iter()).filter_map(|id| elsewhere.get(id));
            let needs: BTreeSet<Id> = needs.flatten().copied().collect();
            let mut own = match row.only_waits() {
                true => None,
                false => Some(self.own_reason(row)),
            };
            let is_with_it = row.waits_for.iter().any(|id| under.contains(id));
            if is_with_it && can_be && own.is_none() {
                own = match needs.is_empty() {
                    true => self.try_out(store, tried, row.clone().if_let_go(tried.place()))?,
                    false => aside.in_the_end.get(&row.id).cloned(),
                };
            }
            let mut then_needs = needs.clone();
            if own.is_some() {
                then_needs.insert(row.id);
            }
            elsewhere.insert(row.id, then_needs);
            if !is_with_it {
                continue;
            }
            under.insert(row.id);
            let is_in_the_list = |id: &&Id| aside.found.iter().any(|one| one.row.id == **id);
            let in_the_list = needs.iter().filter(is_in_the_list);
            with.push(With {
                conflict: row.id,
                did: row.did.did.clone(),
                when: self.moment(row.made_at),
                why: own.as_ref().map(|(why, _)| *why),
                also_needs: in_the_list.copied().collect(),
                then: then(&Waits { needs, own }, can_be, aside),
            });
        }
        Ok(with)
    }

    /// The reason that a change has beside the one it waits for, and how it is said.
    fn own_reason(&self, row: &QueueRow) -> (Reason, String) {
        let why = reason(row.why);
        let message = match why {
            Reason::Changed => THE_SAME,
            Reason::Refused => NOT_BEFORE,
            Reason::OnlyHere => NOT_THERE,
            Reason::Unreadable => lost(row),
        };
        (why, message.to_owned())
    }

    /// Whether the key of a change says that it was made on this machine (R7).
    fn is_from_here(&self, key: &str) -> bool {
        key.starts_with(&self.key_here(""))
    }

    /// What a change asks, with the numbers of the file here as far as it has them.
    fn input_of(&self, row: &QueueRow) -> Result<Option<Map<String, Value>>, Problem> {
        let input = (row.input.as_deref()).and_then(|input| serde_json::from_str(input).ok());
        let Some(input) = input else { return Ok(None) };
        let input = match crate::operation(&row.operation) {
            Some(operation) => self.in_numbers_here(operation, input)?,
            None => input,
        };
        Ok(match input {
            Value::Object(fields) => Some(fields),
            _ => None,
        })
    }

    fn theirs(
        &self,
        store: &Store,
        tried: &Tried,
        found: &[Later],
    ) -> Result<Vec<Theirs>, Problem> {
        let sql = store.connection();
        let mut theirs = Vec::new();
        for one in found {
            let done = log::application(sql, one.version).map_err(problem)?;
            let origin = log::origin(sql, one.version).map_err(problem)?;
            let made = origin.and_then(|origin| origin.made?.at);
            theirs.push(Theirs {
                // What was only tried has the number that it had before, if any.
                change: match tried.changes.get(&one.change) {
                    Some(before) => *before,
                    None => Some(one.change),
                },
                did: said(done.kind, &done.change.did),
                when: self.moment(made.unwrap_or(done.at)),
                here: (one.key.as_deref()).is_some_and(|key| self.is_from_here(key)),
            });
        }
        Ok(theirs)
    }
}

/// What becomes of a change after each choice about the one that it waits for.
fn then(row: &Waits, can_be: bool, aside: &Aside<'_>) -> String {
    if !can_be {
        return "It is dropped with theirs.".to_owned();
    }
    let first = match &row.own {
        None => String::new(),
        Some((_, reason)) => format!("It has a reason of its own to wait: {reason} "),
    };
    // In the order of the queue.
    let others = (aside.found.iter().map(|one| (&one.row, Some(&one.can))))
        .chain(aside.waiting.iter().map(|row| (row, None)))
        .filter(|(other, _)| row.needs.contains(&other.id));
    let others: Vec<(&QueueRow, Option<&Can>)> = others.collect();
    let one_that = |is: fn(&Can) -> bool| {
        let mut that = others.iter().filter(|(_, can)| can.is_some_and(is));
        that.next().map(|(row, _)| *row)
    };
    let named = |row: &QueueRow| first_of(&row.did.did, others.len());
    let both = match others.len() {
        ..=1 => "both",
        _ => "all of them",
    };
    let rest = if let Some(never) = one_that(|can| matches!(can, Can::Never(_))) {
        format!(
            "It also needs {}, which cannot be kept. So it is not made, whatever you choose here.",
            named(never)
        )
    } else if let Some(not_now) = one_that(|can| !matches!(can, Can::Be)) {
        format!(
            "It also needs {}, which cannot be kept as the budget is now. It waits for that one after you \
             keep mine, and is dropped once you keep theirs in one of them.",
            named(not_now)
        )
    } else if let Some((other, _)) = others.first() {
        let made = match row.own {
            None => format!("It is made once you keep mine in {both}, and dropped"),
            Some(_) => {
                format!("It comes into this list once you keep mine in {both}, and is dropped")
            }
        };
        format!(
            "It also needs {}. {made} once you keep theirs in one of them.",
            named(other)
        )
    } else if row.own.is_some() {
        "It comes into this list after you keep mine, and is dropped with theirs.".to_owned()
    } else {
        "It is made with mine, and dropped with theirs.".to_owned()
    };
    format!("{first}{rest}")
}

fn no_such_conflict() -> Problem {
    Problem::new(Code::NotFound, "There is no such conflict any more.")
        .next("Look at the list again.")
}

/// Refuses a choice about what is no conflict, or is none any more. What was left out can still be kept.
fn to_settle(row: Option<QueueRow>) -> Result<QueueRow, Problem> {
    let row = row.ok_or_else(no_such_conflict)?;
    match (row.state, row.version) {
        (RowState::Conflict, _) | (RowState::Dropped, None) => Ok(row),
        (RowState::Saved, Some(_)) => Err(Problem::refused("This conflict is settled already.")
            .next("To take the change back, undo it in History.")),
        (RowState::Queued | RowState::Sent | RowState::Saved | RowState::Dropped, _) => {
            Err(no_such_conflict())
        }
    }
}

/// A change that waits for others cannot be made before them. `says` has the words for one and for several.
fn needs_first(others: &[QueueRow], says: [&str; 2], next: &str) -> Problem {
    let (did, id) = others
        .first()
        .map_or(("", 0), |first| (&*first.did.did, first.id));
    let says = says[usize::from(others.len() > 1)];
    Problem::refused(format!("{says}: {}.", first_of(did, others.len())))
        .next(format!("{next} {id}."))
}

/// The refusal of a choice, in the words that the list has for it.
fn as_in_the_list(found: &Found) -> Problem {
    let says = says(found, false);
    let refused = match &found.can {
        Can::NotNow(refused) => refused.clone(),
        Can::NotHere => Problem::new(Code::Replaced, ""),
        Can::Be | Can::Never(_) => Problem::refused(""),
    };
    Problem {
        message: says.message,
        next: Some(says.next),
        ..refused
    }
}

/// What a change was set aside with.
fn refusal_of(row: &QueueRow) -> Option<Problem> {
    serde_json::from_str(row.problem.as_deref()?).ok()
}

fn has_changed(later: Vec<kanz_store::ChangeHead>) -> Problem {
    Problem {
        message: "This conflict has changed.".to_owned(),
        next: Some("Look at it again, then choose.".to_owned()),
        ..problem(StoreError::Stale(later))
    }
}

impl Commands {
    /// The changes that one waits for in the end, whatever they are now, in the order of the queue.
    fn what_it_needs(&self, row: &QueueRow) -> Result<Vec<QueueRow>, Problem> {
        let mut seen = BTreeSet::new();
        let mut left = row.waits_for.clone();
        let mut first = Vec::new();
        while let Some(id) = left.pop() {
            if !seen.insert(id) {
                continue;
            }
            let row = held(&self.machine).queued(id).map_err(problem)?;
            let Some(row) = row else { continue };
            match row.waits_for.is_empty() {
                true => first.push(row),
                false => left.extend(&row.waits_for),
            }
        }
        first.sort_by_key(|row| row.position);
        Ok(first)
    }

    /// Somebody chooses what becomes of a change that was set aside, or that was left out before. `history`
    /// is the one that the list was read in.
    ///
    /// On a main server what is kept is made before this returns. A copy has it in its queue then.
    pub fn settle(
        &self,
        history: &str,
        input: &SettleConflictInput,
        who: Who,
    ) -> Result<Chosen, Problem> {
        self.needs_a_budget()?;
        self.is_let_in(who)?;
        self.is_for_this(history)?;
        self.on_what_is_shown(|here, store, _| {
            let row = held(&here.machine).queued(input.conflict);
            let row = to_settle(row.map_err(problem)?)?;
            let chosen = match input.keep {
                Keep::Mine => Chosen::Kept(here.keep_mine(store, row, input.based_on)?),
                Keep::Theirs => Chosen::LeftOut(here.keep_theirs(&row)?),
            };
            if let Some(offline) = self.offline.as_ref().filter(|_| !here.is_offline()) {
                // It may still show what was left out.
                offline.lacks_something();
            }
            Ok(chosen)
        })
    }

    fn keep_theirs(&self, row: &QueueRow) -> Result<Settled, Problem> {
        let at = self.clock().now().at;
        let machine = held(&self.machine);
        let did = match machine.leave_out(row.id, at).map_err(problem)? {
            0 => "This change was left out before. Nothing was changed.".to_owned(),
            1 => "Kept theirs. 1 change was left out.".to_owned(),
            many => format!("Kept theirs. {many} changes were left out."),
        };
        Ok(Settled {
            did,
            changes: Vec::new(),
            queued: false,
            conflicts: machine.how_many_wait().map_err(problem)?.conflicts,
        })
    }

    /// Puts a change into the queue again, unless something is in its way. Then it stays in the list, and one
    /// that was left out is in it again.
    fn keep_mine(
        &self,
        store: &mut Store,
        row: QueueRow,
        based_on: Option<u64>,
    ) -> Result<Vec<Id>, Problem> {
        if !row.waits_for.is_empty() {
            return Err(needs_first(
                &self.what_it_needs(&row)?,
                [
                    "This change needs another one that is not in the budget",
                    "This change needs others that are not in the budget",
                ],
                "Keep mine for that one first. It has the number",
            ));
        }
        let seen = Seen::read(based_on);
        let based_on = self.version_here(seen.version)?;
        kanz_ops::is_a_version(based_on, store.budget().version)?;
        let (found, later) = self.trying(store, |store, tried| {
            let found = self.look_at(store, tried, row.clone())?;
            let mut later = Vec::new();
            for one in &found.theirs {
                let is_later = based_on.is_some_and(|version| one.version > version);
                if is_later && !self.was_tried_there(one, seen.last, tried)? {
                    later.push(one.clone());
                }
            }
            let later = newest_first(store, &later)?;
            Ok((found, later))
        })?;
        let refused = match &found.can {
            _ if !later.is_empty() => has_changed(later),
            Can::Be => {
                let from = match &self.offline {
                    Some(offline) => offline.made_from(),
                    None => store.budget().version,
                };
                let before = held(&self.machine).not_over().map_err(problem)?;
                let kept = held(&self.machine).keep(row.id, from).map_err(problem)?;
                self.let_go(&kept);
                if self.role() == Role::Main
                    && let Err(failed) = self.make_all(store)
                    && self.is_put_back(store, &row, &before)
                {
                    return Err(failed);
                }
                return Ok(kept);
            }
            Can::NotNow(_) | Can::NotHere | Can::Never(_) => as_in_the_list(&found),
        };
        if row.state == RowState::Dropped && !matches!(found.can, Can::Never(_)) {
            let why = row.why.filter(|why| *why != Why::Waits);
            self.set_aside(row.id, why.unwrap_or(Why::Changed), &refused)?;
        }
        Err(refused)
    }

    /// Whether a change is one of this machine that was tried on `kanz.db` for a list, when `last` was the last
    /// place in the queue.
    fn was_tried_there(
        &self,
        one: &Later,
        last: Option<i64>,
        tried: &Tried,
    ) -> Result<bool, Problem> {
        let Some(last) = last else { return Ok(false) };
        let own = self.own(one.key.as_deref(), tried)?;
        Ok(own.is_some_and(|own| own.was_there_at(last)))
    }

    /// Puts a change back into the list that a main server could not make, as on a full disk, so that nobody
    /// has to know that it would be made later. False when the budget has it after all, and when it cannot be put
    /// back either: then it still waits, and the answer says so.
    fn is_put_back(&self, store: &Store, row: &QueueRow, before: &[QueueRow]) -> bool {
        let done = log::by_key(store.connection(), &row.key);
        let is_not_there = done.is_ok_and(|done| done.is_none());
        is_not_there
            && held(&self.machine)
                .put_back(row.id, before)
                .unwrap_or(false)
    }

    /// What came of a change that was kept, with those that were queued with it, as far as it is known now.
    /// One that could not be made after all is refused.
    pub fn settled(&self, kept: &[Id]) -> Result<Settled, Problem> {
        let mut rows = Vec::new();
        for id in kept {
            rows.extend(held(&self.machine).queued(*id).map_err(problem)?);
        }
        let queued = rows.iter().any(|row| row.state.waits());
        let first = rows.first().ok_or_else(no_such_conflict)?;
        if first.state == RowState::Conflict {
            return Err(self.why_not(first.clone())?);
        }
        let mut done = Vec::new();
        {
            let store = held(&self.store);
            for row in &rows {
                let by_key = |sql: &Connection| log::by_key(sql, &row.key).map_err(problem);
                // The numbers of the main server, once it has them. The file here may still show one that is
                // a conflict again.
                done.push(match (row.version, row.state.waits()) {
                    (Some(_), _) => self.in_kanz_db(&store, by_key)?,
                    (None, true) => by_key(store.connection())?,
                    (None, false) => None,
                });
            }
        }
        let changes: Vec<Id> = done.iter().flatten().map(|done| done.change.id).collect();
        let did = match (&done[0], first.state.waits()) {
            (Some(done), _) => said(done.kind, &done.change.did),
            (None, true) => first.did.did.clone(),
            (None, false) if queued || !changes.is_empty() => {
                "The budget has this already. What waited for it was made.".to_owned()
            }
            (None, false) => "The budget has this already. Nothing was changed.".to_owned(),
        };
        let waiting = held(&self.machine).how_many_wait().map_err(problem)?;
        Ok(Settled {
            did,
            changes,
            queued,
            conflicts: waiting.conflicts,
        })
    }

    /// Why a change that was kept is a conflict again.
    fn why_not(&self, row: QueueRow) -> Result<Problem, Problem> {
        let known = refusal_of(&row);
        self.on_what_is_shown(|here, store, _| {
            let found = here.trying(store, |store, tried| here.look_at(store, tried, row))?;
            Ok(match (&found.can, known) {
                // The main server did not want it, for something that is not known here.
                (Can::Be, Some(refused)) if found.why == Reason::Refused => refused,
                // Somebody changed the same thing again before it could be made.
                (Can::Be, _) => has_changed(Vec::new()),
                (Can::NotNow(_) | Can::NotHere | Can::Never(_), _) => as_in_the_list(&found),
            })
        })
    }

    /// What somebody is told who sends a change again that is in no budget (R13).
    pub(crate) fn why_it_waits(&self, row: &QueueRow) -> Result<Problem, Problem> {
        let known = refusal_of(row).unwrap_or_else(|| Problem::refused(""));
        let number = row.id;
        if row.state == RowState::Dropped {
            return Ok(Problem {
                message: "Theirs was kept, so this change was left out.".to_owned(),
                next: Some(format!(
                    "To make it after all, keep mine for the number {number}."
                )),
                ..known
            });
        }
        if !row.waits_for.is_empty() {
            return Ok(needs_first(
                &self.what_it_needs(row)?,
                [
                    "This change waits for another one that was set aside",
                    "This change waits for others that were set aside",
                ],
                "Choose for that one first. It is under Conflicts, with the number",
            ));
        }
        let (why, message) = self.own_reason(row);
        let next = match (why, &known.next) {
            (Reason::Refused, Some(next)) => next,
            (Reason::Refused, None) => "",
            (Reason::Changed | Reason::OnlyHere, _) => EITHER,
            (Reason::Unreadable, _) => MAKE_IT_AGAIN,
        };
        let is_kept = format!("It is kept under Conflicts, with the number {number}.");
        Ok(Problem {
            message: match why {
                Reason::Refused if !known.message.is_empty() => known.message.clone(),
                _ => message,
            },
            next: Some(format!("{is_kept} {next}").trim_end().to_owned()),
            ..known
        })
    }
}
