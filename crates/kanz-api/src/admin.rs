//! What only the owner's token reaches: the operations of [`ADMIN`], and everything as a file.

use std::io::{Cursor, Write};

use axum::extract::{Extension, RawQuery};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use kanz_commands::export;
use kanz_ops::{Code, Problem};
use zip::write::SimpleFileOptions;

use crate::file::Taken;
use crate::refusal::Refusal;

/// The CSV files in one archive.
fn archive(files: Vec<(&'static str, Vec<u8>)>) -> zip::result::ZipResult<Vec<u8>> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in files {
        archive.start_file(name, options)?;
        archive.write_all(&content)?;
    }
    Ok(archive.finish()?.into_inner())
}

/// `GET /v1/admin/export?format=json` or `csv`.
pub(crate) async fn export(
    Extension(file): Extension<Taken>,
    RawQuery(query): RawQuery,
) -> Result<Response, Refusal> {
    let csv = match query.as_deref() {
        None | Some("" | "format=json") => false,
        Some("format=csv") => true,
        Some(_) => {
            return Err(Problem::invalid("The format is json or csv.").into());
        }
    };
    let (content, today) = file
        .run(move |commands| {
            let content = if csv {
                archive(export::csv(commands)?)
                    .map_err(|error| Problem::new(Code::Internal, error.to_string()))?
            } else {
                export::json(commands)?
            };
            commands.log_admin(if csv {
                "Exported everything as CSV"
            } else {
                "Exported everything as JSON"
            })?;
            Ok((content, commands.clock().now().today))
        })
        .await?;
    let (kind, ending) = if csv {
        ("application/zip", "zip")
    } else {
        ("application/json", "json")
    };
    Ok((
        [
            (CONTENT_TYPE, kind.to_owned()),
            (
                CONTENT_DISPOSITION,
                format!("attachment; filename=\"kanz-{today}.{ending}\""),
            ),
        ],
        content,
    )
        .into_response())
}
