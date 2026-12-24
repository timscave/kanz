//! Who asks. Each launch has a token for the owner, and a connected app has one of its own.

use axum::extract::{Request, State as Extract};
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
pub use kanz_commands::Caller;
use kanz_commands::Door;
use kanz_ops::{Code, Problem};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::State;
use crate::refusal::Refusal;

/// A client says with it which door it is: `cli` or `mcp`.
const DOOR: &str = "kanz-door";

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub fn new_token() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    hex(&bytes)
}

/// What the file keeps of a connected app's token.
pub fn hash(token: &str) -> String {
    hex(&Sha256::digest(token))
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
            connection: None,
        }));
    }
    let hash = hash(token);
    let connected = state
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

/// Lets a request under `/v1` in when it has a token, and only the owner's under `/v1/admin`.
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
            return Refusal(
                Problem::new(Code::Unauthorized, "This needs the token of the budget.")
                    .next("Send it as Authorization: Bearer <token>."),
            )
            .into_response();
        }
        Err(refused) => return Refusal(refused).into_response(),
    };
    if admin && caller.connection.is_some() {
        let refused = Problem::new(Code::Unauthorized, "A connected app cannot do this.")
            .next("Do it in the app, or with kanz on the computer that has the budget.");
        return (axum::http::StatusCode::FORBIDDEN, axum::Json(refused)).into_response();
    }
    request.extensions_mut().insert(caller);
    next.run(request).await
}
