//! What the page shows before the server answers is what the server answers.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Clock, Commands, Limits};
use kanz_core::Date;
use kanz_wasm::{Answer, Call, Page, Published, Start};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const STEPS: &str = include_str!("../../kanz-commands/sample/budget.json");
/// What the server says its file is.
const OPENED: &str = "a-1";

fn over_the_wire<T: DeserializeOwned>(sent: &impl serde::Serialize) -> T {
    serde_json::from_str(&serde_json::to_string(sent).unwrap()).unwrap()
}

/// Puts the numbers of records where the steps have their names.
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

/// The effect with the names of what moved and no numbers: a new record has another one here.
fn unnumbered(mut effect: Value) -> Value {
    for list in ["categories", "accounts"] {
        for one in effect[list].as_array_mut().unwrap() {
            one.as_object_mut().unwrap().remove("id");
        }
    }
    effect
}

#[test]
fn every_step_of_the_sample_is_predicted_as_the_server_does_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanz.db");
    let commands =
        Commands::open(&path, Clock::fixed(TimeZone::UTC, 0), Limits::default()).unwrap();
    let published = Arc::new(Mutex::new(Vec::<Published>::new()));
    let sent = Arc::clone(&published);
    commands.follow(move |one| sent.lock().unwrap().push(over_the_wire(&*one)));

    let steps: Vec<Value> = serde_json::from_str(STEPS).unwrap();
    let mut records = BTreeMap::new();
    let mut page: Option<Page> = None;
    let (mut predicted, mut all) = (0, 0);
    for (at, step) in steps.iter().enumerate() {
        let moment = step["at"].as_str().unwrap();
        let date: Date = moment[..10].parse().unwrap();
        commands.clock().set(date, 0, 0);
        commands.new_day().unwrap();
        let hour = moment[11..13].parse().unwrap();
        commands
            .clock()
            .set(date, hour, moment[14..].parse().unwrap());
        let page = page.get_or_insert_with(|| {
            published.lock().unwrap().clear();
            Page::new(
                over_the_wire::<Start>(&commands.start().unwrap()),
                OPENED.to_owned(),
            )
        });
        page.day(date);
        for one in published.lock().unwrap().drain(..) {
            page.event(one);
        }

        let name = step["do"].as_str().unwrap();
        let mut input = step["with"].clone();
        fill(&mut input, &records);
        let key = format!("step {at}");
        let call = Call {
            name: name.to_owned(),
            input,
        };
        let shown = page.write(key.clone(), call, None);
        let mut input = page.send(&key).unwrap();
        input["patch"] = json!(true);
        let answer = commands.call(name, input, Caller::OWNER).unwrap();
        all += 1;
        if let Some(shown) = shown {
            predicted += 1;
            assert_eq!(answer["did"], json!(shown.did), "{step}");
            let effect = unnumbered(answer["effect"].clone());
            assert_eq!(effect, unnumbered(json!(shown.effect)), "{step}");
        }
        let version = answer["version"].as_u64().unwrap();
        let mut events: Vec<_> = published.lock().unwrap().drain(..).collect();
        // The stream is first one time, and the answer the other.
        if at % 2 == 0 {
            events.drain(..).for_each(|one| page.event(one));
        }
        page.answered(&key, OPENED, version, over_the_wire(&answer["patch"]));
        events.into_iter().for_each(|one| page.event(one));

        if let Some(called) = step["as"].as_str() {
            records.insert(called.to_owned(), answer["record"].clone());
        }
        let status = page.status();
        assert!(!status.lost, "{step}");
        if name != "undo" {
            assert_eq!(status.undo.unwrap().did, answer["did"].as_str().unwrap());
        }
        assert_eq!(page.budget().snapshot(), commands.budget().snapshot());
    }
    println!("{predicted} of {all} writes were shown before the answer");
    // Reconciling takes the transactions of an account, which the page does not have.
    assert!(predicted * 100 >= all * 95, "{predicted} of {all}");
}

#[test]
fn the_page_refuses_what_does_not_fit_an_account_as_the_server_does() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanz.db");
    let commands =
        Commands::open(&path, Clock::fixed(TimeZone::UTC, 0), Limits::default()).unwrap();
    let published = Arc::new(Mutex::new(Vec::<Published>::new()));
    let sent = Arc::clone(&published);
    commands.follow(move |one| sent.lock().unwrap().push(over_the_wire(&*one)));
    let done = |name, input| commands.call(name, input, Caller::OWNER).unwrap();
    done(
        "start_budget",
        json!({"currency": "MAD", "account": {"name": "Current", "kind": "current", "balance": 500}}),
    );
    published.lock().unwrap().clear();
    let mut page = Page::new(
        over_the_wire::<Start>(&commands.start().unwrap()),
        OPENED.to_owned(),
    );
    let add = |name| json!({"action": "add", "what": "account", "name": name, "kind": "savings"});
    done("manage_setup", add("Bike"));
    let input = json!({"amount": 50, "from": "Current", "to": "Bike"});
    let there = done("transfer", input)["record"].clone();
    done(
        "transfer",
        json!({"amount": 50, "from": "Bike", "to": "Current"}),
    );
    let close = json!({"action": "close", "what": "account", "target": "Bike"});
    done("manage_setup", close);
    for one in published.lock().unwrap().drain(..) {
        page.event(one);
    }

    let input = json!({ "transaction": there });
    let refused = commands
        .call("delete_transaction", input.clone(), Caller::OWNER)
        .unwrap_err();
    let shown = page.preview(&Call {
        name: "delete_transaction".to_owned(),
        input,
    });
    let Answer::Problem(shown) = shown else {
        panic!("the page takes it");
    };
    assert_eq!(shown, refused);
    assert_eq!(shown.message, "Bike is closed.");
}

#[test]
fn a_new_transaction_keeps_its_number_when_another_is_written_first() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanz.db");
    let commands =
        Commands::open(&path, Clock::fixed(TimeZone::UTC, 0), Limits::default()).unwrap();
    let account = json!({"name": "Current", "kind": "current", "balance": 500});
    let start = json!({"currency": "MAD", "account": account});
    commands.call("start_budget", start, Caller::OWNER).unwrap();
    let mut page = Page::new(
        over_the_wire::<Start>(&commands.start().unwrap()),
        OPENED.to_owned(),
    );
    let published = Arc::new(Mutex::new(Vec::<Published>::new()));
    let sent = Arc::clone(&published);
    commands.follow(move |one| sent.lock().unwrap().push(over_the_wire(&*one)));

    let spend = |title: &str| Call {
        name: "add_transaction".to_owned(),
        input: json!({"amount": 20, "title": title, "category": null}),
    };
    let shown = page.write("1".to_owned(), spend("Market"), None).unwrap();
    let other = spend("Market");
    commands
        .call(&other.name, other.input, Caller::OWNER)
        .unwrap();
    for one in published.lock().unwrap().drain(..) {
        page.event(one);
    }
    let delete = Call {
        name: "delete_transaction".to_owned(),
        input: json!({ "transaction": shown.record }),
    };
    assert!(matches!(page.preview(&delete), Answer::Ok(_)));
}
