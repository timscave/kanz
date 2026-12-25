//! One route for each operation of the registry, and for each of the owner's own.

use axum::body::{Body, Bytes};
use axum::extract::{Extension, RawPathParams, RawQuery};
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, patch, post, put};
use kanz_commands::admin::Admin;
use kanz_commands::{Caller, Commands, Operation};
use kanz_ops::{Definition, Method, Problem};
use serde_json::Value;

use crate::State;
use crate::file::Taken;
use crate::input::Fields;
use crate::refusal::Refusal;

pub(crate) fn json(value: &impl serde::Serialize) -> Result<Response, Problem> {
    let body = serde_json::to_vec(value)
        .map_err(|error| Problem::new(kanz_ops::Code::Internal, error.to_string()))?;
    Ok(([(CONTENT_TYPE, "application/json")], Body::from(body)).into_response())
}

/// A route that reads its input by the schema and answers with what `run` does.
fn made(
    definition: Definition,
    schema: &Value,
    run: impl Fn(Value, &Commands, Caller) -> Result<Value, Problem> + Copy + Send + Sync + 'static,
) -> MethodRouter<State> {
    let fields = Fields::of(schema);
    let answer = async move |Extension(file): Extension<Taken>,
                             Extension(caller): Extension<Caller>,
                             path: RawPathParams,
                             RawQuery(query): RawQuery,
                             body: Bytes|
                -> Result<Response, Refusal> {
        let query: Vec<(String, String)> =
            serde_html_form::from_str(query.as_deref().unwrap_or_default())
                .map_err(|error| Problem::invalid(format!("The query cannot be read: {error}.")))?;
        let path = path
            .iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()));
        let input = fields.read(&body, query.into_iter().chain(path))?;
        Ok(file
            .run(move |commands| json(&run(input, commands, caller)?))
            .await?)
    };
    match definition.method {
        Method::Get => get(answer),
        Method::Post => post(answer),
        Method::Put => put(answer),
        Method::Patch => patch(answer),
        Method::Delete => delete(answer),
    }
}

pub(crate) fn route(operation: &'static Operation) -> MethodRouter<State> {
    made(
        operation.definition,
        &operation.input_schema(),
        move |input, commands, caller| commands.call(operation.name(), input, caller),
    )
}

/// `auth::check` has made sure that who asks may do it.
pub(crate) fn admin_route(operation: &'static Admin) -> MethodRouter<State> {
    let definition = operation.definition;
    made(
        definition,
        &operation.input_schema(),
        move |input, commands, caller| (operation.run)(input, commands, caller.who),
    )
}
