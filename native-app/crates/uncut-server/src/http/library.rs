//! What the library plays and shows: sounds of a recent search, of the user's folders and of
//! Uncut, and the pictures of media of other projects. A request names an id and never a file.

use std::sync::Arc;

use axum::body::Body;
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use percent_encoding::percent_decode_str;
use tokio::io::AsyncWriteExt;
use tokio::time::timeout;
use tokio_util::io::ReaderStream;

use super::files::{Range, not_found, range_of, serve, with_cors};
use crate::service::Core;
use crate::sounds::{self, Sounds};

pub(super) const PREVIEW_PATH: &str = "/library/preview/";
pub(super) const FOLDER_PATH: &str = "/library/folder/";
pub(super) const EFFECT_PATH: &str = "/media/sfx/";
pub(super) const RECENT_PICTURE_PATH: &str = "/media/recent-thumb/";
pub(super) const FOOTAGE_PICTURE_PATH: &str = "/media/footage-thumb/";

/// A preview is listened to. A file longer than this is cut off.
const LONGEST_PREVIEW: u64 = 50 * 1024 * 1024;
const PIECE: usize = 64 * 1024;
const LONGEST_ID: usize = 64;

/// The sound of a recent search, passed on as it comes.
pub(super) async fn preview(core: &Core, path: &str, request: &HeaderMap) -> Response {
    let id = decoded(path, PREVIEW_PATH);
    let Some((source, id)) = id.as_deref().and_then(sound_in) else {
        return with_cors(not_found());
    };
    let id = format!("{source}:{id}");
    let asked = core.sounds.preview(&id, request.get(RANGE));
    let Some(answer) = asked.await else {
        return with_cors(not_found());
    };
    let is_whole = |status| [StatusCode::OK, StatusCode::PARTIAL_CONTENT].contains(&status);
    let answer = answer.ok().filter(|answer| is_whole(answer.status()));
    with_cors(match answer {
        Some(answer) => passed_on(&core.sounds, answer),
        None => (StatusCode::BAD_GATEWAY, "The preview couldn't be loaded").into_response(),
    })
}

fn passed_on(sounds: &Arc<Sounds>, mut answer: reqwest::Response) -> Response {
    let (mut into, out) = tokio::io::duplex(PIECE);
    let mut response = Body::from_stream(ReaderStream::with_capacity(out, PIECE)).into_response();
    *response.status_mut() = answer.status();
    let headers = response.headers_mut();
    for name in [CONTENT_TYPE, CONTENT_LENGTH, CONTENT_RANGE, ACCEPT_RANGES] {
        if let Some(value) = answer.headers().get(&name) {
            headers.insert(name, value.clone());
        }
    }
    headers.insert(
        CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    let patience = sounds.download_within();
    tokio::spawn(timeout(patience, async move {
        let mut left = LONGEST_PREVIEW;
        while let Ok(Some(piece)) = answer.chunk().await {
            left = left.saturating_sub(piece.len() as u64);
            if left == 0 || into.write_all(&piece).await.is_err() {
                return;
            }
        }
    }));
    response
}

/// A file that a folder of the user lists.
pub(super) async fn folder_sound(core: &Core, path: &str, request: &HeaderMap) -> Response {
    let id = decoded(path, FOLDER_PATH);
    let sounds = Arc::clone(&core.sounds);
    let finding = core.runtime.spawn_blocking(move || sounds.file_of(&id?));
    let file = finding.await.ok().flatten();
    let served = match &file {
        Some(file) => serve(file, asked_range(request)).await.ok(),
        None => None,
    };
    with_cors(served.unwrap_or_else(not_found))
}

/// A sound that comes with Uncut.
pub(super) fn effect(path: &str, request: &HeaderMap) -> Response {
    let name = decoded(path, EFFECT_PATH);
    let Some(sound) = name.and_then(|name| sounds::effect_file(&name)) else {
        return with_cors(not_found());
    };
    let size = sound.len();
    let (status, part, range) = match range_of(asked_range(request), size as u64) {
        Range::Unsatisfiable => {
            let status = StatusCode::RANGE_NOT_SATISFIABLE;
            (status, Vec::new(), Some(format!("bytes */{size}")))
        }
        Range::Whole => (StatusCode::OK, sound.into_owned(), None),
        Range::Part { start, end } => {
            let part = sound[start as usize..=end as usize].to_vec();
            let range = format!("bytes {start}-{end}/{size}");
            (StatusCode::PARTIAL_CONTENT, part, Some(range))
        }
    };
    let headers = [
        (CONTENT_TYPE, "audio/mp4"),
        (ACCEPT_RANGES, "bytes"),
        (CACHE_CONTROL, "no-store"),
    ];
    let range = range.map(|range| [(CONTENT_RANGE, range)]);
    let response = match range {
        Some(range) => (status, headers, range, part).into_response(),
        None => (status, headers, part).into_response(),
    };
    with_cors(response)
}

/// The picture of a media in the index of recent media.
pub(super) async fn recent_picture(core: &Core, path: &str) -> Response {
    let id = decoded(path, RECENT_PICTURE_PATH);
    let file = id.and_then(|id| core.recent_media.picture(&id));
    let picture = match file {
        Some(file) => tokio::fs::read(file).await.ok(),
        None => None,
    };
    picture_response(picture, "no-store")
}

/// The picture of a clip at a second, for a moment that a search found.
pub(super) async fn footage_picture(core: &Core, path: &str) -> Response {
    let asked = path.strip_prefix(FOOTAGE_PICTURE_PATH);
    let picture = match asked.and_then(moment_in) {
        Some((fingerprint, second)) => core.footage.picture(fingerprint, second).await,
        None => None,
    };
    picture_response(picture, "private, max-age=3600")
}

fn picture_response(picture: Option<Vec<u8>>, kept: &'static str) -> Response {
    match picture {
        Some(picture) => {
            let headers = [(CONTENT_TYPE, "image/jpeg"), (CACHE_CONTROL, kept)];
            (headers, picture).into_response()
        }
        None => not_found(),
    }
}

fn asked_range(request: &HeaderMap) -> Option<&str> {
    request.get(RANGE)?.to_str().ok()
}

fn decoded(path: &str, route: &str) -> Option<String> {
    let id = percent_decode_str(path.strip_prefix(route)?).decode_utf8();
    id.ok().map(|id| id.into_owned())
}

/// "openverse/<id>" or "freesound/<id>"
fn sound_in(path: &str) -> Option<(&str, &str)> {
    let (source, id) = path.split_once('/')?;
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    let is_id = !id.is_empty() && id.len() <= LONGEST_ID && id.bytes().all(is_plain);
    (["openverse", "freesound"].contains(&source) && is_id).then_some((source, id))
}

/// "<32 hexadecimal digits>/<a second>"
fn moment_in(path: &str) -> Option<(&str, u32)> {
    let (fingerprint, second) = path.split_once('/')?;
    let is_hexadecimal = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    let is_fingerprint = fingerprint.len() == 32 && fingerprint.bytes().all(is_hexadecimal);
    let is_second = second.len() <= 6 && second.bytes().all(|byte| byte.is_ascii_digit());
    let second = second.parse().ok()?;
    (is_fingerprint && is_second).then_some((fingerprint, second))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_name_ids_and_never_files() {
        assert_eq!(sound_in("openverse/a-1"), Some(("openverse", "a-1")));
        for path in [
            "openverse/",
            "openverse/../x",
            "openverse/a/b",
            "folder/a",
            "openverse",
            "https://x/a",
        ] {
            assert_eq!(sound_in(path), None, "{path}");
        }
        assert_eq!(sound_in(&format!("freesound/{}", "1".repeat(65))), None);
        let clip = "0123456789abcdef0123456789abcdef";
        assert_eq!(moment_in(&format!("{clip}/12")), Some((clip, 12)));
        for path in [
            "/1",
            "x/1",
            clip,
            &format!("{clip}/"),
            &format!("{clip}/+1"),
        ] {
            assert_eq!(moment_in(path), None, "{path}");
        }
        assert_eq!(moment_in(&format!("{clip}/1234567")), None);
        assert_eq!(moment_in(&format!("{}/1", clip.to_uppercase())), None);
    }
}
