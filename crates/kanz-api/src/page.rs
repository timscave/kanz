//! The page built from `ui/`, in the binary. A debug build reads it from `ui/dist` as it is asked
//! for.

use std::borrow::Cow;

use axum::Json;
use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use kanz_ops::{Code, Problem};
use rust_embed::RustEmbed;
use serde_json::{Value, json};

use crate::refusal::Refusal;

#[derive(RustEmbed)]
#[folder = "../../ui/dist"]
#[allow_missing = true]
struct Files;

const NOT_BUILT: &str = "<!doctype html><meta charset=\"utf-8\"><title>Kanz</title>\
<p>The server is running, but its page was not built into it. Run <code>npm run build</code> in \
<code>ui/</code> and build Kanz again.</p>";

/// The page's own files and nothing else. The desktop shell sends the same (`protocol.ts`).
const POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; \
style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'self'; \
base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// A Kanz server is here, which one, and of which process.
pub(crate) async fn health() -> Json<Value> {
    Json(json!({
        "app": "kanz",
        "version": env!("CARGO_PKG_VERSION"),
        "pid": std::process::id(),
    }))
}

/// That Kanz is here, and nothing about it: anyone on the network can ask.
pub(crate) async fn health_on_the_network() -> Json<Value> {
    Json(json!({"app": "kanz"}))
}

fn file(body: Cow<'static, [u8]>, kind: &str) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "no-cache"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, POLICY),
        ],
        body,
    )
        .into_response()
}

pub(crate) async fn serve(method: Method, uri: Uri) -> Response {
    let path = uri.path();
    let missing = || {
        Refusal(
            Problem::new(Code::NotFound, format!("There is no {method} {path}."))
                .next("GET /v1/openapi.json has every route."),
        )
        .into_response()
    };
    if path.starts_with("/v1") {
        return missing();
    }
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let name = match path.trim_start_matches('/') {
        "" => "index.html",
        name => name,
    };
    match Files::get(name) {
        Some(found) => file(found.data, found.metadata.mimetype()),
        None if name == "index.html" => {
            file(NOT_BUILT.as_bytes().into(), "text/html; charset=utf-8")
        }
        None => missing(),
    }
}
