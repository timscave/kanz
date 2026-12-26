//! A refusal on the wire: the [`Problem`] as it is, with a status that says what kind it is.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kanz_ops::{Code, Problem};

pub(crate) struct Refusal(pub Problem);

pub(crate) fn status(code: Code) -> StatusCode {
    match code {
        Code::InvalidInput => StatusCode::BAD_REQUEST,
        Code::Unauthorized => StatusCode::UNAUTHORIZED,
        Code::OverLimit => StatusCode::FORBIDDEN,
        Code::NotFound => StatusCode::NOT_FOUND,
        Code::Ambiguous
        | Code::Refused
        | Code::NothingToDo
        | Code::Differs
        | Code::Stale
        | Code::NeedsChoice
        | Code::NotSetUp
        | Code::KeyReused
        | Code::OtherBudget
        | Code::OtherFormat
        | Code::Replaced => StatusCode::CONFLICT,
        Code::Busy | Code::NoBudget => StatusCode::SERVICE_UNAVAILABLE,
        Code::DiskFull => StatusCode::INSUFFICIENT_STORAGE,
        Code::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl From<Problem> for Refusal {
    fn from(problem: Problem) -> Self {
        Self(problem)
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (status(self.0.code), Json(self.0)).into_response()
    }
}
