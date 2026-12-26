//! One route for each operation of the registry, and for each of the owner's own.

use axum::body::{Body, Bytes};
use axum::extract::{Extension, RawPathParams, RawQuery, State as Extract};
use axum::handler::Handler;
use axum::http::header::{CONTENT_TYPE, Entry};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, patch, post, put};
use kanz_commands::admin::Admin;
use kanz_commands::queue::{Asked, Found, answer_without_a_budget};
use kanz_commands::{Answered, Caller, Commands, Operation};
use kanz_core::Id;
use kanz_ops::{Code, Definition, Method, OPENED, Problem};
use kanz_sync::Wrote;
use serde_json::Value;

use crate::State;
use crate::auth::MadeFor;
use crate::file::Taken;
use crate::input::Fields;
use crate::refusal::Refusal;

pub(crate) fn json(value: &impl serde::Serialize) -> Result<Response, Problem> {
    let body = serde_json::to_vec(value)
        .map_err(|error| Problem::new(Code::Internal, error.to_string()))?;
    Ok(([(CONTENT_TYPE, "application/json")], Body::from(body)).into_response())
}

/// Says that an answer is of another file than the one that is served, so that a client that holds
/// the budget leaves its version and its patch out (R51).
fn of_another_file(mut answer: Response, history: &str) -> Response {
    if let Ok(opened) = HeaderValue::try_from(format!("{history}-before")) {
        answer.headers_mut().insert(OPENED, opened);
    }
    answer
}

/// What a request asks, by the schema of its operation.
pub(crate) fn read(
    fields: &Fields,
    path: &RawPathParams,
    query: Option<&str>,
    body: &Bytes,
) -> Result<Value, Problem> {
    let query: Vec<(String, String)> = serde_html_form::from_str(query.unwrap_or_default())
        .map_err(|error| Problem::invalid(format!("The query cannot be read: {error}.")))?;
    let path = path
        .iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()));
    fields.read(body, query.into_iter().chain(path))
}

fn on<T: 'static>(method: Method, answer: impl Handler<T, State>) -> MethodRouter<State> {
    match method {
        Method::Get => get(answer),
        Method::Post => post(answer),
        Method::Put => put(answer),
        Method::Patch => patch(answer),
        Method::Delete => delete(answer),
    }
}

/// The answer on the wire. `history` is the one that the request was made for.
fn written(answered: &Answered, history: &str) -> Result<Response, Problem> {
    let answer = json(&answered.value)?;
    Ok(if answered.of_this_file {
        answer
    } else {
        of_another_file(answer, history)
    })
}

/// A route that reads its input by the schema and answers with what `run` does.
fn made(
    definition: Definition,
    schema: &Value,
    run: impl Fn(Value, &Commands, Caller, &str) -> Result<Answered, Problem>
    + Copy
    + Send
    + Sync
    + 'static,
) -> MethodRouter<State> {
    let fields = Fields::of(schema);
    let answer = async move |Extract(state): Extract<State>,
                             Extension(file): Extension<Taken>,
                             Extension(caller): Extension<Caller>,
                             Extension(MadeFor(history)): Extension<MadeFor>,
                             path: RawPathParams,
                             RawQuery(query): RawQuery,
                             body: Bytes|
                -> Result<Response, Refusal> {
        let input = read(&fields, &path, query.as_deref(), &body)?;
        let run =
            move |commands: &Commands| written(&run(input, commands, caller, &history)?, &history);
        let answer = file.run(run).await;
        if let Err(problem) = &answer
            && file.commands.is_offline()
        {
            state.following().failed(problem, &file.opened);
        }
        Ok(answer?)
    };
    on(definition.method, answer)
}

pub(crate) fn route(operation: &'static Operation) -> MethodRouter<State> {
    if operation.writes() {
        return write(operation);
    }
    made(
        operation.definition,
        &operation.input_schema(),
        move |input, commands, caller, history| {
            commands.call_for(history, operation.name(), input, caller)
        },
    )
}

/// What this machine can do with a write by itself.
enum Here {
    /// All of it.
    Done(Response),
    /// The same on an `offline.db`: it is in the queue now, and is sent later.
    Kept(Response),
    /// It goes to the main server. Its row in the queue, when it was sent before.
    Goes(Option<Id>),
}

/// How often a write begins again when the budget or the role of this machine is another one by the
/// time it has its turn.
const TIMES: usize = 5;

/// A write. On a copy it goes to the main server, and the answer is what came back with the log. The
/// budget is let go of before that is waited for, since it may be replaced (R46). While the main server
/// is away it is made here, on an `offline.db`.
fn write(operation: &'static Operation) -> MethodRouter<State> {
    let fields = Fields::of(&operation.input_schema());
    let answer = async move |Extract(state): Extract<State>,
                             Extension(file): Extension<Taken>,
                             Extension(caller): Extension<Caller>,
                             Extension(MadeFor(history)): Extension<MadeFor>,
                             path: RawPathParams,
                             RawQuery(query): RawQuery,
                             body: Bytes|
                -> Result<Response, Refusal> {
        let input = read(&fields, &path, query.as_deref(), &body)?;
        let asked = Asked {
            history,
            operation,
            input,
            caller,
        };
        let opened = file.opened.clone();
        let problem = match make(&state, file, asked).await {
            Ok(answer) => return Ok(answer),
            Err(problem) => problem,
        };
        // One that names records or changes was found on the history that the write came to: on another one it
        // is refused before anything is looked up (R49). So the numbers are of that file.
        let has_numbers = !problem.changes.is_empty() || !problem.candidates.is_empty();
        let refused = Refusal(problem).into_response();
        // Another file may be served since the write came. Who was revoked is told of none.
        Ok(match state.host.file.now() {
            _ if refused.status() == StatusCode::UNAUTHORIZED => refused,
            _ if has_numbers => of(&opened, refused),
            Some(file) => of(&file.opened, refused),
            None => refused,
        })
    };
    on(operation.definition.method, answer)
}

/// Makes a write on the file that is served, or has the main server make it.
async fn make(state: &State, mut file: Taken, asked: Asked) -> Result<Response, Problem> {
    let patch = asked.input["patch"] == Value::Bool(true);
    for _ in 0..TIMES {
        let write = asked.clone();
        let waits = file.commands.is_offline() && state.following().waits_for_the_first_try();
        let here = file.run(move |commands| here(commands, &write, waits));
        let here = here.await;
        if let Err(problem) = &here
            && file.commands.is_offline()
        {
            state.following().failed(problem, &file.opened);
        }
        let found = match here? {
            Here::Done(answer) => {
                if file.commands.may_have_ended_a_row(asked.caller.who) {
                    state.following().look();
                }
                return Ok(of(&file.opened, answer));
            }
            Here::Kept(answer) => {
                match file.commands.is_behind() {
                    true => state.following().lacks(),
                    false => state.following().made(),
                }
                return Ok(of(&file.opened, answer));
            }
            Here::Goes(found) => found,
        };
        let (path, version) = (
            file.commands.path().to_owned(),
            file.commands.budget().version,
        );
        let opened = file.opened.clone();
        drop(file);
        let wrote = state.following().write(asked.clone(), found).await?;
        let (row, has_all) = match wrote {
            Wrote::Again => {
                file = state.host.file.to_write().await?;
                continue;
            }
            Wrote::Over(row) => (row, true),
            Wrote::Queued(row) => (row, false),
        };
        // The one that is served now, which the log may have been written to since.
        let history = asked.history;
        file = match state.host.file.to_read().await {
            Ok(file) => file,
            Err(failed) => {
                // The change is safe, and only the budget is not there.
                let answer = state.host.file.without_it(move || {
                    let answered = answer_without_a_budget(&path, row, version, failed)?;
                    written(&answered, &history)
                });
                return Ok(of(&opened, answer.await?));
            }
        };
        let answer = file.run(move |commands| {
            let answered = match commands.answer(row, patch, has_all)? {
                Some(answered) => answered,
                None => commands.is_queued(row, patch)?,
            };
            written(&answered, &history)
        });
        let answer = answer.await?;
        return Ok(of(&file.opened, answer));
    }
    Err(Problem::new(
        Code::Busy,
        "The connection to the main server comes and goes, so nothing was changed.",
    )
    .next("Try again in a moment."))
}

/// Says which file an answer is of, unless it is of another one. The request may have come to one that
/// is not served any more.
fn of(opened: &str, mut answer: Response) -> Response {
    if let (Ok(opened), Entry::Vacant(place)) = (
        HeaderValue::try_from(opened),
        answer.headers_mut().entry(OPENED),
    ) {
        place.insert(opened);
    }
    answer
}

/// `waits` is whether it is not known yet if the main server is there, and this server may end before it is.
fn here(commands: &Commands, asked: &Asked, waits: bool) -> Result<Here, Problem> {
    let Asked {
        history,
        operation,
        input,
        caller,
    } = asked;
    let goes = || commands.goes_to_the_main_server(operation, input);
    if !goes() {
        match commands.call_for(history, operation.name(), input.clone(), *caller) {
            Ok(answered) => return written(&answered, history).map(Here::Done),
            // It became a copy a moment ago, and nothing was done.
            Err(_) if goes() => {}
            Err(problem) => return Err(problem),
        }
    }
    // Without an answer the file has to be made again first, and nothing was done.
    if commands.is_offline()
        && !waits
        && let Some(answered) = commands.write_here(asked)?
    {
        return written(&answered, history).map(Here::Kept);
    }
    let found = match commands.find(asked) {
        // The budget comes again, and this waits for it like any other that has its turn.
        Err(Problem {
            code: Code::Internal | Code::NoBudget,
            ..
        }) if commands.confirmed().has_lost_its_file() => None,
        found => found?,
    };
    Ok(match found {
        Some(Found::Answered(answered)) => Here::Done(written(&answered, history)?),
        Some(Found::Queued(row)) => Here::Goes(Some(row)),
        None => Here::Goes(None),
    })
}

/// `auth::check` has made sure that who asks may do it. What these change belongs to the machine, so
/// they are done whichever budget is served.
pub(crate) fn admin_route(operation: &'static Admin) -> MethodRouter<State> {
    let definition = operation.definition;
    made(
        definition,
        &operation.input_schema(),
        move |input, commands, caller, _| {
            (operation.run)(input, commands, caller.who).map(Answered::here)
        },
    )
}
