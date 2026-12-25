//! Which fields of an input hold the number of something, and the real numbers in the place of the
//! temporary ones (R21 and R22 in `docs/architecture/sync.md`).

use std::collections::{BTreeMap, BTreeSet};

use jiff::tz::TimeZone;
use kanz_commands::{
    ALL, Caller, Clock, Commands, Limits, NoRealNumber, Numbered, Operation, fields_with_numbers,
    operation, renumber, temporary_numbers,
};
use kanz_core::Id;
use kanz_ops::Problem;
use kanz_store::{Numbers, REAL_NUMBERS_END};
use proptest::prelude::*;
use serde_json::{Value, json};

/// Every field of every operation that holds the number of a record or of a change, written by hand.
/// The code finds them by itself, so an operation that is new only has to be told here.
const FIELDS: &[(&str, &[&str])] = &[
    ("get_category", &["category"]),
    ("get_loan", &["loan"]),
    ("spending_report", &["category", "group"]),
    (
        "find_transactions",
        &["account", "category", "group", "transaction"],
    ),
    ("get_change", &["change"]),
    ("explain", &["account", "category"]),
    (
        "add_transaction",
        &["account", "category", "splits[].category"],
    ),
    (
        "edit_transaction",
        &["account", "category", "splits[].category", "transaction"],
    ),
    ("delete_transaction", &["transaction"]),
    ("restore_transaction", &["transaction"]),
    ("set_category", &["category", "transactions[]"]),
    ("transfer", &["category", "from", "to"]),
    ("assign", &["category"]),
    ("move_money", &["from", "to"]),
    ("fund_targets", &["categories[]"]),
    ("cover_overspending", &["category", "from"]),
    ("set_goal", &["category", "group", "loan"]),
    ("pin_category", &["category"]),
    ("set_note", &["category"]),
    ("reconcile", &["account"]),
    ("record_loan_payment", &["account", "loan"]),
    ("set_loan", &["category", "loan"]),
    (
        "manage_setup",
        &["group", "into", "loan.category", "target"],
    ),
    ("undo", &["change"]),
    ("redo", &["change"]),
];

fn first(what: Numbered) -> Id {
    match what {
        Numbered::Record => Numbers::TEMPORARY.record,
        Numbered::Change => Numbers::TEMPORARY.change,
        Numbered::Version => Id::try_from(Numbers::TEMPORARY.version).unwrap(),
    }
}

#[test]
fn every_field_that_holds_a_number_is_found_in_every_operation() {
    let found: Vec<(&str, Vec<String>)> = ALL
        .iter()
        .map(|one| {
            let mut fields = fields_with_numbers(&one.input_schema());
            for (field, what) in &fields {
                assert!(
                    what.is_some(),
                    "{}: {field} takes any whole number. Is it the number of a record or of a \
                     change? Say so in `Numbered::in_field`.",
                    one.name()
                );
                let is_a_change = *what == Some(Numbered::Change);
                assert_eq!(is_a_change, field == "change", "{}: {field}", one.name());
            }
            let based_on = fields.remove("based_on").flatten();
            let expected = one.writes().then_some(Numbered::Version);
            assert_eq!(based_on, expected, "{}: based_on", one.name());
            (one.name(), fields.into_keys().collect())
        })
        .filter(|(_, fields): &(_, Vec<_>)| !fields.is_empty())
        .collect();
    let told: Vec<(&str, Vec<String>)> = FIELDS
        .iter()
        .map(|(name, fields)| (*name, fields.iter().map(|&one| one.to_owned()).collect()))
        .collect();
    assert_eq!(found, told, "{found:#?}");
}

/// What nobody has decided about shows itself.
#[test]
fn a_field_that_could_hold_a_number_is_not_passed_over() {
    let undecided = |field: Value| {
        let schema = json!({"type": "object", "properties": {"it": field}});
        let found = fields_with_numbers(&schema);
        assert_eq!(found.len(), 1, "{schema}: {found:?}");
        assert!(found.values().all(Option::is_none), "{schema}: {found:?}");
    };
    undecided(json!({"type": "integer", "format": "int64"}));
    undecided(json!({"type": ["integer", "null"], "format": "uint64"}));
    undecided(json!({"type": "integer"}));
    undecided(json!({"type": "array", "items": {"type": "integer", "format": "int64"}}));
    undecided(json!({"type": "object", "additionalProperties": {"type": "integer"}}));
    undecided(json!({"type": "array", "prefixItems": [{"type": "string"}]}));
    undecided(json!({"type": "array"}));
    undecided(json!({"anyOf": [{"type": "string"}, {"type": "integer", "format": "int64"}]}));
    undecided(json!({"$ref": "#/$defs/Gone"}));
    undecided(json!({"description": "Anything."}));
    undecided(json!(true));
    let decided = |field: Value| {
        let schema = json!({"type": "object", "properties": {"it": field}});
        assert_eq!(fields_with_numbers(&schema), BTreeMap::new(), "{schema}");
    };
    decided(json!({"type": "integer", "format": "uint32"}));
    decided(json!({"type": ["number", "string", "null"]}));
    decided(json!({"enum": ["one", "two"]}));
    decided(json!({"const": "one"}));
}

/// An input made from the schema of an operation, and what must become of it.
struct Made<'a> {
    root: &'a Value,
    rolls: std::vec::IntoIter<u8>,
    real: BTreeMap<Id, Id>,
}

/// The largest thing in an input that is no number of anything.
const LARGE: i64 = 4_000_000_000_001;

impl Made<'_> {
    fn roll(&mut self, sides: usize) -> usize {
        usize::from(self.rolls.next().unwrap_or(0)) % sides
    }

    /// The number of something, real or not, and the one that is sent.
    fn number(&mut self, field: &str) -> (Value, Value) {
        let (what, real) = match field {
            "change" => (Numbered::Change, 7_000),
            "based_on" => (Numbered::Version, 8_000),
            _ => (Numbered::Record, 9_000),
        };
        let at = Id::try_from(self.roll(40)).unwrap();
        if self.roll(4) == 0 {
            return (json!(at), json!(at));
        }
        self.real.insert(first(what) + at, real + at);
        (json!(first(what) + at), json!(real + at))
    }

    fn of(&mut self, schema: &Value, field: &str) -> (Value, Value) {
        if let Some(name) = schema["$ref"].as_str() {
            let part = self.root.pointer(name.strip_prefix('#').unwrap()).unwrap();
            return self.of(part, field);
        }
        for of in ["anyOf", "oneOf", "allOf"] {
            if let Some(all) = schema[of].as_array() {
                let at = self.roll(all.len());
                return self.of(&all[at], field);
            }
        }
        let same = |value: Value| (value.clone(), value);
        if let Some(words) = schema["enum"].as_array() {
            let at = self.roll(words.len());
            return same(words[at].clone());
        }
        if !schema["const"].is_null() {
            return same(schema["const"].clone());
        }
        let types: Vec<_> = match &schema["type"] {
            Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
            one => vec![one.as_str().unwrap_or_else(|| panic!("{field}: {schema}"))],
        };
        match types[self.roll(types.len())] {
            "null" => same(Value::Null),
            "boolean" => same(json!(true)),
            // A name can be made of digits.
            "string" => same(json!(LARGE.to_string())),
            "number" if self.roll(2) == 0 => same(json!(LARGE)),
            "number" => same(json!(4_000_000_000_001.5)),
            "integer" => match schema["format"].as_str() {
                Some("int64" | "uint64") => self.number(field),
                _ => same(json!(12)),
            },
            "array" => {
                let some = (0..self.roll(4)).map(|_| self.of(&schema["items"], field));
                let (given, sent): (Vec<_>, Vec<_>) = some.unzip();
                (given.into(), sent.into())
            }
            "object" => {
                let (mut given, mut sent) = (json!({}), json!({}));
                for (name, one) in schema["properties"].as_object().into_iter().flatten() {
                    if self.roll(3) > 0 {
                        (given[name], sent[name]) = self.of(one, name);
                    }
                }
                (given, sent)
            }
            other => panic!("{field}: make inputs of the type {other} here"),
        }
    }
}

proptest! {
    #[test]
    fn no_temporary_number_is_sent_and_nothing_else_changes(
        rolls in prop::collection::vec(any::<u8>(), 200),
        without in any::<prop::sample::Index>(),
    ) {
        for operation in ALL.iter() {
            let schema = operation.input_schema();
            let mut made = Made {
                root: &schema,
                rolls: rolls.clone().into_iter(),
                real: BTreeMap::new(),
            };
            let (given, sent) = made.of(&schema, "");
            let mut real = made.real;
            let name = operation.name();
            let temporary: BTreeSet<Id> = real.keys().copied().collect();
            prop_assert_eq!(&temporary_numbers(operation, &given), &temporary, "{}: {}", name, given);
            prop_assert_eq!(renumber(operation, &given, &real), Ok(sent.clone()), "{}", name);
            prop_assert!(temporary_numbers(operation, &sent).is_empty());
            // One without a real number is found, and told alone.
            if !temporary.is_empty() {
                let lost = *without.get(&temporary.into_iter().collect::<Vec<_>>());
                real.remove(&lost);
                let refused = renumber(operation, &given, &real);
                prop_assert_eq!(refused, Err(NoRealNumber(BTreeSet::from([lost]))), "{}", name);
            }
        }
    }
}

fn named(name: &str) -> &'static Operation {
    operation(name).unwrap()
}

#[test]
fn a_number_is_never_guessed() {
    let edit = named("edit_transaction");
    let record = Numbers::TEMPORARY.record;
    let change = Numbers::TEMPORARY.change;
    let lost = |input: Value, real: &[(Id, Id)]| {
        let real = real.iter().copied().collect();
        let NoRealNumber(lost) = renumber(edit, &input, &real).unwrap_err();
        lost.into_iter().collect::<Vec<_>>()
    };
    let input = json!({"transaction": record, "category": record + 1, "amount": record});
    assert_eq!(lost(input.clone(), &[]), [record, record + 1]);
    assert_eq!(lost(input.clone(), &[(record, 12)]), [record + 1]);
    // The pair is a temporary number itself.
    let pairs = [(record, 12), (record + 1, record + 2)];
    assert_eq!(lost(input, &pairs), [record + 1]);
    // The number of a change where the one of a record belongs.
    let input = json!({"transaction": change});
    assert_eq!(lost(input, &[(change, 12)]), [change]);
    // One that is too large to be a number of anything here.
    let input = json!({"transaction": 12, "based_on": u64::MAX});
    assert_eq!(temporary_numbers(edit, &input), BTreeSet::from([Id::MAX]));
    assert_eq!(lost(input, &[]), [Id::MAX]);
    // The last real number stays.
    let input = json!({"transaction": REAL_NUMBERS_END});
    assert_eq!(renumber(edit, &input, &BTreeMap::new()), Ok(input));
}

#[test]
fn what_has_no_real_number_is_said() {
    let undo = named("undo");
    let input = json!({"change": 5_000_000_000_003_i64});
    let refused = renumber(undo, &input, &BTreeMap::new()).unwrap_err();
    let problem = Problem::from(refused);
    assert_eq!(
        problem.message,
        "The main server does not know what this is about: the number 5000000000003 was given here \
         and has no real one yet."
    );
}

/// R20: what is made from then on has temporary numbers, and so has the budget before.
#[test]
fn a_budget_goes_on_with_temporary_numbers() {
    let folder = tempfile::tempdir().unwrap();
    let clock = Clock::fixed(TimeZone::UTC, 0);
    let path = folder.path().join("offline.db");
    let commands = Commands::open(&path, clock, Limits::default()).unwrap();
    let call = |name, input| commands.call(name, input, Caller::OWNER).unwrap();
    let account = json!({"name": "Current", "balance": 100});
    call(
        "start_budget",
        json!({"currency": "MAD", "account": account}),
    );
    let real = commands.budget().version;

    let first = Numbers::TEMPORARY;
    commands.number_from(first);
    assert_eq!(commands.start().unwrap().version, first.version);
    // Whoever had the version of the main server starts again. Nobody else has missed anything.
    assert!(commands.missed(real).unwrap().is_none());
    assert_eq!(commands.missed(first.version).unwrap().unwrap().len(), 0);

    let made = call(
        "add_transaction",
        json!({"amount": 5, "account": "Current"}),
    );
    assert_eq!(made["record"], first.record);
    assert_eq!(made["change"], first.change);
    assert_eq!(made["version"], first.version + 1);
    let missed = commands.missed(first.version).unwrap().unwrap();
    assert_eq!(missed.len(), 1);
    assert!(commands.missed(real).unwrap().is_none());
    assert!(commands.check().unwrap().is_empty());
}
