//! Everything as a file, for the owner's own app and command line. An assistant has `export_budget`,
//! which writes the file and does not send it.

use axum::extract::{Extension, RawQuery};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use kanz_commands::Who;
use kanz_commands::export::{ExportFormat, everything};
use kanz_ops::Problem;

use crate::file::Taken;
use crate::refusal::Refusal;

/// `GET /v1/admin/export?format=json` or `csv`.
pub(crate) async fn export(
    Extension(file): Extension<Taken>,
    RawQuery(query): RawQuery,
) -> Result<Response, Refusal> {
    let (format, kind) = match query.as_deref() {
        None | Some("" | "format=json") => (ExportFormat::Json, "application/json"),
        Some("format=csv") => (ExportFormat::Csv, "application/zip"),
        Some(_) => {
            return Err(Problem::invalid("The format is json or csv.").into());
        }
    };
    // Nobody but the owner gets here: see `auth::opens`. The log line goes to the same file.
    let export = file
        .run(move |commands| {
            let export = everything(commands, format)?;
            export.log(commands, Who::Owner)?;
            Ok(export)
        })
        .await?;
    let name = format!("{}.{}", export.stem, export.ending);
    Ok((
        [
            (CONTENT_TYPE, kind.to_owned()),
            (
                CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        export.content,
    )
        .into_response())
}
