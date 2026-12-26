//! The tools, one for each operation that is at the door of MCP.

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use kanz_commands::ALL;
use kanz_commands::admin::ADMIN;
use kanz_commands::sync::{SYNC, syncing};
use kanz_ops::{Definition, Door, Kind, Problem};
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde_json::{Value, json};

/// The fields that hold what a person typed, or what quotes it. An answer that has some says which.
/// A connected app has the name it was given, a problem of the books may name a record, and what is said
/// of a conflict may name one or quote another change.
const FROM_OUTSIDE: [&str; 11] = [
    "connections",
    "did",
    "last_change",
    "memo",
    "message",
    "note",
    "problems",
    "reason",
    "then",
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
    let of_the_main_server = SYNC
        .iter()
        .map(|one| (one.definition, one.input_schema(), one.output_schema()));
    of_the_budget
        .chain(of_the_main_server)
        .chain(of_the_file)
        .filter(|(definition, ..)| definition.is_at(Door::Mcp))
        .map(|(definition, input, output)| tool(definition, input, output))
        .collect()
});

/// The operation behind a tool.
pub(crate) fn find(name: &str) -> Option<Definition> {
    let of_the_budget = || kanz_commands::operation(name).map(|one| one.definition);
    let of_the_file = || kanz_commands::admin::admin(name).map(|one| one.definition);
    let of_the_main_server = || syncing(name).map(|one| one.definition);
    of_the_budget()
        .or_else(of_the_file)
        .or_else(of_the_main_server)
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

/// A refusal as the assistant reads it. Its message may quote a name or a title, and nothing in it
/// says whether it does. What to do next quotes one only from the records or the changes it lists.
pub(crate) fn refusal(problem: &Problem) -> Value {
    let mut refusal = json!(problem);
    let mut found = vec!["message"];
    let lists = [
        ("candidates", !problem.candidates.is_empty()),
        ("changes", !problem.changes.is_empty()),
    ];
    found.extend(lists.iter().filter(|(_, has)| *has).map(|(name, _)| *name));
    if found.len() > 1 && problem.next.is_some() {
        found.push("next");
    }
    refusal[MARK] = json!(found);
    refusal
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

/// Says in an answer that the budget is another one than in the answers before. Without it a number
/// from one of those would be used on the wrong record: the next write is made for this budget (R52).
pub(crate) fn of_another_budget(mut answer: Value) -> Value {
    if let Some(fields) = answer.as_object_mut() {
        let says = "The budget was replaced since your last answer. Read again what you need: a number \
                    you had before may stand for something else now.";
        fields.insert("budget_replaced".to_owned(), json!(says));
    }
    answer
}

#[cfg(test)]
mod tests {
    use kanz_ops::{Candidate, Code, LaterChange};

    use super::*;

    #[test]
    fn what_quotes_a_person_is_marked_wherever_it_is() {
        let marks = |answer: Value| marked(answer)[MARK].take();
        let wrong = json!({"fine": false, "problems": ["Rent in 2026-12 is not what it was."]});
        assert_eq!(marks(wrong), json!(["problems"]));
        assert_eq!(marks(json!({"fine": true, "problems": []})), Value::Null);
        let status = json!({"last_change": "Added Rent", "connections": [{"name": "Mine"}]});
        assert_eq!(marks(status), json!(["connections", "last_change"]));
        for name in ["did", "memo", "note", "reason", "title", "titles"] {
            let within = json!({"list": [{name: "Rent"}]});
            assert_eq!(marks(within), json!([name]));
        }
        let conflict = json!({
            "message": "There is one called Rent already.", "next": "Rename that one first.",
            "mine": {"did": "Added Rent", "input": {"what": "category", "note": "Mine"}},
            "with": [{"did": "Renamed Rent", "then": "It also needs “Added Rent”."}],
        });
        let list = json!({"version": 1, "conflicts": [conflict]});
        assert_eq!(marks(list), json!(["did", "message", "note", "then"]));
    }

    #[test]
    fn a_refusal_is_marked_too() {
        let marks = |problem: &Problem| refusal(problem)[MARK].take();
        let plain = Problem::refused("Mine is revoked already.").next("Do something else.");
        assert_eq!(marks(&plain), json!(["message"]));
        assert_eq!(refusal(&plain)["message"], plain.message);
        let near = Problem {
            candidates: vec![Candidate {
                id: 1,
                name: "Rent".to_owned(),
                within: None,
            }],
            ..Problem::new(Code::NotFound, "Nothing is called Rant.").next("The closest: Rent.")
        };
        assert_eq!(marks(&near), json!(["message", "candidates", "next"]));
        let later = Problem {
            changes: vec![LaterChange {
                change: 1,
                did: "Added Rent".to_owned(),
            }],
            ..Problem::refused("It is in the way.")
        };
        assert_eq!(marks(&later), json!(["message", "changes"]));
    }
}
