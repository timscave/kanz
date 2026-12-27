//! A record that a change needs, and that somebody took out of the budget since or closed (R24, R27 in
//! `docs/architecture/sync.md`). A number says nothing to a person, so the log is asked for its name, and for
//! what was done to it.

use kanz_core::{Change, Counts, Entity, Id};
use kanz_ops::{Code, LaterChange, Problem};
use kanz_store::log::{self, Later};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::commands::said;
use crate::{Operation, problem};

/// What a refusal says once it is known what became of the record that it is about.
pub(crate) enum Gone {
    /// It is gone, and what the change was made for is done (R27).
    AsAsked,
    /// The refusal, with the change that is in the way.
    Refused(Problem),
}

/// Reads the log for a refusal that is about a record.
pub(crate) fn gone(
    sql: &Connection,
    operation: &Operation,
    input: &Value,
    refused: Problem,
) -> Result<Gone, Problem> {
    let about = refused.clue.as_ref().and_then(|clue| clue.about);
    let Some((entity, id)) = about else {
        return Ok(Gone::Refused(refused));
    };
    let Some((by, was)) = last_end(sql, (entity, id))? else {
        return Ok(Gone::Refused(refused));
    };
    if refused.code == Code::NotFound
        && is_to_go(operation, input, id)
        && went_into(sql, by.version, id, input["into"].as_i64())?
    {
        return Ok(Gone::AsAsked);
    }
    let done = log::application(sql, by.version).map_err(problem)?;
    let by = LaterChange {
        change: by.change,
        did: said(done.kind, &done.change.did),
    };
    let message = match (refused.code, name(&was)) {
        (Code::NotFound, Some((what, ""))) => format!("The {what} is not in the budget any more."),
        (Code::NotFound, Some((what, name))) => format!("There is no {what} {name} any more."),
        _ => refused.message.clone(),
    };
    Ok(Gone::Refused(Problem {
        message,
        changes: vec![by],
        ..refused
    }))
}

/// The last time that a record was taken out of the budget, or that an account was closed, with what was done
/// to it then.
fn last_end(
    sql: &Connection,
    (entity, id): (Entity, Id),
) -> Result<Option<(Later, Change)>, Problem> {
    let on = kanz_store::Subject::Record(entity, id);
    let mut all = log::done_to(sql, on, 0).map_err(problem)?;
    all.sort_by_key(|one| std::cmp::Reverse(one.version));
    for one in all {
        let rows = log::rows(sql, one.version).map_err(problem)?;
        let ends = |change: &Change| {
            (change.entity(), change.id()) == (entity, id)
                && match change {
                    Change::Account(delta) => delta.after.as_ref().is_none_or(|after| {
                        // It can be changed after it was closed.
                        after.closed && delta.before.as_ref().is_some_and(|before| !before.closed)
                    }),
                    Change::Group(delta) => delta.after.is_none(),
                    Change::Category(delta) => delta.after.is_none(),
                    Change::Transaction(delta) => delta.after.is_none(),
                    Change::Settings(_)
                    | Change::Loan(_)
                    | Change::Target(_)
                    | Change::Assignment(_)
                    | Change::Note(_) => false,
                }
        };
        if let Some(change) = rows.into_iter().find(ends) {
            return Ok(Some((one, change)));
        }
    }
    Ok(None)
}

/// What a record was, in a word, and the name it had.
fn name(was: &Change) -> Option<(&'static str, &str)> {
    Some(match was {
        Change::Account(delta) => ("account", &delta.before.as_ref()?.name),
        Change::Group(delta) => ("group", &delta.before.as_ref()?.name),
        Change::Category(delta) => ("category", &delta.before.as_ref()?.name),
        Change::Transaction(delta) => ("transaction", &delta.before.as_ref()?.title),
        Change::Settings(_)
        | Change::Loan(_)
        | Change::Target(_)
        | Change::Assignment(_)
        | Change::Note(_) => return None,
    })
}

/// Whether a change is there to take this record out of the budget.
fn is_to_go(operation: &Operation, input: &Value, id: Id) -> bool {
    let leaves = [json!("delete"), json!("merge")].contains(&input["action"]);
    match operation.name() {
        "manage_setup" => leaves && input["target"] == json!(id),
        "delete_transaction" => input["transaction"] == json!(id),
        _ => false,
    }
}

/// Whether what a record held went to this one when it was taken out. Without one it held nothing when the
/// change was made, and only had to go.
fn went_into(sql: &Connection, version: u64, from: Id, into: Option<Id>) -> Result<bool, Problem> {
    let Some(into) = into else { return Ok(true) };
    let rows = log::rows_of_all(sql, version).map_err(problem)?;
    Ok(rows.iter().all(|change| match change {
        Change::Category(delta) => match (&delta.before, &delta.after) {
            (Some(before), Some(after)) => before.group != from || after.group == into,
            _ => true,
        },
        Change::Loan(delta) => match (&delta.before, &delta.after) {
            (Some(before), Some(after)) => {
                before.category != Some(from) || after.category == Some(into)
            }
            _ => true,
        },
        Change::Transaction(delta) => match (&delta.before, &delta.after) {
            (Some(before), Some(after)) => {
                let is = |line: &kanz_core::Line, id| line.category == Counts::Category(id);
                let is_same_long = before.lines.len() == after.lines.len();
                let mut lines = before.lines.iter().zip(&after.lines);
                !before.lines.iter().any(|line| is(line, from))
                    || (is_same_long && lines.all(|(was, now)| !is(was, from) || is(now, into)))
            }
            _ => true,
        },
        Change::Assignment(delta) => {
            let one = delta.after.as_ref().or(delta.before.as_ref());
            one.is_none_or(|one| [from, into].contains(&one.category))
        }
        Change::Settings(_)
        | Change::Account(_)
        | Change::Group(_)
        | Change::Target(_)
        | Change::Note(_) => true,
    }))
}
