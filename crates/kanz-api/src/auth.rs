//! Who asks. Each launch has a token for the owner, and a connected app has one of its own. What a
//! token may do goes by whose it is, and never by what the client says it is.
//!
//! There are two listeners. The one for this computer lets everyone in but the devices, and the one
//! on the network lets in nobody but them. A token at the other one is like one that is not known.

use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{MatchedPath, Request, State as Extract};
use axum::http::header::Entry;
use axum::http::header::{AUTHORIZATION, CONNECTION};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use kanz_commands::admin::ADMIN;
use kanz_commands::{Caller, Door, LARGEST_BODY, Who, is_device_token, token_hash, too_large};
use kanz_ops::{Code, OPENED, Problem, history};
use subtle::ConstantTimeEq;

use crate::connections::Shown;
use crate::file::Taken;
use crate::refusal::{Refusal, status};
use crate::{State, copy, network};

/// Where a request came in. The router of each listener says it, so no request can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Listener {
    /// The address that only this computer reaches.
    Here,
    /// The one on a private network.
    Network,
}

/// A client says with it which door it is, for the change log: `cli` or `mcp`. A copy says it of the one
/// who made the change there, and has every door.
const DOOR: &str = "kanz-door";

/// Which history a write was made for.
#[derive(Clone)]
pub(crate) struct MadeFor(pub(crate) String);

impl MadeFor {
    /// What the client says with `Kanz-Opened`. One that says nothing means the file that was served
    /// as its request came in, before it waited for anything (R53): `came_to` is the history of that
    /// one. What names no file, such as a text that cannot be read or two of them, is the name of no
    /// history either, and refused for that.
    fn of(headers: &HeaderMap, came_to: String) -> Self {
        let mut says = headers.get_all(OPENED).iter().filter(|one| !one.is_empty());
        Self(match (says.next().map(HeaderValue::to_str), says.next()) {
            (None, _) => came_to,
            (Some(Ok(opened)), None) => history(opened).to_owned(),
            _ => String::new(),
        })
    }
}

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

/// What is read and thrown away of a body that is too large, and how long the next part of it may take.
const THROWN_AWAY: usize = 64 << 20;
const NEXT_PART: Duration = Duration::from_secs(10);

/// The whole body of a request that was let in, or why it is not taken.
async fn whole(body: Body) -> Result<Bytes, Response> {
    let mut parts = body.into_data_stream();
    let mut all = Vec::new();
    while let Some(part) = parts.next().await {
        // Whoever sent it is gone.
        let Ok(part) = part else {
            return Err(StatusCode::BAD_REQUEST.into_response());
        };
        if all.len() + part.len() <= LARGEST_BODY {
            all.extend_from_slice(&part);
            continue;
        }
        drop(all);
        // A client that is still sending when the connection is closed never gets to the answer, and
        // would send the same again.
        let mut thrown_away = 0;
        let is_read = loop {
            match tokio::time::timeout(NEXT_PART, parts.next()).await {
                Ok(None) => break true,
                Ok(Some(Ok(part))) if thrown_away <= THROWN_AWAY => thrown_away += part.len(),
                _ => break false,
            }
        };
        let mut refused = (StatusCode::PAYLOAD_TOO_LARGE, Json(too_large())).into_response();
        if !is_read {
            let close = HeaderValue::from_static("close");
            refused.headers_mut().insert(CONNECTION, close);
        }
        return Err(refused);
    }
    Ok(all.into())
}

/// Every answer says which file it is of, a refusal too (R49). Only somebody without a token is not
/// told that there is one, and that is also who was revoked while the write waited.
fn of_the_file(mut response: Response, opened: &str) -> Response {
    if response.status() == StatusCode::UNAUTHORIZED {
        return response;
    }
    let opened = HeaderValue::try_from(opened);
    if let (Ok(opened), Entry::Vacant(place)) = (opened, response.headers_mut().entry(OPENED)) {
        place.insert(opened);
    }
    response
}

/// Whether a token is the owner's, which only this computer has.
fn is_the_owners(state: &State, token: &str) -> bool {
    bool::from(token.as_bytes().ct_eq(state.token.as_bytes()))
}

fn token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    value.strip_prefix("Bearer ")
}

/// Refuses a request while no budget can be opened. Nobody can be looked up then but the owner, and
/// the reason is for the owner alone. A stranger on the network waits for this as for any refusal.
async fn unopened(
    (state, listener): (&State, Listener),
    request: Request,
    problem: Problem,
) -> Response {
    let is_the_owner = listener == Listener::Here
        && token(request.headers()).is_some_and(|token| is_the_owners(state, token));
    if is_the_owner {
        return refuse(request, Refusal(problem), listener).await;
    }
    let peer = network::peer(&request);
    if let Some(peer) = peer {
        network::unopened(state, peer).await;
    }
    let problem = Problem::new(Code::Busy, "Kanz cannot answer this now.").next("Try again later.");
    refuse(request, Refusal(problem), listener).await
}

async fn caller(
    state: &State,
    listener: Listener,
    file: &Taken,
    headers: &HeaderMap,
) -> Result<Option<Caller>, Problem> {
    let Some(token) = token(headers) else {
        return Ok(None);
    };
    let says = headers.get(DOOR).and_then(|door| door.to_str().ok());
    let says = says.and_then(Door::read);
    let of_a_client = says.filter(|door| matches!(door, Door::Cli | Door::Mcp));
    match listener {
        Listener::Here => {
            if is_the_owners(state, token) {
                return Ok(Some(Caller {
                    door: of_a_client.unwrap_or(Door::App),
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
        Listener::Network => match file.commands.device(&hash) {
            None => return Ok(None),
            // After a swap the request has its place already, and is not refused for a second one.
            Some(_) if file.has_a_place() => file.clone(),
            Some(device) => file.clone().at(state.host.network.places.take(device)?),
        },
    };
    let expected = move |who| matches!(who, Who::Device(_)) == (listener == Listener::Network);
    let who = file
        .run(move |commands| commands.connected(&hash, expected))
        .await?;
    Ok(who.map(|who| Caller {
        door: match who {
            Who::Device(_) => says.unwrap_or(Door::Api),
            Who::Assistant(_) => of_a_client.unwrap_or(Door::Mcp),
            _ => of_a_client.unwrap_or(Door::Api),
        },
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
    // Before anything is waited for (R53).
    let came_to = state.host.file.history();
    // Before anything of the request is read. The headers of a copy count nowhere else.
    let of_a_copy = listener == Listener::Network
        && path != copy::HELLO
        && copy::is_of_a_copy(request.headers());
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
        match state.host.network.is_of(peer, device) {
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
    let fits = async |file: &Taken, headers: &HeaderMap, who| match who {
        Who::Device(device) if of_a_copy => {
            copy::check(&state.host.network, file, headers, device).await
        }
        _ => Ok(()),
    };
    let (mut caller, asked_of, made_for) = {
        let file = match state.host.file.to_read().await {
            Ok(file) => file,
            Err(problem) => return unopened((&state, listener), request, problem).await,
        };
        match look(&file, request.headers()).await {
            Ok(caller) => {
                if let Err(problem) = fits(&file, request.headers(), caller.who).await {
                    let opened = file.opened.clone();
                    drop(file);
                    let refused = refuse(request, Refusal(problem), listener).await;
                    return of_the_file(refused, &opened);
                }
                let made_for = MadeFor::of(request.headers(), came_to);
                (caller, file.which(), made_for)
            }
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
    let body = match whole(body).await {
        Ok(body) => body,
        Err(refused) => {
            return match state.host.file.now() {
                Some(file) => of_the_file(refused, &file.opened),
                None => refused,
            };
        }
    };
    let mut request = Request::from_parts(parts, Body::from(body));
    // Before a turn is waited for: what waits has a place too.
    let place = match caller.who {
        Who::Device(device) => match state.host.network.places.take(device) {
            Ok(place) => Some(place),
            // Like the look at its token, which finds no place either then.
            Err(problem) => return refuse(request, Refusal(problem), listener).await,
        },
        _ => None,
    };
    let file = match *request.method() {
        Method::GET | Method::HEAD => state.host.file.to_read().await,
        _ => state.host.file.to_write().await,
    };
    let mut file = match file {
        Ok(file) => file,
        Err(problem) => return unopened((&state, listener), request, problem).await,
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
        if let Err(problem) = fits(&file, request.headers(), caller.who).await {
            return of_the_file(Refusal(problem).into_response(), &file.opened);
        }
    }
    let opened = file.opened.clone();
    request.extensions_mut().insert(caller);
    request.extensions_mut().insert(made_for);
    request.extensions_mut().insert(file);
    of_the_file(next.run(request).await, &opened)
}

#[cfg(test)]
mod tests {
    use hyper::service::Service;
    use hyper_util::service::TowerToHyperService;
    use kanz_commands::{new_device_token, sample};

    use super::*;
    use crate::{Api, routes};

    /// Its connection is closed while the token is looked up, and what came by it still runs. That
    /// takes a moment nobody can choose, so here the connection is one that is not there.
    #[tokio::test]
    async fn what_came_by_a_connection_that_is_gone_is_not_done() {
        let folder = tempfile::tempdir().unwrap();
        let commands = sample::seed(&folder.path().join("kanz.db"), jiff::tz::TimeZone::UTC);
        let commands = std::sync::Arc::new(commands.unwrap());
        let token = new_device_token();
        commands.add_device("Laptop", &token_hash(&token)).unwrap();
        let api = Api::new(commands, "the owner's".to_owned());
        let router = TowerToHyperService::new(routes::on_the_network(&api.state));
        let from = [127, 0, 0, 1].into();
        let (there, _open) = api.state.host.network.enter(from);
        let (gone, _) = api.state.host.network.enter(from);
        api.state.host.network.leave(gone);
        for (peer, expected) in [
            (there, StatusCode::OK),
            (gone, StatusCode::SERVICE_UNAVAILABLE),
        ] {
            let request = Request::get("/v1/overview")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .extension(peer)
                .body(Body::empty());
            let answer = router.call(request.unwrap()).await.unwrap();
            assert_eq!(answer.status(), expected);
        }
    }
}
