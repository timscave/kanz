//! The temporary numbers in the input of an operation, and the real ones in their place (R21 and R22
//! in `docs/architecture/sync.md`).
//!
//! Which fields hold the number of a record, of a change or of a version is read from the schemas of
//! the registry. So an operation that is new is covered by itself, or has a field nobody has decided
//! about, and then `tests/numbers.rs` fails.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use kanz_core::Id;
use kanz_ops::{Code, Problem};
use kanz_store::{Numbers, REAL_NUMBERS_END};
use serde_json::Value;

use crate::{ALL, Operation};

/// What a number in an input is the number of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Numbered {
    /// An account, a group, a category or a transaction. No two of them have the same number.
    Record,
    Change,
    Version,
}

impl Numbered {
    /// What a temporary number is of. Nothing for a real one.
    pub fn temporary(id: Id) -> Option<Self> {
        let first = Numbers::TEMPORARY;
        if id <= REAL_NUMBERS_END {
            None
        } else if id < first.change {
            Some(Self::Record)
        } else if u64::try_from(id).is_ok_and(|id| id < first.version) {
            Some(Self::Change)
        } else {
            Some(Self::Version)
        }
    }

    /// What a field that takes a whole number of any size is about. A field that is new has to be
    /// decided on here. The names and numbers of [`kanz_ops::Named`] need nothing.
    fn in_field(name: &str) -> Option<Self> {
        match name {
            "transaction" | "transactions" => Some(Self::Record),
            "change" => Some(Self::Change),
            "based_on" => Some(Self::Version),
            _ => None,
        }
    }
}

/// Where the numbers are in a value, by its schema.
#[derive(Debug)]
enum Shape {
    /// Nothing that is a number of something: a text, a day, a small number.
    Other,
    /// An amount, whatever its size.
    Amount,
    Number(Numbered),
    /// It could be the number of something, and the schema does not tell.
    Undecided,
    List(Box<Shape>),
    /// The fields by their names, and what any other one is.
    Fields(BTreeMap<String, Shape>, Box<Shape>),
    /// One of these.
    Any(Vec<Shape>),
}

impl Shape {
    /// `field` is the one the value is in, and `within` has the types it is a part of.
    fn of(schema: &Value, root: &Value, field: &str, within: &[&str]) -> Self {
        let Some(fields) = schema.as_object() else {
            return if schema == &Value::Bool(false) {
                Self::Other
            } else {
                Self::Undecided
            };
        };
        let mut found = Vec::new();
        if let Some(at) = fields.get("$ref").and_then(Value::as_str) {
            found.push(match at.strip_prefix('#').map(|path| root.pointer(path)) {
                _ if at == "#/$defs/Named" => Self::Number(Numbered::Record),
                Some(Some(part)) if !within.contains(&at) => {
                    Self::of(part, root, field, &[within, &[at]].concat())
                }
                _ => Self::Undecided,
            });
        }
        for of in ["anyOf", "oneOf", "allOf"] {
            let all = fields.get(of).and_then(Value::as_array).into_iter();
            found.extend(all.flatten().map(|one| Self::of(one, root, field, within)));
        }
        let types = fields.get("type").map(|types| match types {
            Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
            one => Vec::from_iter(one.as_str()),
        });
        for one in types.into_iter().flatten() {
            found.push(match one {
                "null" | "boolean" | "string" => Self::Other,
                "number" => Self::Amount,
                "integer" => Self::whole(fields, field),
                "array" => match fields.get("items") {
                    Some(items) if !fields.contains_key("prefixItems") => {
                        Self::List(Box::new(Self::of(items, root, field, within)))
                    }
                    _ => Self::Undecided,
                },
                "object" => {
                    let named = fields.get("properties").and_then(Value::as_object);
                    let named = named.into_iter().flatten().map(|(name, one)| {
                        let shape = Self::of(one, root, name, within);
                        (name.clone(), shape)
                    });
                    let others = fields.get("additionalProperties");
                    let others = others.map_or(Self::Other, |one| Self::of(one, root, "", within));
                    Self::Fields(named.collect(), Box::new(others))
                }
                _ => Self::Undecided,
            });
        }
        let is_word = fields.contains_key("enum") || fields.contains_key("const");
        if found.is_empty() {
            return if is_word {
                Self::Other
            } else {
                Self::Undecided
            };
        }
        let has = |what: fn(&Self) -> bool| found.iter().any(what);
        if has(|one| matches!(one, Self::Amount)) && has(|one| matches!(one, Self::Number(_))) {
            return Self::Undecided;
        }
        if found.len() == 1 {
            return found.remove(0);
        }
        Self::Any(found)
    }

    /// A whole number: one of 32 bits or less cannot be a temporary one.
    fn whole(schema: &serde_json::Map<String, Value>, field: &str) -> Self {
        match schema.get("format").and_then(Value::as_str) {
            Some("uint8" | "int8" | "uint16" | "int16" | "uint32" | "int32") => Self::Other,
            _ => Numbered::in_field(field).map_or(Self::Undecided, Self::Number),
        }
    }

    /// Hands out each number in a value with what it is the number of.
    fn each(&self, value: &mut Value, found: &mut impl FnMut(Numbered, Id) -> Id) {
        match (self, value) {
            (Self::Number(what), value) => {
                // One that is too large for a number of ours is not a real one either.
                let id = value.as_i64().or(value.as_u64().map(|_| Id::MAX));
                if let Some(id) = id {
                    let now = found(*what, id);
                    if now != id {
                        *value = now.into();
                    }
                }
            }
            (Self::List(shape), Value::Array(all)) => {
                all.iter_mut().for_each(|one| shape.each(one, found));
            }
            (Self::Fields(named, others), Value::Object(fields)) => {
                for (name, value) in fields {
                    named.get(name).unwrap_or(others).each(value, found);
                }
            }
            (Self::Any(shapes), value) => {
                for shape in shapes {
                    shape.each(value, found);
                }
            }
            _ => {}
        }
    }

    /// Every place of a number in it, as `splits[].category`.
    fn places(&self, at: &str, found: &mut BTreeMap<String, Option<Numbered>>) {
        match self {
            Self::Other | Self::Amount => {}
            Self::Number(what) => {
                found.insert(at.to_owned(), Some(*what));
            }
            Self::Undecided => {
                found.insert(at.to_owned(), None);
            }
            Self::List(shape) => shape.places(&format!("{at}[]"), found),
            Self::Fields(named, others) => {
                let dot = if at.is_empty() { "" } else { "." };
                for (name, shape) in named {
                    shape.places(&format!("{at}{dot}{name}"), found);
                }
                others.places(&format!("{at}{dot}*"), found);
            }
            Self::Any(shapes) => shapes.iter().for_each(|shape| shape.places(at, found)),
        }
    }
}

fn shape(operation: &Operation) -> &'static Shape {
    static SHAPES: LazyLock<BTreeMap<&str, Shape>> = LazyLock::new(|| {
        let shape = |one: &Operation| {
            let schema = one.input_schema();
            (one.name(), Shape::of(&schema, &schema, "", &[]))
        };
        ALL.iter().map(shape).collect()
    });
    SHAPES.get(operation.name()).unwrap_or(&Shape::Other)
}

/// The fields of a schema that hold the number of something, such as `splits[].category`. Nothing
/// stands beside one that could, when nobody has decided on it.
pub fn fields_with_numbers(schema: &Value) -> BTreeMap<String, Option<Numbered>> {
    let mut found = BTreeMap::new();
    Shape::of(schema, schema, "", &[]).places("", &mut found);
    found
}

/// The temporary numbers in the input of an operation, the fields every write takes included.
pub fn temporary_numbers(operation: &Operation, input: &Value) -> BTreeSet<Id> {
    let mut found = BTreeSet::new();
    shape(operation).each(&mut input.clone(), &mut |_, id| {
        if Numbered::temporary(id).is_some() {
            found.insert(id);
        }
        id
    });
    found
}

/// Temporary numbers that have no real one yet. An input that has one is not sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoRealNumber(pub BTreeSet<Id>);

impl From<NoRealNumber> for Problem {
    fn from(NoRealNumber(numbers): NoRealNumber) -> Self {
        let numbers: Vec<_> = numbers.iter().map(Id::to_string).collect();
        let one = if numbers.len() == 1 {
            "number"
        } else {
            "numbers"
        };
        Self::new(
            Code::NotFound,
            format!(
                "The main server does not know what this is about: the {one} {} was given here and \
                 has no real one yet.",
                numbers.join(", ")
            ),
        )
    }
}

/// An input with the real number in the place of each temporary one. `real` has them by the
/// temporary ones. The input itself stays as it is, for the queue to keep.
pub fn renumber(
    operation: &Operation,
    input: &Value,
    real: &BTreeMap<Id, Id>,
) -> Result<Value, NoRealNumber> {
    let mut real = real.clone();
    real.retain(|_, real| Numbered::temporary(*real).is_none());
    let (input, left) = replace(operation, input.clone(), &real);
    if left.is_empty() {
        Ok(input)
    } else {
        Err(NoRealNumber(left))
    }
}

/// An input with the numbers that `known` has in the place of temporary ones, and the temporary ones that
/// it does not have. Those stay as they are, and so does one of the wrong kind: the number of a change in
/// the place of a record is about nothing.
pub(crate) fn replace(
    operation: &Operation,
    mut input: Value,
    known: &BTreeMap<Id, Id>,
) -> (Value, BTreeSet<Id>) {
    let mut left = BTreeSet::new();
    shape(operation).each(&mut input, &mut |what, id| {
        let Some(given_to) = Numbered::temporary(id) else {
            return id;
        };
        match known.get(&id).filter(|_| given_to == what) {
            Some(known) => *known,
            None => {
                left.insert(id);
                id
            }
        }
    });
    (input, left)
}
