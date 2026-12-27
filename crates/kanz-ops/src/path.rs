//! Where a request of an operation goes. The command line, `kanz mcp` and a copy ask in one way.

use serde_json::{Map, Value};

use crate::{Definition, Problem};

/// The month it is, in the place of one in a path.
pub const CURRENT: &str = "current";

/// Everything but letters, digits and `-._~`, as `%20`.
pub fn escape(text: &str) -> String {
    use std::fmt::Write;
    let mut escaped = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            escaped.push(byte.into());
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
    }
    escaped
}

/// A value of an input as a path or a query has it.
pub fn in_words(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(all) => all.iter().map(in_words).collect::<Vec<_>>().join(","),
        other => other.to_string(),
    }
}

impl Definition {
    /// Its path, with the fields of an input in their places. They are taken out of the input.
    pub fn filled(&self, input: &mut Map<String, Value>) -> Result<String, Problem> {
        let mut path = String::from("/v1");
        for part in self.path.split('/').skip(1) {
            path.push('/');
            match part
                .strip_prefix('{')
                .and_then(|name| name.strip_suffix('}'))
            {
                Some(name) => {
                    let value = input.remove(name).filter(|value| !value.is_null());
                    let value = value
                        .map(|value| in_words(&value))
                        .or_else(|| (name == "month").then(|| CURRENT.to_owned()))
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| Problem::invalid(format!("Say which {name}.")))?;
                    path.push_str(&escape(&value));
                }
                None => path.push_str(part),
            }
        }
        Ok(path)
    }
}
