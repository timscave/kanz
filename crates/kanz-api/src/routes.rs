//! Every route, and which of them are at the network address too. No other file adds one.

use axum::extract::{DefaultBodyLimit, State as Extract};
use axum::http::StatusCode;
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get};
use axum::{Json, Router};
use kanz_commands::admin::ADMIN;
use kanz_commands::sync::SYNC;
use kanz_commands::{ALL, LARGEST_BODY};
use kanz_ops::{Code, Definition, Method, Problem};

use crate::auth::{self, Listener};
use crate::{State, admin, copy, events, openapi, operations, page, sync};

/// What a device may ask: to read and to change the budget. **A route that is not in this list is
/// not at the network address at all**, so one that is added later is closed there until somebody
/// writes it down here.
///
/// Two of the budget's own are left out. A budget is started on the main server, by somebody who is
/// at it. And the document of the API is about the address on this computer: it names the operations
/// on the file and the devices.
const FOR_DEVICES: [&str; 40] = [
    "GET /v1/copy/hello",
    "GET /v1/copy/file",
    "GET /v1/copy/log",
    "GET /v1/snapshot",
    "GET /v1/events",
    "GET /v1/overview",
    "GET /v1/months/{month}",
    "GET /v1/categories/{category}",
    "GET /v1/goals",
    "GET /v1/loans/{loan}",
    "GET /v1/reports/spending",
    "GET /v1/reports/income",
    "GET /v1/settings",
    "GET /v1/setup",
    "GET /v1/search",
    "GET /v1/titles",
    "GET /v1/transactions",
    "GET /v1/changes",
    "GET /v1/changes/{change}",
    "GET /v1/explain",
    "POST /v1/transactions",
    "PATCH /v1/transactions/{transaction}",
    "DELETE /v1/transactions/{transaction}",
    "POST /v1/transactions/{transaction}/restore",
    "POST /v1/transactions/category",
    "POST /v1/transfers",
    "POST /v1/assign",
    "POST /v1/move-money",
    "POST /v1/months/{month}/fund-targets",
    "POST /v1/months/{month}/cover-overspending",
    "PUT /v1/categories/{category}/goal",
    "PUT /v1/categories/{category}/pin",
    "PUT /v1/note",
    "POST /v1/accounts/{account}/reconcile",
    "POST /v1/loans/{loan}/payments",
    "PATCH /v1/loans/{loan}",
    "POST /v1/setup",
    "PATCH /v1/settings",
    "POST /v1/undo",
    "POST /v1/redo",
];

/// What is asked by another machine that keeps a copy, and by nobody on this computer: a token of it
/// opens none of these.
const FOR_DEVICES_ALONE: &str = "/v1/copy/";

/// A route under `/v1`, of one method.
struct Route {
    method: Method,
    path: String,
    answer: MethodRouter<State>,
}

impl Route {
    /// `GET /v1/months/{month}`.
    fn name(&self) -> String {
        format!("{} {}", self.method.word(), self.path)
    }
}

/// Every route under `/v1`.
fn all() -> Vec<Route> {
    let own = |path: &str, answer| Route {
        method: Method::Get,
        path: path.to_owned(),
        answer,
    };
    let of = |definition: &Definition, answer| Route {
        method: definition.method,
        path: format!("/v1{}", definition.path),
        answer,
    };
    let of_the_budget = ALL
        .iter()
        .map(|one| of(&one.definition, operations::route(one)));
    let of_the_file = ADMIN
        .iter()
        .map(|one| of(&one.definition, operations::admin_route(one)));
    let of_the_main_server = SYNC.iter().map(|one| of(&one.definition, sync::route(one)));
    [
        own("/v1/snapshot", get(events::snapshot)),
        own("/v1/events", get(events::stream)),
        own("/v1/openapi.json", get(openapi::serve)),
    ]
    .into_iter()
    .chain(of_the_budget)
    .chain(of_the_file)
    .chain(of_the_main_server)
    .chain([
        own("/v1/admin/export", get(admin::export)),
        own(copy::HELLO, get(copy::hello)),
        own("/v1/copy/file", get(copy::file)),
        own("/v1/copy/log", get(copy::log)),
    ])
    .collect()
}

/// The names of every route under `/v1`, for the test that holds who may ask what.
pub fn routes() -> Vec<String> {
    all().iter().map(Route::name).collect()
}

/// The routes for this computer: all of them but those of a copy, and the page.
pub(crate) fn here(state: &State) -> Router {
    let mut router = Router::new();
    for route in all() {
        let answer = if route.path.starts_with(FOR_DEVICES_ALONE) {
            get(copy::not_here)
        } else {
            route.answer
        };
        router = router.route(&route.path, answer);
    }
    router
        .fallback(page::serve)
        .layer(from_fn_with_state(
            (state.clone(), Listener::Here),
            auth::check,
        ))
        .layer(DefaultBodyLimit::max(LARGEST_BODY))
        // The only thing that is told to anyone.
        .route("/health", get(page::health))
        .with_state(state.clone())
}

/// What a device gets that asks for something else.
async fn closed(Extract(_): Extract<State>) -> Response {
    let problem = Problem::new(Code::Unauthorized, "A device cannot do this.")
        .next("Do it on the computer that has the budget, in the app or with kanz.");
    (StatusCode::FORBIDDEN, Json(problem)).into_response()
}

/// The routes for the network. Everything asks for the token of a device, but that Kanz is here.
pub(crate) fn on_the_network(state: &State) -> Router {
    let mut router = Router::new();
    for route in all() {
        if FOR_DEVICES.contains(&route.name().as_str()) {
            router = router.route(&route.path, route.answer);
        }
    }
    router
        .fallback(closed)
        .method_not_allowed_fallback(closed)
        .layer(from_fn_with_state(
            (state.clone(), Listener::Network),
            auth::check,
        ))
        .layer(DefaultBodyLimit::max(LARGEST_BODY))
        .route("/health", get(page::health_on_the_network))
        .with_state(state.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_open_to_a_device_is_there() {
        let all = routes();
        for one in FOR_DEVICES {
            assert!(all.iter().any(|route| route == one), "there is no {one}");
        }
    }
}
