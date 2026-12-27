//! The files of the open project, by media id: the footage itself, where it lies, and its posters.

use std::io::{ErrorKind, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use axum::body::Body;
use axum::http::header::{
    ACCEPT_RANGES, ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS, CACHE_CONTROL,
    CONTENT_LENGTH, CONTENT_RANGE, CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG, LAST_MODIFIED,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use percent_encoding::percent_decode_str;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::posters;
use crate::service::Core;

pub(super) const MEDIA_PATH: &str = "/media/file/";
pub(super) const POSTER_PATH: &str = "/media/thumb/";

const LONGEST_POSTER_ID: usize = 81;
const EXPOSED: &str = "Content-Range, Accept-Ranges, Content-Length, Last-Modified, ETag";
/// An SVG opened as a page runs nothing and loads nothing.
const SVG_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox";
const PIECE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Range {
    Whole,
    Part { start: u64, end: u64 },
    Unsatisfiable,
}

/// A file that the open project lists, or listed before an undo.
pub(super) async fn media(core: &Core, path: &str, request: &HeaderMap) -> Response {
    let id = id_in(path, MEDIA_PATH);
    let file = id.and_then(|id| core.shown.media_file(&id));
    let Some(file) = file else {
        return with_cors(not_found());
    };
    send(&file, request).await
}

/// The file or the part of it that is asked for.
pub(super) async fn send(file: &Path, request: &HeaderMap) -> Response {
    let asked = request.get(header::RANGE);
    let asked = asked.and_then(|range| range.to_str().ok());
    with_cors(serve(file, asked).await.unwrap_or_else(|error| {
        if error.kind() == ErrorKind::PermissionDenied {
            (StatusCode::FORBIDDEN, "Forbidden").into_response()
        } else {
            not_found()
        }
    }))
}

pub(super) async fn poster(core: &Core, path: &str) -> Response {
    let id = id_in(path, POSTER_PATH).filter(|id| id.len() <= LONGEST_POSTER_ID);
    let open = core.shown.project();
    let read = id.zip(open).map(|(id, open)| {
        core.runtime.spawn_blocking(move || {
            let poster: PathBuf = posters::find(&open, &id)?;
            std::fs::read(poster).ok()
        })
    });
    let picture = match read {
        Some(read) => read.await.ok().flatten(),
        None => None,
    };
    match picture {
        Some(picture) => {
            let headers = [(CONTENT_TYPE, "image/jpeg"), (CACHE_CONTROL, "no-store")];
            (headers, picture).into_response()
        }
        None => not_found(),
    }
}

pub(super) fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "Not found").into_response()
}

pub(super) fn with_cors(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    headers.insert(
        ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static(EXPOSED),
    );
    response
}

/// Ids have no dots and no slashes, so none of them is a way to another file.
pub(super) fn id_in(path: &str, route: &str) -> Option<String> {
    let id = percent_decode_str(path.strip_prefix(route)?)
        .decode_utf8()
        .ok()?;
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    let is_id = !id.is_empty() && !id.starts_with('-') && id.bytes().all(is_plain);
    is_id.then(|| id.into_owned())
}

pub(super) async fn serve(path: &Path, asked: Option<&str>) -> std::io::Result<Response> {
    // Opening a pipe would wait for its writer.
    if !tokio::fs::metadata(path).await?.is_file() {
        return Err(ErrorKind::NotFound.into());
    }
    let mut file = File::open(path).await?;
    let metadata = file.metadata().await?;
    if !metadata.is_file() {
        return Err(ErrorKind::NotFound.into());
    }
    let size = metadata.len();
    let range = range_of(asked, size);
    let mut response = match range {
        Range::Unsatisfiable => {
            (StatusCode::RANGE_NOT_SATISFIABLE, "Range not satisfiable").into_response()
        }
        Range::Whole => Body::from_stream(ReaderStream::with_capacity(file, PIECE)).into_response(),
        Range::Part { start, end } => {
            file.seek(SeekFrom::Start(start)).await?;
            let part = file.take(end - start + 1);
            let part = Body::from_stream(ReaderStream::with_capacity(part, PIECE));
            (StatusCode::PARTIAL_CONTENT, part).into_response()
        }
    };
    let headers = response.headers_mut();
    let mut set = |name, value: &str| {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(name, value);
        }
    };
    set(ACCEPT_RANGES, "bytes");
    set(CACHE_CONTROL, "no-store");
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    set(LAST_MODIFIED, &httpdate::fmt_http_date(modified));
    let changed = modified.duration_since(SystemTime::UNIX_EPOCH);
    let changed = changed.unwrap_or_default().as_nanos();
    set(ETAG, &format!("\"{size:x}-{changed:x}\""));
    let kind = content_type(path);
    if kind == "image/svg+xml" {
        set(CONTENT_SECURITY_POLICY, SVG_POLICY);
    }
    match range {
        Range::Unsatisfiable => set(CONTENT_RANGE, &format!("bytes */{size}")),
        Range::Whole => {
            set(CONTENT_TYPE, kind);
            set(CONTENT_LENGTH, &size.to_string());
        }
        Range::Part { start, end } => {
            set(CONTENT_TYPE, kind);
            set(CONTENT_LENGTH, &(end - start + 1).to_string());
            set(CONTENT_RANGE, &format!("bytes {start}-{end}/{size}"));
        }
    }
    Ok(response)
}

/// One range of bytes. A header that says anything else gets the whole file.
pub(super) fn range_of(header: Option<&str>, size: u64) -> Range {
    let Some((first, last)) = header.and_then(bounds) else {
        return Range::Whole;
    };
    match (number(first), number(last)) {
        (None, None) => Range::Whole,
        (None, Some(0)) => Range::Unsatisfiable,
        (None, Some(_)) if size == 0 => Range::Unsatisfiable,
        (None, Some(count)) => Range::Part {
            start: size.saturating_sub(count),
            end: size - 1,
        },
        (Some(start), Some(end)) if end < start => Range::Whole,
        (Some(start), _) if start >= size => Range::Unsatisfiable,
        (Some(start), end) => Range::Part {
            start,
            end: end.map_or(size - 1, |end| end.min(size - 1)),
        },
    }
}

fn bounds(header: &str) -> Option<(&str, &str)> {
    let (unit, range) = header.split_once('=')?;
    let (first, last) = range.split_once('-')?;
    let (first, last) = (first.trim(), last.trim());
    let is_number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let is_range = unit.trim().eq_ignore_ascii_case("bytes") && is_number(first) && is_number(last);
    is_range.then_some((first, last))
}

/// Digits past what a file can have count as the largest number.
fn number(digits: &str) -> Option<u64> {
    (!digits.is_empty()).then(|| digits.parse().unwrap_or(u64::MAX))
}

fn content_type(path: &Path) -> &'static str {
    let extension = path.extension().and_then(|extension| extension.to_str());
    let extension = extension.unwrap_or_default().to_ascii_lowercase();
    match extension.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        "flac" => "audio/flac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "caf" => "audio/x-caf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_read_as_in_the_typescript_app() {
        let part = |start, end| Range::Part { start, end };
        for (header, range) in [
            ("bytes=0-9", part(0, 9)),
            ("bytes=90-", part(90, 99)),
            ("bytes=90-500", part(90, 99)),
            ("bytes=-10", part(90, 99)),
            ("bytes=-500", part(0, 99)),
            (" Bytes = 1 - 2 ", part(1, 2)),
            ("bytes=100-", Range::Unsatisfiable),
            ("bytes=-0", Range::Unsatisfiable),
            ("bytes=99999999999999999999999-", Range::Unsatisfiable),
            ("bytes=5-2", Range::Whole),
            ("bytes=-", Range::Whole),
            ("bytes=0-1,5-6", Range::Whole),
            ("items=0-1", Range::Whole),
            ("bytes=+1-2", Range::Whole),
        ] {
            assert_eq!(range_of(Some(header), 100), range, "{header}");
        }
        assert_eq!(range_of(None, 100), Range::Whole);
        assert_eq!(range_of(Some("bytes=0-"), 0), Range::Unsatisfiable);
        assert_eq!(range_of(Some("bytes=-5"), 0), Range::Unsatisfiable);
    }

    #[test]
    fn only_ids_are_looked_up() {
        assert_eq!(
            id_in("/media/file/m-a1", MEDIA_PATH).as_deref(),
            Some("m-a1")
        );
        assert_eq!(
            id_in("/media/file/m%2Da", MEDIA_PATH).as_deref(),
            Some("m-a")
        );
        for path in [
            "/media/file/",
            "/media/file/..",
            "/media/file/../project.json",
            "/media/file/%2e%2e%2fproject.json",
            "/media/file/%2fetc%2fpasswd",
            "/media/file/a/b",
            "/media/file/a%00",
            "/media/file/%ff",
            "/media/file/M-A",
            "/media/file/-a",
            "/media/other/a",
        ] {
            assert_eq!(id_in(path, MEDIA_PATH), None, "{path}");
        }
    }
}
