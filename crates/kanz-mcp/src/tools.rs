//! The tools, one for each operation that is at the door of MCP.

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use kanz_commands::ALL;
use kanz_commands::admin::ADMIN;
use kanz_ops::{Definition, Door, Kind};
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde_json::{Value, json};

/// The fields that hold what a person typed, or what quotes it. An answer that has some says which.
/// A connected app has the name it was given, and a problem of the books may name a record.
const FROM_OUTSIDE: [&str; 9] = [
    "connections",
    "did",
    "last_change",
    "memo",
    "note",
    "problems",
    "reason",
    "title",
    "titles",
];

/// The field of an answer that names them.
pub(crate) const MARK: &str = "text_from_outside";

fn object(schema: Value) -> Arc<JsonObject> {
    match schema {
        Value::Object(fields) => Arc::new(fields),
        _ => Arc::default(),
    }
}

fn tool(definition: Definition, mut input: Value, output: Value) -> Tool {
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
        .with_raw_output_schema(object(output))
        .with_annotations(annotations)
}

static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    let of_the_budget = ALL
        .iter()
        .map(|one| (one.definition, one.input_schema(), one.output_schema()));
    let of_the_file = ADMIN
        .iter()
        .map(|one| (one.definition, one.input_schema(), one.output_schema()));
    of_the_budget
        .chain(of_the_file)
        .filter(|(definition, ..)| definition.is_at(Door::Mcp))
        .map(|(definition, input, output)| tool(definition, input, output))
        .collect()
});

/// The operation behind a tool.
pub(crate) fn find(name: &str) -> Option<Definition> {
    let of_the_budget = || kanz_commands::operation(name).map(|one| one.definition);
    let of_the_file = || kanz_commands::admin::admin(name).map(|one| one.definition);
    of_the_budget()
        .or_else(of_the_file)
        .filter(|definition| definition.is_at(Door::Mcp))
}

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
