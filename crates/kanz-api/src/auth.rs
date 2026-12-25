//! Who asks. Each launch has a token for the owner, and a connected app has one of its own.

use axum::Json;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{FromRequest, Request, State as Extract};
use axum::http::header::{AUTHORIZATION, CONNECTION};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kanz_commands::{Caller, Door, token_hash};
use kanz_ops::{Code, Problem};
use subtle::ConstantTimeEq;

use crate::State;
use crate::file::Taken;
use crate::refusal::status;

/// A client says with it which door it is: `cli` or `mcp`.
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
            connection: None,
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
            connection: Some(one.id),
        });
    Ok(connected)
}

/// Who asks, or why the file does not let it in.
async fn let_in(
    state: &State,
    file: &Taken,
    headers: &HeaderMap,
    admin: bool,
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
    if admin && caller.connection.is_some() {
        let problem = Problem::new(Code::Unauthorized, "A connected app cannot do this.")
            .next("Do it in the app, or with kanz on the computer that has the budget.");
        return refused(StatusCode::FORBIDDEN, problem);
    }
    Ok(caller)
}

/// Lets a request under `/v1` in when it has a token, and only the owner's under `/v1/admin`. Gives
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
    let admin = path.starts_with("/v1/admin");
    let (mut caller, asked_of) = {
        let file = state.file.to_read();
        match let_in(&state, &file, request.headers(), admin).await {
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
        caller = match let_in(&state, &file, request.headers(), admin).await {
            Ok(caller) => caller,
            Err(refusal) => return refusal.into_response(),
        };
    }
    request.extensions_mut().insert(caller);
    request.extensions_mut().insert(file);
    next.run(request).await
}
