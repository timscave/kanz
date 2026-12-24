//! Puts the path, the query and the body of a request together into the input of an operation. A
//! path and a query hold only text, so the schema says what a value there is.

use std::collections::BTreeMap;

use kanz_commands::Operation;
use kanz_ops::Problem;
use serde_json::{Map, Value};

/// What a text may stand for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Kinds {
    number: bool,
    truth: bool,
    list: bool,
    text: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Fields(BTreeMap<String, Kinds>);

fn look(schema: &Value, root: &Value, kinds: &mut Kinds) {
    if let Some(name) = schema["$ref"].as_str() {
        let part = name.strip_prefix('#').and_then(|path| root.pointer(path));
        if let Some(part) = part {
            look(part, root, kinds);
        }
    }
    for one in ["anyOf", "oneOf", "allOf"]
        .iter()
        .filter_map(|of| schema[*of].as_array())
        .flatten()
    {
        look(one, root, kinds);
    }
    let types = &schema["type"];
    let types = types
        .as_array()
        .map_or(std::slice::from_ref(types), |all| all);
    for one in types.iter().filter_map(Value::as_str) {
        match one {
            "integer" | "number" => kinds.number = true,
            "boolean" => kinds.truth = true,
            "array" => kinds.list = true,
            "string" => kinds.text = true,
            _ => {}
        }
    }
}

impl Kinds {
    fn read(self, text: String) -> Value {
        if self.number
            && let Ok(number) = text.parse::<serde_json::Number>()
        {
            return Value::Number(number);
        }
        match text.as_str() {
            "true" if self.truth => Value::Bool(true),
            "false" if self.truth => Value::Bool(false),
            _ if self.list && !self.text => Value::Array(
                text.split(',')
                    .map(|one| Value::String(one.trim().to_owned()))
                    .collect(),
            ),
            _ => Value::String(text),
        }
    }
}

impl Fields {
    pub(crate) fn of(operation: &Operation) -> Self {
        let schema = operation.input_schema();
        let fields = schema["properties"].as_object().into_iter().flatten();
        Self(
            fields
                .map(|(name, field)| {
                    let mut kinds = Kinds::default();
                    look(field, &schema, &mut kinds);
                    (name.clone(), kinds)
                })
                .collect(),
        )
    }

    /// The body first, then the query, then the path, which has the last word.
    pub(crate) fn read(
        &self,
        body: &[u8],
        texts: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Value, Problem> {
        let mut input = if body.is_empty() {
            Map::new()
        } else {
            match serde_json::from_slice(body) {
                Ok(Value::Object(fields)) => fields,
                Ok(_) => return Err(Problem::invalid("The body is not a JSON object.")),
                Err(error) => {
                    return Err(Problem::invalid(format!("The body is not JSON: {error}.")));
                }
            }
        };
        for (name, text) in texts {
            let kinds = self.0.get(&name).copied().unwrap_or_default();
            input.insert(name, kinds.read(text));
        }
        Ok(Value::Object(input))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(name: &str, texts: &[(&str, &str)]) -> Value {
        let operation = kanz_commands::operation(name).unwrap();
        let texts = texts.iter().map(|&(a, b)| (a.to_owned(), b.to_owned()));
        Fields::of(operation).read(b"", texts).unwrap()
    }

    #[test]
    fn a_text_becomes_what_the_schema_says() {
        assert_eq!(
            read(
                "find_transactions",
                &[
                    ("account", "3"),
                    ("limit", "20"),
                    ("text", "12"),
                    ("payee", "Marché")
                ]
            ),
            json!({"account": 3, "limit": 20, "text": "12", "payee": "Marché"})
        );
        assert_eq!(
            read(
                "delete_transaction",
                &[("transaction", "8"), ("dry_run", "true")]
            ),
            json!({"transaction": 8, "dry_run": true})
        );
    }

    #[test]
    fn a_body_that_is_no_object_is_refused() {
        let operation = kanz_commands::operation("assign").unwrap();
        let fields = Fields::of(operation);
        assert!(fields.read(b"[1]", []).is_err());
        assert!(fields.read(b"{", []).is_err());
    }
}
