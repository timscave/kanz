//! The OpenAPI document, made from the registry and the owner's own operations.

use std::sync::LazyLock;

use axum::response::Response;
use kanz_commands::admin::ADMIN;
use kanz_commands::sync::SYNC;
use kanz_commands::{ALL, Who};
use kanz_ops::{Definition, Method, Problem};
use serde_json::{Map, Value, json};

use crate::operations::json as answer;
use crate::refusal::Refusal;

/// Moves the types a schema defines into the document, and points at them there.
fn lift(mut schema: Value, types: &mut Map<String, Value>) -> Value {
    fn point(schema: &mut Value) {
        match schema {
            Value::Object(fields) => {
                if let Some(Value::String(at)) = fields.get_mut("$ref") {
                    *at = at.replace("#/$defs/", "#/components/schemas/");
                }
                fields.values_mut().for_each(point);
            }
            Value::Array(all) => all.iter_mut().for_each(point),
            _ => {}
        }
    }
    if let Some(fields) = schema.as_object_mut() {
        fields.remove("$schema");
        if let Some(Value::Object(defined)) = fields.remove("$defs") {
            for (name, mut one) in defined {
                point(&mut one);
                types.insert(name, one);
            }
        }
    }
    point(&mut schema);
    schema
}

/// A type by its name, so that a client's generated types have names too.
fn named(schema: Value, name: Option<&str>, types: &mut Map<String, Value>) -> Value {
    let lifted = lift(schema, types);
    let name = name
        .map(str::to_owned)
        .or_else(|| Some(lifted["title"].as_str()?.to_owned()));
    match name {
        Some(name) => {
            let at = format!("#/components/schemas/{name}");
            types.insert(name, lifted);
            json!({"$ref": at})
        }
        None => lifted,
    }
}

fn describe(
    definition: Definition,
    mut input: Value,
    output: Value,
    types: &mut Map<String, Value>,
) -> Value {
    let in_path: Vec<&str> = definition
        .path
        .split('/')
        .filter_map(|part| part.strip_prefix('{')?.strip_suffix('}'))
        .collect();
    let mut parameters = Vec::new();
    let in_query = definition.method == Method::Get;
    let needed: Vec<Value> = input["required"].as_array().cloned().unwrap_or_default();
    let fields = input["properties"].as_object().cloned().unwrap_or_default();
    // Lifted first: the parameters point at the types of the input.
    let whole = lift(input.take(), types);
    for (name, _) in &fields {
        let place = if in_path.contains(&name.as_str()) {
            "path"
        } else if in_query {
            "query"
        } else {
            continue;
        };
        let schema = whole["properties"][name].clone();
        let mut parameter = json!({
            "name": name,
            "in": place,
            "required": place == "path" || needed.contains(&json!(name)),
        });
        if let Some(description) = schema.get("description") {
            parameter["description"] = description.clone();
        }
        parameter["schema"] = schema;
        parameters.push(parameter);
    }
    let mut described = json!({
        "operationId": definition.name,
        "summary": definition.title,
        "description": definition.description,
        "x-kind": definition.kind,
        "parameters": parameters,
        "responses": {
            "200": {
                "description": "What it answers.",
                "content": {"application/json": {
                    "schema": named(output, None, types),
                }},
            },
            "4XX": {"$ref": "#/components/responses/Refused"},
        },
    });
    // The whole input under one name, path fields included: what a client writes and MCP takes.
    let name = format!(
        "{}Input",
        definition
            .name
            .split('_')
            .map(|word| word[..1].to_uppercase() + &word[1..])
            .collect::<String>()
    );
    let input = named(whole, Some(&name), types);
    described["x-input"] = input.clone();
    if !in_query {
        described["requestBody"] = json!({"content": {"application/json": {"schema": input}}});
    }
    described
}

/// The document of this version of Kanz.
pub fn document() -> Value {
    let mut types = Map::new();
    let mut paths = Map::new();
    let mut add = |definition: Definition, described: Value| {
        let path = paths
            .entry(format!("/v1{}", definition.path))
            .or_insert_with(|| json!({}));
        path[definition.method.word().to_lowercase()] = described;
    };
    for one in ALL.iter() {
        let (input, output) = (one.input_schema(), one.output_schema());
        add(
            one.definition,
            describe(one.definition, input, output, &mut types),
        );
    }
    for one in ADMIN.iter() {
        let definition = one.definition;
        let (input, output) = (one.input_schema(), one.output_schema());
        let mut described = describe(definition, input, output, &mut types);
        // The token of a script is not let in.
        described["x-owner"] = json!(true);
        add(definition, described);
    }
    for one in SYNC.iter() {
        let (input, output) = (one.input_schema(), one.output_schema());
        let mut described = describe(one.definition, input, output, &mut types);
        if !one.is_for(Who::Script(0)) {
            described["x-owner"] = json!(true);
        }
        add(one.definition, described);
    }
    let problem = named(
        schemars::schema_for!(Problem).to_value(),
        Some("Problem"),
        &mut types,
    );
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Kanz",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "A budget where every amount has a job. Every operation is here once, \
                with the name it has as an MCP tool and on the command line.",
        },
        "security": [{"token": []}],
        "paths": paths,
        "components": {
            "schemas": types,
            "responses": {"Refused": {
                "description": "Why not, and what to do next.",
                "content": {"application/json": {"schema": problem}},
            }},
            "securitySchemes": {"token": {"type": "http", "scheme": "bearer"}},
        },
    })
}

pub(crate) async fn serve() -> Result<Response, Refusal> {
    static DOCUMENT: LazyLock<Value> = LazyLock::new(document);
    Ok(answer(&*DOCUMENT)?)
}
