//! Files on their way between a window on another computer and this server.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CONTENT_DISPOSITION, CONTENT_LENGTH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde_json::{Value, json};
use uncut_protocol::ExportPhase;

use super::files::send;
use crate::paths;
use crate::service::Core;
use crate::uploads::{Failed, Looks, Part, Progress};

const NO_EXPORT: &str = "No finished export with that id on this server.";

#[derive(Deserialize)]
pub(super) struct Whole {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
pub(super) struct PartAsked {
    #[serde(default)]
    name: String,
    size: u64,
    offset: u64,
}

#[derive(Deserialize)]
pub(super) struct KnownAsked {
    name: String,
    size: u64,
    digest: String,
}

/// Where a file is that the project has already, or that none has come yet.
pub(super) async fn known(
    State(core): State<Arc<Core>>,
    Query(asked): Query<KnownAsked>,
) -> Response {
    let looks = Looks {
        name: asked.name,
        size: asked.size,
        digest: asked.digest,
    };
    let known = core.uploads.known(looks).await;
    let progress = known.map_or(Progress::Arrived(0), Progress::Finished);
    answer(Ok(told(&progress)))
}

pub(super) async fn upload(
    State(core): State<Arc<Core>>,
    Query(asked): Query<Whole>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let size = headers.get(CONTENT_LENGTH);
    let size = size.and_then(|size| size.to_str().ok()?.parse().ok());
    let uploads = Arc::clone(&core);
    let received = to_its_end(&core, async move {
        uploads.uploads.receive(&asked.name, size, body).await
    });
    let received = received.await;
    answer(received.map(|path| json!({ "path": path })))
}

pub(super) async fn upload_part(
    State(core): State<Arc<Core>>,
    Path(id): Path<String>,
    Query(asked): Query<PartAsked>,
    body: Body,
) -> Response {
    let uploads = Arc::clone(&core);
    let received = to_its_end(&core, async move {
        let part = Part {
            id: &id,
            name: &asked.name,
            size: asked.size,
            offset: asked.offset,
        };
        uploads.uploads.receive_part(part, body).await
    });
    let received = received.await;
    answer(received.map(|progress| told(&progress)))
}

pub(super) async fn upload_progress(
    State(core): State<Arc<Core>>,
    Path(id): Path<String>,
) -> Response {
    let progress = core.uploads.progress(&id).await;
    answer(progress.map(|progress| told(&progress)))
}

pub(super) async fn cancel_upload(
    State(core): State<Arc<Core>>,
    Path(id): Path<String>,
) -> Response {
    let cancelled = core.uploads.cancel(&id).await;
    answer(cancelled.map(|()| json!({})))
}

/// The video of a finished export of this server, and never a path that someone names.
pub(super) async fn export(
    State(core): State<Arc<Core>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let jobs = core.exports.jobs().now();
    let mut finished = jobs.iter().filter(|job| job.phase == ExportPhase::Done);
    let Some(job) = finished.find(|job| job.id == id) else {
        return answer(Err((StatusCode::NOT_FOUND, NO_EXPORT.to_string())));
    };
    let path = std::path::Path::new(&job.output);
    let mut response = send(path, &headers).await;
    let name = paths::name_of(path);
    let name = utf8_percent_encode(&name, NON_ALPHANUMERIC);
    let name = format!("attachment; filename*=UTF-8''{name}");
    if let Ok(name) = HeaderValue::from_str(&name) {
        response.headers_mut().insert(CONTENT_DISPOSITION, name);
    }
    response
}

/// Also when the sender hangs up, which drops everything that waits for it.
async fn to_its_end<T: Send + 'static>(
    core: &Core,
    receiving: impl Future<Output = Result<T, Failed>> + Send + 'static,
) -> Result<T, Failed> {
    let received = core.runtime.spawn(receiving).await;
    received.unwrap_or_else(|_| {
        Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "The upload stopped after an error of its own.".to_owned(),
        ))
    })
}

fn told(progress: &Progress) -> Value {
    match progress {
        Progress::Arrived(offset) => json!({ "offset": offset }),
        Progress::Finished(path) => json!({ "path": path }),
    }
}

fn answer(result: Result<Value, Failed>) -> Response {
    let from_anywhere = [(ACCESS_CONTROL_ALLOW_ORIGIN, "*")];
    match result {
        Ok(value) => (from_anywhere, axum::Json(value)).into_response(),
        Err((status, message)) => (status, from_anywhere, message).into_response(),
    }
}
