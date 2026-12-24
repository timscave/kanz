//! What an assistant can read without calling a tool.

use kanz_ops::{Code, Problem};
use rmcp::model::{Resource, ResourceTemplate};
use serde_json::{Map, Value};

const JSON: &str = "application/json";
const MONTH: &str = "budget://month/";

pub(crate) fn all() -> Vec<Resource> {
    vec![
        Resource::new("budget://overview", "overview")
            .with_title("Overview")
            .with_description("Ready to assign, what needs attention, and the latest changes.")
            .with_mime_type(JSON),
        Resource::new("budget://setup", "setup")
            .with_title("Setup")
            .with_description("The accounts, the categories with their groups, and the payees.")
            .with_mime_type(JSON),
    ]
}

pub(crate) fn templates() -> Vec<ResourceTemplate> {
    vec![
        ResourceTemplate::new(format!("{MONTH}{{month}}"), "month")
            .with_title("A month")
            .with_description("Every category of a month, like budget://month/2026-12.")
            .with_mime_type(JSON),
    ]
}

/// The operation that answers for an address, and its input.
pub(crate) fn find(uri: &str) -> Result<(&'static str, Map<String, Value>), Problem> {
    match uri {
        "budget://overview" => return Ok(("get_overview", Map::new())),
        "budget://setup" => return Ok(("get_setup", Map::new())),
        _ => {}
    }
    let month = uri.strip_prefix(MONTH).filter(|month| !month.is_empty());
    let month = month
        .ok_or_else(|| Problem::new(Code::NotFound, format!("There is no resource {uri}.")))?;
    let input = Map::from_iter([("month".to_owned(), Value::from(month))]);
    Ok(("get_month", input))
}
