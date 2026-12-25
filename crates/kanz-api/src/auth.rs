//! Who asks. Each launch has a token for the owner, and a connected app has one of its own. What a
//! token may do goes by whose it is, and never by what the client says it is.

use axum::body::to_bytes;
use axum::extract::{MatchedPath, Request, State as Extract};
use axum::http::header::{AUTHORIZATION, CONNECTION};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kanz_commands::admin::ADMIN;
use kanz_commands::{Caller, Door, Who, token_hash};
use kanz_ops::{Code, Problem};
use subtle::ConstantTimeEq;

use crate::State;
use crate::refusal::Refusal;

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

async fn caller(state: &State, headers: &HeaderMap) -> Result<Option<Caller>, Problem> {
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
    let connected = state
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

/// Whether a token opens a route under `/v1/admin`: the owner's opens all, the assistant's what the
/// operations have at its door, and a script's none. `route` is the path as the router has it, and
/// there is none for an address that nothing answers at.
fn opens(who: Who, method: &Method, route: Option<&str>) -> bool {
    match who {
        Who::Owner => true,
        Who::Assistant(_) => route
            .and_then(|route| route.strip_prefix("/v1"))
            .is_some_and(|route| {
                ADMIN.iter().any(|one| {
                    let definition = one.definition;
                    definition.is_at(Door::Mcp)
                        && definition.path == route
                        && definition.method.word() == method.as_str()
                })
            }),
        Who::Script(_) => false,
    }
}

/// Lets a request under `/v1` in when it has a token, and under `/v1/admin` when that opens it.
pub(crate) async fn check(
    Extract(state): Extract<State>,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if path != "/v1" && !path.starts_with("/v1/") {
        return next.run(request).await;
    }
    let admin = path.starts_with("/v1/admin");
    let caller = match caller(&state, request.headers()).await {
        Ok(Some(caller)) => caller,
        Ok(None) => {
            let refused = Problem::new(Code::Unauthorized, "This needs a token of the budget.")
                .next("Send it as Authorization: Bearer <token>. One that was revoked is made again in Settings.");
            return refuse(request, Refusal(refused)).await;
        }
        Err(refused) => return refuse(request, Refusal(refused)).await,
    };
    let route = request.extensions().get::<MatchedPath>();
    let route = route.map(MatchedPath::as_str);
    if admin && !opens(caller.who, request.method(), route) {
        let who = match caller.who {
            Who::Assistant(_) => "An assistant",
            _ => "A connected app",
        };
        let refused = Problem::new(Code::Unauthorized, format!("{who} cannot do this."))
            .next("Do it in the app, or with kanz on the computer that has the budget.");
        return refuse(request, (StatusCode::FORBIDDEN, axum::Json(refused))).await;
    }
    state.idle.asked();
    request.extensions_mut().insert(caller);
    next.run(request).await
}
