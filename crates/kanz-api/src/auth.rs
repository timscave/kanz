//! Who asks. Each launch has a token for the owner, and a connected app has one of its own. What a
//! token may do goes by whose it is, and never by what the client says it is.
//!
//! There are two listeners. The one for this computer lets everyone in but the devices, and the one
//! on the network lets in nobody but them. A token at the other one is like one that is not known.

use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{FromRequest, MatchedPath, Request, State as Extract};
use axum::http::header::{AUTHORIZATION, CONNECTION};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kanz_commands::admin::ADMIN;
use kanz_commands::{Caller, Door, Who, is_device_token, token_hash};
use kanz_ops::{Code, Problem};
use subtle::ConstantTimeEq;

use crate::connections::Shown;
use crate::file::Taken;
use crate::refusal::{Refusal, status};
use crate::{State, network};

/// Where a request came in. The router of each listener says it, so no request can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Listener {
    /// The address that only this computer reaches.
    Here,
    /// The one on a private network.
    Network,
}

/// A client says with it which door it is, for the change log: `cli` or `mcp`.
const DOOR: &str = "kanz-door";

/// What is read of a request that is refused.
const REFUSED: usize = 64 * 1024;
/// How long that may take on the network.
const READ: Duration = Duration::from_secs(1);

/// Refuses a request once its body is read, so that its connection can carry the next one: the
/// server closes one that has a body nobody read, and says so to nobody. On the network it ends the
/// connection, and the body is read so that the client gets to the answer.
async fn refuse(request: Request, refusal: impl IntoResponse, listener: Listener) -> Response {
    let body = to_bytes(request.into_body(), REFUSED);
    let stays = match listener {
        Listener::Here => body.await.is_ok(),
        Listener::Network => {
            let _ = tokio::time::timeout(READ, body).await;
            false
        }
    };
    let mut response = refusal.into_response();
    if !stays {
        let close = HeaderValue::from_static("close");
        response.headers_mut().insert(CONNECTION, close);
    }
    response
}

async fn caller(
    state: &State,
    listener: Listener,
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
    match listener {
        Listener::Here => {
            if bool::from(token.as_bytes().ct_eq(state.token.as_bytes())) {
                return Ok(Some(Caller {
                    door: says.unwrap_or(Door::App),
                    who: Who::Owner,
                }));
            }
        }
        // Anything else is not worth a hash.
        Listener::Network if !is_device_token(token) => return Ok(None),
        Listener::Network => {}
    }
    let hash = token_hash(token);
    // Nobody without a token takes one of the few places for work, or gets as far as the file.
    let file = match listener {
        Listener::Here => file.clone(),
        Listener::Network if !file.commands.knows_device(&hash) => return Ok(None),
        Listener::Network => file.clone().at(state.network.place()?),
    };
    let expected = move |who| matches!(who, Who::Device(_)) == (listener == Listener::Network);
    let who = file
        .run(move |commands| commands.connected(&hash, expected))
        .await?;
    Ok(who.map(|who| Caller {
        door: says.unwrap_or(match who {
            Who::Assistant(_) => Door::Mcp,
            _ => Door::Api,
        }),
        who,
    }))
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
        Who::Device(_) | Who::Script(_) => false,
    }
}

/// Who asks, or why the file does not let it in.
async fn let_in(
    state: &State,
    listener: Listener,
    file: &Taken,
    headers: &HeaderMap,
    admin: Option<&Admin>,
) -> Result<Caller, (StatusCode, Json<Problem>)> {
    let refused = |status, problem| Err((status, Json(problem)));
    let caller = match caller(state, listener, file, headers).await {
        Ok(Some(caller)) => caller,
        Ok(None) => {
            let problem = match listener {
                Listener::Here => Problem::new(Code::Unauthorized, "This needs a token of the budget.")
                    .next("Send it as Authorization: Bearer <token>. One that was revoked is made again in Settings."),
                Listener::Network => Problem::new(Code::Unauthorized, "This needs the token of a device.")
                    .next("Make one with kanz devices add, on the computer that has the budget."),
            };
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
/// it the file it works with. On the network nothing goes past it, and what a device may not ask is
/// not there.
pub(crate) async fn check(
    Extract((state, listener)): Extract<(State, Listener)>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if listener == Listener::Here && path != "/v1" && !path.starts_with("/v1/") {
        return next.run(request).await;
    }
    let is_admin = listener == Listener::Here && path.starts_with("/v1/admin");
    let admin = is_admin.then(|| Admin {
        method: request.method().clone(),
        route: request.extensions().get().cloned(),
    });
    // The loop of the network says which connection a request came by. Without that, nothing could
    // end what a revoked device has open.
    let peer = network::peer(&request);
    if listener == Listener::Network && peer.is_none() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let look = async |file: &Taken, headers: &HeaderMap| {
        let look = || let_in(&state, listener, file, headers, admin.as_ref());
        let caller = look().await?;
        let (Some(peer), Who::Device(device)) = (peer, caller.who) else {
            return Ok(caller);
        };
        match state.network.is_of(peer, device) {
            Shown::Before => Ok(caller),
            // Its connection is closed when it is revoked, from here on. It may have been revoked a
            // moment before.
            Shown::First => look().await,
            Shown::Gone => {
                let problem = Problem::new(Code::Busy, "This connection was closed.")
                    .next("Nothing was done. Try again on another one.");
                Err((status(problem.code), Json(problem)))
            }
        }
    };
    let (mut caller, asked_of) = {
        let file = state.file.to_read();
        match look(&file, request.headers()).await {
            Ok(caller) => (caller, file.which()),
            Err(refusal) => {
                drop(file);
                if let (Some(peer), StatusCode::UNAUTHORIZED) = (peer, refusal.0) {
                    network::refused(&state, peer).await;
                }
                return refuse(request, refusal, listener).await;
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
    // Before a turn is waited for: what waits has a place too.
    let place = match listener {
        Listener::Here => None,
        Listener::Network => match state.network.place() {
            Ok(place) => Some(place),
            Err(problem) => return Refusal(problem).into_response(),
        },
    };
    let mut file = match *request.method() {
        Method::GET | Method::HEAD => state.file.to_read(),
        _ => state.file.to_write().await,
    };
    if let Some(place) = place {
        file = file.at(place);
    }
    // Another file took its place meanwhile. The token is one of the machine, whichever file is
    // served, but it may have been revoked while the body came or the swap was waited for.
    if !file.is(&asked_of) {
        caller = match look(&file, request.headers()).await {
            Ok(caller) => caller,
            Err(refusal) => return refusal.into_response(),
        };
    }
    request.extensions_mut().insert(caller);
    request.extensions_mut().insert(file);
    next.run(request).await
}
