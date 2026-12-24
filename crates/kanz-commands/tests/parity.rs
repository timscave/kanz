//! `docs/parity.json` says what the registry has, and the registry is fit for every door.

use std::collections::BTreeSet;

use kanz_commands::ALL;
use kanz_ops::Method;
use serde_json::{Value, json};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/parity.json");

#[test]
fn the_file_has_every_operation() {
    let operations: Vec<Value> = ALL
        .iter()
        .map(|one| {
            let definition = one.definition;
            json!({
                "name": definition.name,
                "route": format!("{} /v1{}", definition.method.word(), definition.path),
                "kind": definition.kind,
            })
        })
        .collect();
    let written = serde_json::to_string_pretty(&operations).unwrap() + "\n";
    if std::env::var_os("KANZ_WRITE").is_some() {
        std::fs::write(FILE, &written).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(FILE).unwrap(),
        written,
        "run KANZ_WRITE=1 cargo test -p kanz-commands --test parity"
    );
}

#[test]
fn names_and_routes_are_there_once() {
    let names: BTreeSet<_> = ALL.iter().map(|one| one.name()).collect();
    assert_eq!(names.len(), ALL.len());
    let routes: BTreeSet<_> = ALL
        .iter()
        .map(|one| (one.definition.method.word(), one.definition.path))
        .collect();
    assert_eq!(routes.len(), ALL.len());
}

#[test]
fn every_operation_is_described() {
    for one in ALL.iter() {
        let definition = one.definition;
        assert!(definition.description.ends_with('.'), "{}", one.name());
        assert!(!definition.title.is_empty());
        assert_eq!(
            one.writes(),
            definition.method != Method::Get,
            "{}",
            one.name()
        );
        let schema = one.input_schema();
        assert_eq!(schema["type"], "object", "{}", one.name());
        let fields = schema["properties"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        for part in definition.path.split('/') {
            if let Some(field) = part
                .strip_prefix('{')
                .and_then(|part| part.strip_suffix('}'))
            {
                assert!(fields.contains_key(field), "{} has no {field}", one.name());
            }
        }
        assert_eq!(
            fields.contains_key("dry_run"),
            one.writes(),
            "{}",
            one.name()
        );
    }
}
