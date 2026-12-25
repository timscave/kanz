//! Who asks. Each launch has a token for the owner, and a connected app has one of its own. What a
//! token may do goes by whose it is, and never by what the client says it is.

use axum::Json;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{FromRequest, MatchedPath, Request, State as Extract};
use axum::http::header::{AUTHORIZATION, CONNECTION};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kanz_commands::admin::ADMIN;
use kanz_commands::{Caller, Door, Who, token_hash};
use kanz_ops::{Code, Problem};
use subtle::ConstantTimeEq;

use crate::State;
use crate::file::Taken;
use crate::refusal::status;

/// A client says with it which door it is, for the change log: `cli` or `mcp`.
const DOOR: &str = "kanz-door";

/// What is read of a request that is refused.
const REFUSED: usize = 64 * 1024;

/// Refuses a request once its body is read, so that its connection can carry the next one: the
/// server closes one that has a body nobody read, and says so to nobody.
async fn refuse(request: Request, refusal: impl IntoResponse) -> Response {
    let whole = to_bytes(request.into_body(), REFUSED).await.is_ok();
    let mut response = refusal.into_response();
    if !whole {
        let close = HeaderValue::from_static("close");
        response.headers_mut().insert(CONNECTION, close);
    }
    response
}

async fn caller(
    state: &State,
    file: &Taken,
    headers: &HeaderMap,
) -> Result<Option<Caller>, Problem> {
    let header = |name| headers.get(name)?.to_str().ok();
    let Some(token) =
        header(AUTHORIZATION.as_str()).and_then(|value| value.strip_prefix("Bearer "))
    else {
        return Ok(None);
    };
    let says = match header(DOOR) {
        Some("cli") => Some(Door::Cli),
        Some("mcp") => Some(Door::Mcp),
        _ => None,
    };
    if bool::from(token.as_bytes().ct_eq(state.token.as_bytes())) {
        return Ok(Some(Caller {
            door: says.unwrap_or(Door::App),
            who: Who::Owner,
        }));
    }
    let hash = token_hash(token);
    let connected = file
        .run(move |commands| commands.connected(&hash))
        .await?
        .map(|one| Caller {
            door: says.unwrap_or(if one.kind == "mcp" {
                Door::Mcp
            } else {
                Door::Api
            }),
            who: Who::of(&one),
        });
    Ok(connected)
}

/// What is asked under `/v1/admin`.
struct Admin {
    method: Method,
    /// The path as the router has it. There is none for an address that nothing answers at.
    route: Option<MatchedPath>,
}

/// Whether a token opens a route under `/v1/admin`: the owner's opens all, the assistant's what the
/// operations have at its door, and a script's none.
fn opens(who: Who, asked: &Admin) -> bool {
    match who {
        Who::Owner => true,
        Who::Assistant(_) => (asked.route.as_ref())
            .and_then(|route| route.as_str().strip_prefix("/v1"))
            .is_some_and(|route| {
                ADMIN.iter().any(|one| {
                    let definition = one.definition;
                    definition.is_at(Door::Mcp)
                        && definition.path == route
                        && definition.method.word() == asked.method.as_str()
                })
            }),
        Who::Script(_) => false,
    }
}

/// Who asks, or why the file does not let it in.
async fn let_in(
    state: &State,
    file: &Taken,
    headers: &HeaderMap,
    admin: Option<&Admin>,
) -> Result<Caller, (StatusCode, Json<Problem>)> {
    let refused = |status, problem| Err((status, Json(problem)));
    let caller = match caller(state, file, headers).await {
        Ok(Some(caller)) => caller,
        Ok(None) => {
            let problem = Problem::new(Code::Unauthorized, "This needs a token of the budget.")
                .next("Send it as Authorization: Bearer <token>. One that was revoked is made again in Settings.");
            return refused(StatusCode::UNAUTHORIZED, problem);
        }
        Err(problem) => return refused(status(problem.code), problem),
    };
    if admin.is_some_and(|asked| !opens(caller.who, asked)) {
        let who = match caller.who {
            Who::Assistant(_) => "An assistant",
            _ => "A connected app",
        };
        let problem = Problem::new(Code::Unauthorized, format!("{who} cannot do this."))
            .next("Do it in the app, or with kanz on the computer that has the budget.");
        return refused(StatusCode::FORBIDDEN, problem);
    }
    Ok(caller)
}

/// Lets a request under `/v1` in when it has a token, and under `/v1/admin` when that opens it. Gives
/// it the file it works with.
pub(crate) async fn check(
    Extract(state): Extract<State>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if path != "/v1" && !path.starts_with("/v1/") {
        return next.run(request).await;
    }
    let admin = path.starts_with("/v1/admin").then(|| Admin {
        method: request.method().clone(),
        route: request.extensions().get().cloned(),
    });
    let (mut caller, asked_of) = {
        let file = state.file.to_read();
        match let_in(&state, &file, request.headers(), admin.as_ref()).await {
            Ok(caller) => (caller, file.which()),
            Err(refusal) => {
                drop(file);
                return refuse(request, refusal).await;
            }
        }
    };
    state.idle.asked();
    // The whole request is here before it takes the file: a client that is slow to send one would
    // hold up a swap, and every write behind it.
    let (parts, body) = request.into_parts();
    let head = Request::from_parts(parts.clone(), body);
    let body = match Bytes::from_request(head, &()).await {
        Ok(body) => body,
        Err(unread) => return unread.into_response(),
    };
    let mut request = Request::from_parts(parts, Body::from(body));
    let file = match *request.method() {
        Method::GET | Method::HEAD => state.file.to_read(),
        _ => state.file.to_write().await,
    };
    // Another file took its place meanwhile, and the token has to be one of that file.
    if !file.is(&asked_of) {
        caller = match let_in(&state, &file, request.headers(), admin.as_ref()).await {
            Ok(caller) => caller,
            Err(refusal) => return refusal.into_response(),
        };
    }
    request.extensions_mut().insert(caller);
    request.extensions_mut().insert(file);
    next.run(request).await
}
