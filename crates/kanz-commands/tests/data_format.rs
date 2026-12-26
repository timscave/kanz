//! `docs/data-format.json` says what two machines of the owner send each other under the number
//! `DATA_FORMAT`: what each write takes, and the record of the log. When that changes and the number
//! does not, one of them would write what the other cannot read (R36 in
//! `docs/architecture/sync.md`).
//!
//! Words for people, the order of fields and the names of types change nothing of it.
//!
//! **What this does not see.** Whoever changes one of these thinks of the number:
//!
//! - another name that a field is read under too: `serde(alias)`;
//! - a limit or a rule in code, such as how large an amount or how long a name may be, and which
//!   fields go together;
//! - what a text is read as: an amount, a name, a date or a month, and a reader written by hand
//!   (`deserialize_with`, or `impl Deserialize`);
//! - a field whose schema is written by hand (`schemars(with = …)` or `schemars(skip)`). `made_at` and
//!   `made_on` are looked at below;
//! - what a write does with the same fields, and what the texts of the log mean: `key`, `request`,
//!   `door`, `operation`.

use std::collections::{BTreeMap, BTreeSet};

use jiff::tz::TimeZone;
use kanz_commands::{ALL, DATA_FORMAT, Envelope, operation, sample};
use kanz_core::Change;
use kanz_ops::Effect;
use kanz_store::{Logged, whole_after};
use schemars::{JsonSchema, schema_for};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/data-format.json");
const COMMAND: &str = "KANZ_WRITE=1 cargo test -p kanz-commands --test data_format";

/// What a schema says to people and to nobody else.
const WORDS: [&str; 7] = [
    "title",
    "description",
    "examples",
    "deprecated",
    "$comment",
    "$schema",
    "$defs",
];

/// The values of a schema that is a list of texts and nothing else.
fn texts(schema: &Value) -> Option<Vec<Value>> {
    let fields = schema.as_object()?;
    let of_text = fields.get("type").is_none_or(|kind| kind == "string");
    let only = fields.keys().all(|key| ["type", "enum"].contains(&&**key));
    let values = fields.get("enum")?.as_array()?;
    (of_text && only && values.iter().all(Value::is_string)).then(|| values.clone())
}

fn sorted(mut all: Vec<Value>) -> Value {
    all.sort_by_key(text);
    Value::Array(all)
}

/// The schemas one of which fits. A comment on one word of a list makes schemars write it apart from
/// the others, and that is the same list.
fn one_of(all: &[Value], root: &Value, within: &[&str]) -> Vec<Value> {
    let mut words = Vec::new();
    let mut others = Vec::new();
    for one in all {
        let one = plain(one, root, within);
        match texts(&one) {
            Some(some) => words.extend(some),
            None => others.push(one),
        }
    }
    if !words.is_empty() {
        others.push(json!({"type": "string", "enum": sorted(words)}));
    }
    others
}

/// Adds a keyword to a schema. One that is there already says its part too, as when a type is written
/// beside the fields of another.
fn add(kept: &mut Map<String, Value>, key: &str, value: Value) {
    match (kept.get_mut(key), value) {
        (None, value) => drop(kept.insert(key.to_owned(), value)),
        (Some(Value::Object(there)), Value::Object(more)) if key == "properties" => {
            there.extend(more);
        }
        (Some(Value::Array(there)), Value::Array(more)) if key == "required" => {
            there.extend(more);
            there.sort_by_key(text);
        }
        (Some(there), value) => assert_eq!(*there, value, "{key} is there twice"),
    }
}

/// A schema with what it means and nothing else.
fn plain(schema: &Value, root: &Value, within: &[&str]) -> Value {
    let Some(fields) = schema.as_object() else {
        return schema.clone();
    };
    let mut kept = Map::new();
    for (key, value) in fields {
        let each = |value: &Value| plain(value, root, within);
        let value = match key.as_str() {
            word if WORDS.contains(&word) => continue,
            "$ref" => {
                let name = value.as_str().unwrap();
                assert!(!within.contains(&name), "{name} holds itself");
                let there = root.pointer(name.trim_start_matches('#')).unwrap();
                let there = plain(there, root, &[within, &[name]].concat());
                for (key, value) in there.as_object().unwrap() {
                    add(&mut kept, key, value.clone());
                }
                continue;
            }
            "const" => {
                add(&mut kept, "enum", json!([value]));
                continue;
            }
            "oneOf" | "anyOf" => {
                let mut all = one_of(value.as_array().unwrap(), root, within);
                if all.len() == 1 {
                    for (key, value) in all.remove(0).as_object().unwrap() {
                        add(&mut kept, key, value.clone());
                    }
                    continue;
                }
                sorted(all)
            }
            "allOf" => sorted(value.as_array().unwrap().iter().map(each).collect()),
            "required" | "enum" => sorted(value.as_array().unwrap().clone()),
            "type" if value.is_array() => sorted(value.as_array().unwrap().clone()),
            "prefixItems" => value.as_array().unwrap().iter().map(each).collect(),
            // Names, and not words of a schema.
            "properties" | "patternProperties" => {
                let named = value.as_object().unwrap().iter();
                named.map(|(name, one)| (name.clone(), each(one))).collect()
            }
            "items" | "additionalProperties" | "unevaluatedProperties" | "not" => each(value),
            _ => value.clone(),
        };
        add(&mut kept, key, value);
    }
    kept.into()
}

fn meaning(schema: &Value) -> Value {
    plain(schema, schema, &[])
}

fn schema<T: JsonSchema>() -> Value {
    meaning(&schema_for!(T).to_value())
}

/// JSON that is the same whatever the order of its fields.
fn text(value: &Value) -> String {
    match value {
        Value::Object(fields) => {
            let sorted: BTreeMap<_, _> = fields.iter().collect();
            let fields: Vec<_> = (sorted.iter())
                .map(|(name, value)| format!("{}:{}", json!(name), text(value)))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(all) => {
            let all: Vec<_> = all.iter().map(text).collect();
            format!("[{}]", all.join(","))
        }
        other => other.to_string(),
    }
}

fn short(value: &Value) -> Value {
    let hash = Sha256::digest(text(value));
    let hash: String = hash[..8].iter().map(|byte| format!("{byte:02x}")).collect();
    hash.into()
}

/// What every write takes beside its own fields. A dry run changes nothing, so none is ever sent
/// later. The schema leaves out two fields that only another machine of the owner gives.
fn envelope() -> Value {
    fn of<T: JsonSchema>(_: &T) -> Value {
        schema::<T>()
    }
    let Envelope {
        made_at, made_on, ..
    } = Envelope::default();
    let mut envelope = schema::<Envelope>();
    let fields = envelope["properties"].as_object_mut().unwrap();
    fields.remove("dry_run").unwrap();
    fields.insert("made_at".into(), of(&made_at));
    fields.insert("made_on".into(), of(&made_on));
    envelope
}

fn now() -> Value {
    let writes = ALL.iter().filter(|one| one.writes()).map(|one| {
        let definition = &one.definition;
        let takes = meaning(&(definition.input)().to_value());
        let route = format!("{} {}", definition.method.word(), definition.path);
        let write = json!({"route": route, "takes": takes});
        (one.name().to_owned(), short(&write))
    });
    json!({
        "format": DATA_FORMAT,
        "writes": writes.collect::<Map<_, _>>(),
        "every write": short(&envelope()),
        "log": {
            "application": short(&schema::<Logged>()),
            "effect": short(&schema::<Effect>()),
            "records": short(&schema::<Change>()),
        },
    })
}

/// The names of what is not the same, such as `writes: assign`.
fn differences(written: &Value, now: &Value) -> Vec<String> {
    let flat = |value: &Value| {
        let mut all = BTreeMap::new();
        for (part, value) in value.as_object().unwrap() {
            match value.as_object() {
                Some(within) => all.extend(
                    (within.iter()).map(|(name, hash)| (format!("{part}: {name}"), hash.clone())),
                ),
                None if part == "format" => {}
                None => drop(all.insert(part.clone(), value.clone())),
            }
        }
        all
    };
    let (written, now) = (flat(written), flat(now));
    let names: BTreeSet<_> = written.keys().chain(now.keys()).collect();
    names
        .into_iter()
        .filter(|name| written.get(*name) != now.get(*name))
        .cloned()
        .collect()
}

/// Whether the file may be written again, and what to do about it if not.
fn compare(written: &Value, now: &Value) -> Result<(), String> {
    let (before, number) = (written["format"].as_i64().unwrap(), &now["format"]);
    let number = number.as_i64().unwrap();
    let changed = differences(written, now);
    if number < before || (number == before && !changed.is_empty()) {
        let next = before + 1;
        return Err(format!(
            "This is not what data format {before} stands for: {}. A machine that has {before} too \
             would take it for the same. Raise DATA_FORMAT in crates/kanz-commands/src/copy.rs to \
             {next}, add the step that brings an input from {before} to {next} in \
             crates/kanz-commands/src/formats.rs (R38 in docs/architecture/sync.md), and run {COMMAND}",
            changed.join(", "),
        ));
    }
    Ok(())
}

#[test]
fn the_number_goes_up_when_what_is_sent_changes() {
    let now = now();
    let read = || -> Option<Value> {
        let text = std::fs::read_to_string(FILE).ok()?;
        Some(serde_json::from_str(&text).unwrap())
    };
    if let Some(written) = read() {
        compare(&written, &now).unwrap_or_else(|told| panic!("{told}"));
    }
    if std::env::var_os("KANZ_WRITE").is_some() {
        let text = serde_json::to_string_pretty(&now).unwrap() + "\n";
        std::fs::write(FILE, text).unwrap();
    }
    assert_eq!(read(), Some(now), "run {COMMAND}");
}

#[test]
fn it_says_what_changed_and_what_to_do() {
    let written = now();
    let mut changed = written.clone();
    changed["writes"]["assign"] = json!("another");
    changed["log"]["records"] = json!("another");
    let told = compare(&written, &changed).unwrap_err();
    let next = DATA_FORMAT + 1;
    for part in [
        "log: records, writes: assign.",
        &format!("Raise DATA_FORMAT in crates/kanz-commands/src/copy.rs to {next}"),
        &format!("from {DATA_FORMAT} to {next} in crates/kanz-commands/src/formats.rs (R38 in"),
        COMMAND,
    ] {
        assert!(told.contains(part), "{part} is not in: {told}");
    }

    // With a higher number it may be written.
    changed["format"] = json!(next);
    assert_eq!(compare(&written, &changed), Ok(()));
    // And the number never goes back, as after two branches that both raised it.
    assert!(compare(&changed, &written).is_err());

    for (gone, name) in [("writes", "assign"), ("log", "effect")] {
        let mut less = written.clone();
        less[gone].as_object_mut().unwrap().remove(name).unwrap();
        assert!(compare(&written, &less).is_err(), "less {name}");
        assert!(compare(&less, &written).is_err(), "more {name}");
    }
}

/// The same input, written in other ways and with other meanings.
#[allow(dead_code)]
mod inputs {
    use schemars::JsonSchema;
    use serde::Deserialize;

    #[derive(Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum Kind {
        Cash,
        Bank,
    }

    #[derive(Deserialize, JsonSchema)]
    pub struct Input {
        pub name: String,
        pub kind: Kind,
        #[serde(default)]
        pub amount: Option<i64>,
        pub rest: Vec<Part>,
    }

    #[derive(Deserialize, JsonSchema)]
    pub struct Part {
        pub title: String,
    }

    /// What a thing is.
    #[derive(Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum What {
        /// At a bank.
        Bank,
        Cash,
    }

    /// Another name, another order, and words.
    #[derive(Deserialize, JsonSchema)]
    pub struct SameInput {
        /// The parts, if any.
        pub rest: Vec<SamePart>,
        /// How much.
        #[serde(default)]
        #[schemars(example = 5)]
        pub amount: Option<i64>,
        /// Which one.
        pub kind: What,
        pub name: String,
    }

    /// One of them.
    #[derive(Deserialize, JsonSchema)]
    pub struct SamePart {
        /// How it is called.
        pub title: String,
    }

    macro_rules! others {
        ($($other:ident { $($(#[$about:meta])* $field:ident: $kind:ty,)* })*) => {
            $(#[derive(Deserialize, JsonSchema)]
            pub struct $other { $($(#[$about])* pub $field: $kind,)* })*
        };
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum MoreKinds {
        Cash,
        Bank,
        Loan,
    }

    #[derive(Deserialize, JsonSchema)]
    pub struct OtherPart {
        pub description: String,
    }

    others! {
        More { name: String, kind: Kind, #[serde(default)] amount: Option<i64>, rest: Vec<Part>, #[serde(default)] note: Option<String>, }
        Less { name: String, kind: Kind, rest: Vec<Part>, }
        Renamed { title: String, kind: Kind, #[serde(default)] amount: Option<i64>, rest: Vec<Part>, }
        AnotherType { name: String, kind: Kind, #[serde(default)] amount: Option<String>, rest: Vec<Part>, }
        AnotherSize { name: String, kind: Kind, #[serde(default)] amount: Option<i32>, rest: Vec<Part>, }
        AnotherWord { name: String, kind: MoreKinds, #[serde(default)] amount: Option<i64>, rest: Vec<Part>, }
        NowRequired { name: String, kind: Kind, amount: i64, rest: Vec<Part>, }
        NotRequired { #[serde(default)] name: String, kind: Kind, #[serde(default)] amount: Option<i64>, rest: Vec<Part>, }
        WithinAPart { name: String, kind: Kind, #[serde(default)] amount: Option<i64>, rest: Vec<OtherPart>, }
        NoList { name: String, kind: Kind, #[serde(default)] amount: Option<i64>, rest: Part, }
    }
}

#[test]
fn words_and_order_change_nothing_and_the_rest_does() {
    let of = text(&schema::<inputs::Input>());
    assert_eq!(text(&schema::<inputs::SameInput>()), of);
    let others = [
        ("more", schema::<inputs::More>()),
        ("less", schema::<inputs::Less>()),
        ("renamed", schema::<inputs::Renamed>()),
        ("another type", schema::<inputs::AnotherType>()),
        ("another size", schema::<inputs::AnotherSize>()),
        ("another word", schema::<inputs::AnotherWord>()),
        ("required", schema::<inputs::NowRequired>()),
        ("not required", schema::<inputs::NotRequired>()),
        ("within a part", schema::<inputs::WithinAPart>()),
        ("no list", schema::<inputs::NoList>()),
    ];
    let mut seen = BTreeSet::from([of]);
    for (what, other) in &others {
        assert!(seen.insert(text(other)), "{what} is not seen");
    }

    // A field that has the name of a word for people is a field.
    let input = json!({"properties": {"title": {"type": "string", "title": "T"}}});
    let kept = json!({"properties": {"title": {"type": "string"}}});
    assert_eq!(meaning(&input), kept);
    // And what stands beside another schema is not lost.
    let of_change = text(&schema::<Change>());
    for part in [
        "\"entity\":{\"enum\":[\"settings\"]",
        "\"before\"",
        "\"after\"",
    ] {
        assert!(of_change.contains(part), "{part} is not in {of_change}");
    }
}

/// Every field of every write is in the fingerprint: another one there is another hash.
#[test]
fn no_field_of_a_write_is_left_out() {
    fn fields(schema: &mut Value, change: &mut impl FnMut(&mut Map<String, Value>)) {
        match schema {
            Value::Object(all) => {
                if let Some(Value::Object(named)) = all.get_mut("properties") {
                    change(named);
                }
                all.values_mut().for_each(|one| fields(one, change));
            }
            Value::Array(all) => all.iter_mut().for_each(|one| fields(one, change)),
            _ => {}
        }
    }
    let mut count = 0;
    for one in ALL.iter().filter(|one| one.writes()) {
        let whole = (one.definition.input)().to_value();
        let kept = text(&meaning(&whole));
        let mut places = 0;
        fields(&mut whole.clone(), &mut |_| places += 1);
        for place in 0..places {
            let (mut other, mut at) = (whole.clone(), 0);
            fields(&mut other, &mut |named| {
                if at == place {
                    named.insert("another".into(), json!({"type": "string"}));
                }
                at += 1;
            });
            assert_ne!(text(&meaning(&other)), kept, "{}, {place}", one.name());
            count += 1;
        }
    }
    assert!(count >= ALL.iter().filter(|one| one.writes()).count());
}

/// Whether a value is as a schema says, as far as names go: no other field, and none missing.
fn fits(value: &Value, schema: &Value) -> bool {
    let all = |key: &str| schema.get(key).and_then(Value::as_array);
    if let Some(some) = all("oneOf").or(all("anyOf")) {
        return some.iter().any(|one| fits(value, one));
    }
    let is = |kind: &str| {
        let kinds = &schema["type"];
        kinds.is_null()
            || kinds == kind
            || kinds
                .as_array()
                .is_some_and(|all| all.contains(&json!(kind)))
    };
    match value {
        Value::Null => is("null"),
        Value::Bool(_) => is("boolean"),
        Value::Number(_) => is("integer") || is("number"),
        Value::String(_) => is("string") && all("enum").is_none_or(|some| some.contains(value)),
        Value::Array(some) => {
            is("array")
                && (some.iter()).all(|one| schema.get("items").is_none_or(|items| fits(one, items)))
        }
        Value::Object(fields) => {
            let Some(named) = schema.get("properties").and_then(Value::as_object) else {
                return is("object");
            };
            let missing = all("required").into_iter().flatten();
            is("object")
                && missing
                    .into_iter()
                    .all(|name| fields.contains_key(name.as_str().unwrap()))
                && (fields.iter())
                    .all(|(name, one)| named.get(name).is_some_and(|field| fits(one, field)))
        }
    }
}

/// The schemas that are written by hand say what is in the file.
#[test]
fn the_log_of_the_sample_is_as_its_schemas_say() {
    let folder = tempfile::tempdir().unwrap();
    let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
    let (application, effect, change) =
        (schema::<Logged>(), schema::<Effect>(), schema::<Change>());
    let mut version = 0;
    let mut seen = BTreeSet::new();
    loop {
        let store = commands.store();
        let page = whole_after(store.connection(), version).unwrap();
        let Some(last) = page.last() else { break };
        version = last.version;
        for one in &page {
            let value = serde_json::to_value(one).unwrap();
            assert!(fits(&value, &application), "{value}");
            assert!(
                value["effect"].is_null() || fits(&value["effect"], &effect),
                "{value}"
            );
            for row in &one.rows {
                let row = serde_json::to_value(row.change().unwrap()).unwrap();
                assert!(fits(&row, &change), "{row}");
                seen.insert(row["entity"].to_string());
            }
        }
    }
    assert!(version > 100 && seen.len() > 6, "{version}, {seen:?}");
    assert!(!fits(&json!({"version": 1}), &application));
    // And what is asked is as the write says.
    let assign = meaning(&operation("assign").unwrap().input_schema());
    assert!(fits(&json!({"category": "Food", "amount": 5}), &assign));
    assert!(!fits(&json!({"categories": "Food"}), &assign));
}
