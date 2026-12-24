//! What the mock mode of the page shows, recorded from the real operations on the sample budget.
//!
//! `ui/src/mock/calls/<screen>.json` lists the reads that need the file. `ui/src/mock/recorded/`
//! gets their answers, and the budget itself.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Commands, sample};
use kanz_store::{TRANSACTION, read_transactions};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// How many of the latest changes the stand-in for the server can undo.
const KEPT: u64 = 20;
/// The most a list answers with.
const PAGE: u64 = 500;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recorded {
    name: String,
    input: Map<String, Value>,
    /// The call is made once for each account, group, category or change, whose number goes in the field of
    /// that name.
    #[serde(default)]
    each: Option<String>,
}

fn mock() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/mock")
}

/// A record a line, so that a difference can be read.
fn lines(value: &Value) -> String {
    let mut text = String::new();
    let long = |one: &Value| one.as_array().is_some_and(|all| all.len() > 1);
    match value {
        Value::Object(fields) => {
            text.push_str("{\n");
            for (at, (name, one)) in fields.iter().enumerate() {
                let comma = if at + 1 < fields.len() { "," } else { "" };
                let one = if long(one) || name == "snapshot" {
                    lines(one)
                } else {
                    one.to_string()
                };
                writeln!(text, "{}:{one}{comma}", json!(name)).unwrap();
            }
            text.push('}');
        }
        Value::Array(all) => {
            let all: Vec<_> = all.iter().map(Value::to_string).collect();
            write!(text, "[\n{}\n]", all.join(",\n")).unwrap();
        }
        other => text = other.to_string(),
    }
    text
}

fn read(commands: &Commands, name: &str, input: &Map<String, Value>) -> Value {
    commands
        .call(name, Value::Object(input.clone()), Caller::OWNER)
        .unwrap_or_else(|problem| panic!("{name} {input:?}: {problem}"))
}

/// The whole of a list: the mock cuts the pages.
fn answer(commands: &Commands, name: &str, input: &Map<String, Value>) -> Value {
    let list = match name {
        "find_transactions" => "transactions",
        "list_changes" => "changes",
        _ => return read(commands, name, input),
    };
    let mut input = input.clone();
    input.insert("limit".to_owned(), json!(PAGE));
    let mut whole = read(commands, name, &input);
    while let Some(next) = whole["next"].as_u64() {
        input.insert("offset".to_owned(), json!(next));
        let more = read(commands, name, &input);
        whole["next"] = more["next"].clone();
        let more = more[list].as_array().unwrap().clone();
        whole[list].as_array_mut().unwrap().extend(more);
    }
    whole
}

/// The numbers a call is repeated for.
fn numbers(commands: &Commands, of: &str) -> Vec<Value> {
    let budget = commands.budget();
    match of {
        "account" => budget.accounts().iter().map(|one| json!(one.id)).collect(),
        "group" => budget.groups().iter().map(|one| json!(one.id)).collect(),
        "category" => budget
            .categories()
            .iter()
            .map(|one| json!(one.id))
            .collect(),
        "change" => {
            let latest = read(commands, "list_changes", &Map::new());
            let latest = latest["changes"].as_array().unwrap();
            latest.iter().map(|one| one["id"].clone()).collect()
        }
        other => panic!("there is no list of each {other}"),
    }
}

fn check(name: &str, value: &Value) {
    let path = mock().join("recorded").join(name);
    let text = lines(value) + "\n";
    if std::env::var_os("KANZ_WRITE").is_some() {
        fs::write(&path, &text).unwrap();
    }
    assert!(
        fs::read_to_string(&path).is_ok_and(|written| written == text),
        "{name} is not what the server answers: run \
         KANZ_WRITE=1 cargo test -p kanz-wasm --test recorded"
    );
}

#[test]
fn the_mock_mode_has_what_the_server_answers() {
    let folder = tempfile::tempdir().unwrap();
    let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
    let start = json!(commands.start().unwrap());
    let version = start["version"].as_u64().unwrap();
    let changes = commands.missed(version - KEPT).unwrap().unwrap();
    let transactions = {
        let store = commands.store();
        let all = format!("SELECT {TRANSACTION} FROM transactions t ORDER BY t.id");
        read_transactions(store.connection(), &all, []).unwrap()
    };
    check(
        "budget.json",
        &json!({"start": start, "transactions": transactions, "changes": changes}),
    );

    for file in fs::read_dir(mock().join("calls")).unwrap() {
        let path = file.unwrap().path();
        let calls: Vec<Recorded> =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let mut answers = Vec::new();
        for Recorded { name, input, each } in calls {
            let inputs = match each {
                None => vec![input],
                Some(of) => numbers(&commands, &of)
                    .into_iter()
                    .map(|number| {
                        let mut input = input.clone();
                        input.insert(of.clone(), number);
                        input
                    })
                    .collect(),
            };
            for input in inputs {
                let answer = answer(&commands, &name, &input);
                answers.push(json!({"name": name, "input": input, "answer": answer}));
            }
        }
        let file = path.file_name().unwrap().to_str().unwrap();
        check(
            &format!("{}-reads.json", file.trim_end_matches(".json")),
            &json!(answers),
        );
    }
}
