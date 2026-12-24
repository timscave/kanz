//! The invented budget the mocks show, made the way a person makes one: operation by operation,
//! each at its day and time.

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kanz_core::Date;
use kanz_ops::{Code, Problem};
use serde::Deserialize;
use serde_json::Value;

use crate::{Caller, Clock, Commands, Limits};

mod large;

pub use large::{TODAY as LARGE_TODAY, seed_large};

/// The day every mock is on.
pub const TODAY: &str = "2026-12-15";

const STEPS: &str = include_str!("../../sample/budget.json");

#[derive(Deserialize)]
struct Step {
    /// "2026-12-15 09:12".
    at: String,
    /// The operation, and its input. `$name` in it stands for the record an earlier step made.
    #[serde(rename = "do")]
    operation: String,
    with: Value,
    /// The name later steps use for the record it made.
    #[serde(rename = "as")]
    called: Option<String>,
}

/// Puts the numbers of records where their names are.
fn fill(value: &mut Value, records: &BTreeMap<String, Value>) {
    match value {
        Value::String(text) => {
            if let Some(record) = text.strip_prefix('$').and_then(|name| records.get(name)) {
                *value = record.clone();
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|one| fill(one, records)),
        Value::Object(fields) => fields.values_mut().for_each(|one| fill(one, records)),
        _ => {}
    }
}

fn fault(what: String) -> Problem {
    Problem::new(Code::Internal, what)
}

fn new_budget(path: &std::path::Path, zone: TimeZone) -> Result<Commands, Problem> {
    let commands = Commands::open(path, Clock::fixed(zone, 0), Limits::default())?;
    if commands.budget().settings().is_some() {
        return Err(Problem::refused("There is a budget here already.")
            .next("Give another data directory for the sample."));
    }
    Ok(commands)
}

/// Makes the sample budget in a file that has none.
pub fn seed(path: &std::path::Path, zone: TimeZone) -> Result<Commands, Problem> {
    let commands = new_budget(path, zone)?;
    let steps: Vec<Step> = serde_json::from_str(STEPS).map_err(|error| fault(error.to_string()))?;
    let mut records = BTreeMap::new();
    for mut step in steps {
        let moment = step.at.split_once(' ').and_then(|(date, time)| {
            let (hour, minute) = time.split_once(':')?;
            Some((
                date.parse::<Date>().ok()?,
                hour.parse().ok()?,
                minute.parse().ok()?,
            ))
        });
        let (date, hour, minute) =
            moment.ok_or_else(|| fault(format!("{} is no moment", step.at)))?;
        // Interest is added at midnight on the first.
        commands.clock().set(date, 0, 0);
        commands.new_day()?;
        commands.clock().set(date, hour, minute);
        fill(&mut step.with, &records);
        let result = commands
            .call(&step.operation, step.with, Caller::OWNER)
            .map_err(|problem| fault(format!("{} {}: {problem}", step.at, step.operation)))?;
        if let Some(name) = step.called {
            records.insert(name, result["record"].clone());
        }
    }
    Ok(commands)
}
