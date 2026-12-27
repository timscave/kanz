//! Every operation on the budget as a command. Its fields are its options, and the ones of its
//! route are given in their place: `kanz get-category Groceries --month 2026-12`.

use std::sync::LazyLock;

use clap::{Arg, ArgAction, ArgMatches, Command};
use kanz_api::Fields;
use kanz_commands::{ALL, Door, Operation};
use serde_json::{Map, Value};

fn as_words(name: &str) -> String {
    name.replace('_', "-")
}

/// The one thing a call is about: what its route names, or the text of a search.
fn in_place(operation: &Operation, field: &str) -> bool {
    operation.definition.path.contains(&format!("{{{field}}}"))
        || (operation.name() == "search" && field == "text")
}

fn is_yes_or_no(field: &Value) -> bool {
    let kind = &field["type"];
    kind == "boolean"
        || kind
            .as_array()
            .is_some_and(|kinds| kinds.contains(&Value::from("boolean")))
}

/// The description of a field, or of its type.
fn help(field: &Value, schema: &Value) -> Option<String> {
    let own = field["description"].as_str();
    let of_type = || {
        let name = field["$ref"]
            .as_str()
            .or_else(|| field["anyOf"][0]["$ref"].as_str())?;
        schema.pointer(name.strip_prefix('#')?)?["description"].as_str()
    };
    let text = own.or_else(of_type)?.replace('\n', " ");
    Some(text.trim_end_matches('.').to_owned())
}

fn choices(field: &Value, schema: &Value) -> Vec<String> {
    let of = |value: &Value| -> Vec<String> {
        let own = value["enum"].as_array().into_iter().flatten();
        let one_of = value["oneOf"].as_array().into_iter().flatten();
        own.chain(one_of.map(|one| &one["const"]))
            .filter_map(|word| word.as_str().map(str::to_owned))
            .collect()
    };
    let name = field["$ref"]
        .as_str()
        .or_else(|| field["anyOf"][0]["$ref"].as_str());
    let named = name
        .and_then(|name| name.strip_prefix('#'))
        .and_then(|path| schema.pointer(path));
    named.map_or_else(|| of(field), of)
}

fn argument(operation: &Operation, name: &str, field: &Value, schema: &Value) -> Arg {
    let needed = schema["required"]
        .as_array()
        .is_some_and(|needed| needed.contains(&Value::from(name)));
    let mut arg = Arg::new(name.to_owned())
        .required(needed)
        .value_name(name.to_uppercase());
    let words = choices(field, schema);
    let mut said = help(field, schema).unwrap_or_default();
    if !words.is_empty() {
        said = format!("{said} [{}]", words.join(", "));
    }
    arg = arg.help(said.trim().to_owned());
    if in_place(operation, name) {
        return arg;
    }
    arg = arg.long(as_words(name));
    if name != as_words(name) {
        arg = arg.alias(name.to_owned());
    }
    if is_yes_or_no(field) {
        // `--adjust` and `--adjust=no`.
        arg.num_args(0..=1)
            .require_equals(true)
            .default_missing_value("true")
            .value_name("yes|no")
    } else {
        arg.action(ArgAction::Set).allow_negative_numbers(true)
    }
}

/// The schemas, worked out once.
static SCHEMAS: LazyLock<Vec<Value>> =
    LazyLock::new(|| ALL.iter().map(Operation::input_schema).collect());

fn command(operation: &'static Operation, schema: &Value) -> Command {
    let definition = operation.definition;
    let fields = schema["properties"].as_object().into_iter().flatten();
    let words = as_words(definition.name);
    // The name an assistant uses is understood too.
    let same = words == definition.name;
    Command::new(words)
        .aliases((!same).then_some(definition.name))
        .about(definition.title)
        .long_about(definition.description)
        .args(fields.map(|(name, field)| argument(operation, name, field, schema)))
}

/// The commands, in the order of the registry.
pub(crate) fn commands() -> impl Iterator<Item = Command> {
    ALL.iter()
        .zip(SCHEMAS.iter())
        .filter(|(operation, _)| operation.definition.is_at(Door::Cli))
        .map(|(operation, schema)| command(operation, schema))
}

/// The operation a command stands for.
pub(crate) fn find(command: &str) -> Option<&'static Operation> {
    kanz_commands::operation(&command.replace('-', "_"))
}

/// What was given, as the input of the operation.
pub(crate) fn input(operation: &Operation, given: &ArgMatches) -> Map<String, Value> {
    let schema = operation.input_schema();
    let fields = Fields::of(&schema);
    let names = schema["properties"].as_object().into_iter().flatten();
    names
        .filter_map(|(name, field)| {
            let text = given.get_one::<String>(name)?.clone();
            let text = match text.as_str() {
                "yes" if is_yes_or_no(field) => "true".to_owned(),
                "no" if is_yes_or_no(field) => "false".to_owned(),
                _ => text,
            };
            Some((name.clone(), fields.value(name, text)))
        })
        .collect()
}
