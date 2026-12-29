//! What is made of the open project's footage, and the files of its graphics, for a window on
//! another computer that draws the project itself. It asks again with the tag it has.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use axum::extract::{Path as Asked, State};
use axum::http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::json;
use uncut_analysis::vision::need_called;
use uncut_engine::MediaLibrary;

use super::files::not_found;
use crate::Footage;
use crate::service::Core;

/// The steps between the frames of a strip, as JSON.
pub(crate) const STRIP_LAYOUT: &str = "x-uncut-strip";

/// The name of the file, percent-encoded. Its ending says how it is read.
pub(crate) const FILE_NAME: &str = "x-uncut-name";

const LARGEST_DRAWING: u64 = 32 * 1024 * 1024;

/// What is sent, the tag of this version of it, and the layout of a strip.
struct Made {
    body: Vec<u8>,
    tag: String,
    name: Option<String>,
    layout: Option<String>,
}

type Maker = fn(&Footage, &[&str]) -> Option<Made>;

pub(super) async fn made(
    State(core): State<Arc<Core>>,
    Asked(what): Asked<String>,
    headers: HeaderMap,
) -> Response {
    let footage = core.material.clone();
    let making = core.runtime.spawn_blocking(move || make(&footage, &what));
    let mut response = match making.await.ok().flatten() {
        Some(made) => answer(made, &headers),
        None => not_found(),
    };
    let headers = response.headers_mut();
    headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn answer(made: Made, asked: &HeaderMap) -> Response {
    let Ok(tag) = HeaderValue::from_str(&made.tag) else {
        return not_found();
    };
    if asked.get(IF_NONE_MATCH) == Some(&tag) {
        return (StatusCode::NOT_MODIFIED, [(ETAG, tag)]).into_response();
    }
    let mut response = ([(ETAG, tag)], made.body).into_response();
    let name = made
        .name
        .map(|name| utf8_percent_encode(&name, NON_ALPHANUMERIC).to_string());
    if let Some(name) = name.and_then(|name| HeaderValue::from_str(&name).ok()) {
        response.headers_mut().insert(FILE_NAME, name);
    }
    let layout = made.layout.and_then(|it| HeaderValue::from_str(&it).ok());
    if let Some(layout) = layout {
        response.headers_mut().insert(STRIP_LAYOUT, layout);
    }
    response
}

fn make(footage: &Footage, what: &str) -> Option<Made> {
    let parts: Vec<_> = what.split('/').collect();
    let (kind, rest) = parts.split_first()?;
    let maker: Maker = match *kind {
        "poster" => |footage, of| whole(&footage.poster(only(of)?)?),
        "strip" => |footage, of| strip(footage, only(of)?),
        "peaks" => |footage, of| peaks(footage, only(of)?),
        "levels" => |footage, of| levels(footage, only(of)?),
        "matte" => matte,
        "faces" => faces,
        "graphic" => graphic,
        "fonts" => |footage, _| fonts(footage),
        "font" => font,
        "drawing" => |footage, of| drawing(&footage.path(only(of)?)?),
        _ => return None,
    };
    maker(footage, rest)
}

fn only<'a>(parts: &[&'a str]) -> Option<&'a str> {
    match parts {
        [only] => Some(only),
        _ => None,
    }
}

fn number<N: std::str::FromStr>(text: &str) -> Option<N> {
    text.parse().ok()
}

fn tag_of(file: &Path) -> Option<String> {
    let about = fs::metadata(file).ok().filter(fs::Metadata::is_file)?;
    let changed = about.modified().ok()?;
    let changed = changed.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some(format!("\"{:x}-{:x}\"", about.len(), changed.as_nanos()))
}

fn whole(file: &Path) -> Option<Made> {
    let tag = tag_of(file)?;
    let body = fs::read(file).ok()?;
    Some(Made {
        body,
        tag,
        name: Some(crate::paths::name_of(file)),
        layout: None,
    })
}

/// Of the footage, only what is drawn from its text.
fn drawing(file: &Path) -> Option<Made> {
    let is_svg = file.extension()?.eq_ignore_ascii_case("svg");
    let size = fs::metadata(file).ok()?.len();
    (is_svg && size <= LARGEST_DRAWING).then(|| whole(file))?
}

fn strip(footage: &Footage, media: &str) -> Option<Made> {
    let strip = footage.filmstrip(media);
    let strip = strip.or_else(|| footage.make_filmstrip(media))?;
    Some(Made {
        layout: serde_json::to_string(&strip.layout).ok(),
        ..whole(&strip.picture)?
    })
}

fn peaks(footage: &Footage, media: &str) -> Option<Made> {
    let body = footage.peaks_json(media)?;
    made_from(footage, media, body)
}

fn levels(footage: &Footage, media: &str) -> Option<Made> {
    let levels = footage.envelope(&media.to_owned())?;
    let body = json!({ "rate": levels.rate, "db": levels.db });
    made_from(footage, media, body.to_string().into_bytes())
}

/// It is as old as the footage it is made from.
fn made_from(footage: &Footage, media: &str, body: Vec<u8>) -> Option<Made> {
    Some(Made {
        body,
        tag: tag_of(&footage.path(media)?)?,
        name: None,
        layout: None,
    })
}

fn matte(footage: &Footage, of: &[&str]) -> Option<Made> {
    let [media, needs, step] = of else {
        return None;
    };
    whole(&footage.matte_file(media, need_called(needs)?, number(step)?)?)
}

fn faces(footage: &Footage, of: &[&str]) -> Option<Made> {
    let [media, step] = of else { return None };
    whole(&footage.faces_file(media, number(step)?)?)
}

fn graphic(footage: &Footage, name: &[&str]) -> Option<Made> {
    let name = name.join("/");
    let name = percent_decode_str(&name).decode_utf8().ok()?;
    whole(&footage.file(&name)?)
}

/// By its place in the list and its name, since the list changes.
fn font(footage: &Footage, of: &[&str]) -> Option<Made> {
    let [place, name] = of else { return None };
    let name = percent_decode_str(name).decode_utf8().ok()?;
    let fonts = footage.brand_fonts();
    let font = fonts.get(number::<usize>(place)?)?;
    (crate::paths::name_of(font) == name).then(|| whole(font))?
}

/// The names of the fonts and the tags of their files.
fn fonts(footage: &Footage) -> Option<Made> {
    let fonts = footage.brand_fonts();
    let listed = fonts.iter().map(|font| {
        let name = font.file_name().unwrap_or_default().to_string_lossy();
        json!([name, tag_of(font)])
    });
    let body = listed.collect::<serde_json::Value>().to_string();
    Some(Made {
        tag: format!("\"{}\"", crate::remote::digest(&body)),
        body: body.into_bytes(),
        name: None,
        layout: None,
    })
}
