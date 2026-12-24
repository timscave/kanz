//! The tools, one for each operation of the registry.

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use kanz_commands::{ALL, Operation};
use kanz_ops::Kind;
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde_json::{Value, json};

/// The fields that hold what a person typed or a shop is called. An answer that has some says which.
const FROM_OUTSIDE: [&str; 6] = ["did", "memo", "note", "payee", "payees", "reason"];

/// The field of an answer that names them.
pub(crate) const MARK: &str = "text_from_outside";

fn object(schema: Value) -> Arc<JsonObject> {
    match schema {
        Value::Object(fields) => Arc::new(fields),
        _ => Arc::default(),
    }
}

fn tool(operation: &Operation) -> Tool {
    let definition = operation.definition;
    let mut input = operation.input_schema();
    // It is for a client that holds the budget itself.
    if let Some(fields) = input["properties"].as_object_mut() {
        fields.remove("patch");
    }
    let annotations = ToolAnnotations::with_title(definition.title)
        .read_only(definition.kind == Kind::Read)
        .destructive(definition.kind == Kind::Destructive)
        .open_world(false);
    Tool::new(definition.name, definition.description, object(input))
        .with_title(definition.title)
        .with_raw_output_schema(object(operation.output_schema()))
        .with_annotations(annotations)
}

static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| ALL.iter().map(tool).collect());

/// What an assistant is offered.
pub fn tools() -> &'static [Tool] {
    &TOOLS
}

fn look(value: &Value, found: &mut BTreeSet<&'static str>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                let has_text = match value {
                    Value::Null => false,
                    Value::String(text) => !text.is_empty(),
                    Value::Array(all) => !all.is_empty(),
                    _ => true,
                };
                let outside = FROM_OUTSIDE.iter().find(|outside| *outside == name);
                found.extend(outside.filter(|_| has_text));
                look(value, found);
            }
        }
        Value::Array(all) => all.iter().for_each(|one| look(one, found)),
        _ => {}
    }
}

/// Says in an answer which of its fields hold text from outside, so that it is read as data.
pub(crate) fn marked(mut answer: Value) -> Value {
    let mut found = BTreeSet::new();
    look(&answer, &mut found);
    if let (false, Some(fields)) = (found.is_empty(), answer.as_object_mut()) {
        fields.insert(MARK.to_owned(), json!(found));
    }
    answer
}
