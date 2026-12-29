//! `media_search` and `media_describe`: moments in the footage of this Mac's projects.

use std::path::PathBuf;

use serde_json::{Value, json};
use uncut_compat::json::{number, to_text};
use uncut_compat::text::{trim, utf16_len};
use uncut_protocol::{
    FootageFind, FootageHit, FootageKind, FootageSearch, FootageSource, MediaRecent, RecentMedia,
    RecentMediaSearch, call as ask,
};

use super::arguments::{given, text};
use super::{Arguments, Call, ToolAnswer};
use crate::hosts::{Indexed, Moment};
use crate::js::head;
use crate::permissions::Access;

const KINDS: [&str; 6] = ["video", "image", "audio", "capture", "import", "generated"];
const LONGEST_QUERY: usize = 200;
const MOST_FOUND: f64 = 30.0;
const MOST_MOMENTS: f64 = 30.0;
const LONGEST_NOTE: usize = 500;
const PLACE: &str = "A moment with media is in this project: start and end are its frames, usable as in. Bring in anything with a path with media_import {path}; then place it with timeline_edit.";

pub async fn search(call: Call) -> ToolAnswer {
    let kind = text(&call.arguments, "kind").map(str::to_lowercase);
    if kind.as_deref().is_some_and(|kind| !KINDS.contains(&kind)) {
        return ToolAnswer::refused("kind is video, image, audio, capture, import or generated.");
    }
    let scope = given(&call.arguments, "scope").map(|scope| scope.as_str().unwrap_or_default());
    if scope.is_some_and(|scope| !["project", "all"].contains(&scope)) {
        return ToolAnswer::refused("scope is project or all.");
    }
    let query = head(
        text(&call.arguments, "query").unwrap_or_default(),
        LONGEST_QUERY,
    );
    let is_auto = call.caller.access() == Access::Auto;
    let is_only_here = !is_auto && call.caller.is_web_used().await;
    let client = &call.caller.hosts().client;
    let found = match is_only_here {
        true => Vec::new(),
        false => {
            let asked = RecentMediaSearch {
                query: Some(query.clone()),
                kind: kind.clone(),
                limit: Some(MOST_FOUND),
            };
            let found = ask::<MediaRecent>(client, asked).await;
            found.map(|found| found.entries).unwrap_or_default()
        }
    };
    let asked = FootageSearch {
        query: query.clone(),
        this_project: is_only_here || scope == Some("project"),
        limit: Some(MOST_MOMENTS),
    };
    let hits = match ask::<FootageFind>(client, asked).await {
        Ok(found) => found.hits,
        Err(refusal) => return ToolAnswer::refused(refusal.message),
    };
    let fps = call.view.project.canvas.fps;
    let is_asked = |hit: &&FootageHit| match kind.as_deref() {
        Some(kind @ ("video" | "image" | "audio")) => word_of(hit.kind) == kind,
        _ => true,
    };
    let moments: Vec<_> = hits
        .iter()
        .filter(is_asked)
        .map(|hit| moment(hit, fps))
        .collect();
    let mut note = match (found.is_empty() && moments.is_empty(), query.as_str()) {
        (false, _) => PLACE.to_string(),
        (true, query) => nothing(query),
    };
    let indexed = call
        .caller
        .hosts()
        .media
        .as_ref()
        .map(|desk| desk.indexed());
    note += &not_indexed(indexed.unwrap_or_default());
    if is_only_here {
        note += " After web content this searched this project only.";
    }
    let found: Vec<_> = found.iter().map(shown).collect();
    ToolAnswer::value(&json!({ "moments": moments, "found": found, "note": note }))
}

fn nothing(query: &str) -> String {
    let matching = match query {
        "" => String::new(),
        query => format!("matching \"{query}\" "),
    };
    format!(
        "Nothing {matching}in the footage index or other projects. Offer to record it (screen_record, or the argent tools if you have them) or ask the user for footage before drawing a placeholder."
    )
}

fn not_indexed(Indexed { clips, indexed }: Indexed) -> String {
    if clips <= indexed {
        return String::new();
    }
    format!(
        " {} of this project's {clips} clips have no transcript in the index yet: transcript_read adds one, or the user can index them all in the Media panel.",
        clips - indexed
    )
}

fn word_of(kind: FootageKind) -> &'static str {
    match kind {
        FootageKind::Video => "video",
        FootageKind::Image => "image",
        FootageKind::Audio => "audio",
    }
}

/// In the project with its media and frames, else with the file to import.
fn moment(hit: &FootageHit, fps: f64) -> Value {
    let mut shown = match &hit.media {
        Some(media) => json!({
            "media": media,
            "start": number((hit.start * fps).floor()),
            "end": number((hit.end * fps).ceil()),
        }),
        None => json!({ "path": hit.path, "project": hit.project.name }),
    };
    let words = [&hit.before, &hit.matched, &hit.after].into_iter();
    let words: Vec<_> = words
        .map(String::as_str)
        .filter(|part| !part.is_empty())
        .collect();
    shown["name"] = hit.name.as_str().into();
    shown["source"] = match hit.source {
        FootageSource::Speech => "speech",
        FootageSource::Visual => "visual",
    }
    .into();
    shown["startSeconds"] = number(hit.start);
    shown["endSeconds"] = number(hit.end);
    shown["text"] = words.join(" ").into();
    shown
}

fn shown(media: &RecentMedia) -> Value {
    let mut shown = json!({
        "path": media.path,
        "name": media.name,
        "kind": word_of(media.kind),
        "origin": media.origin,
    });
    if let Some(seconds) = media.seconds {
        shown["seconds"] = number(seconds);
    }
    let size = media.width.zip(media.height);
    if let Some((width, height)) = size.filter(|(width, height)| *width > 0.0 && *height > 0.0) {
        shown["size"] = format!("{width}x{height}").into();
    }
    shown["project"] = media.project.name.as_str().into();
    for (key, value) in [("device", &media.device), ("app", &media.app)] {
        if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
            shown[key] = value.as_str().into();
        }
    }
    shown["created"] = media.created.as_str().into();
    shown["import"] = match media.copies {
        Some(true) => "copied into this project's media/imports",
        _ => "referenced where it is",
    }
    .into();
    shown
}

pub async fn describe(call: Call) -> ToolAnswer {
    let project = &call.view.project;
    let asked = given(&call.arguments, "media");
    let media = project
        .media
        .iter()
        .find(|media| asked.and_then(Value::as_str) == Some(&media.id));
    let Some(media) = media else {
        let asked = asked.map_or("undefined".to_string(), to_text);
        return ToolAnswer::refused(format!(
            "There's no media \"{asked}\". project_read lists the media ids."
        ));
    };
    let Some(moments) = moments(&call.arguments, project.canvas.fps) else {
        return ToolAnswer::refused(format!(
            "moments is a list of {{ start, end, text }}: project frames of the media, end after start, text up to {LONGEST_NOTE} characters."
        ));
    };
    let Some(desk) = &call.caller.hosts().media else {
        return ToolAnswer::refused(super::import::NOT_HERE);
    };
    let stored = moments.len();
    let file: PathBuf = call.view.folder.join(&media.path);
    match desk.describe(file, moments).await {
        Ok(()) => ToolAnswer::value(&json!({
            "media": media.id,
            "stored": stored,
            "note": "On this Mac only; media_search finds these now.",
        })),
        Err(refusal) => {
            ToolAnswer::refused(format!("Couldn't read {}: {}", media.name, refusal.message))
        }
    }
}

fn moments(arguments: &Arguments, fps: f64) -> Option<Vec<Moment>> {
    let list = arguments.get("moments")?.as_array()?;
    let moments = list.iter().map(|moment| {
        let start = super::arguments::whole(moment.get("start")?)?;
        let end = super::arguments::whole(moment.get("end")?)?;
        let text = moment.get("text")?.as_str()?;
        let is_good = end > start && !trim(text).is_empty() && utf16_len(text) <= LONGEST_NOTE;
        is_good.then(|| Moment {
            start: start as f64 / fps,
            end: end as f64 / fps,
            text: text.to_string(),
        })
    });
    let moments: Vec<_> = moments.collect::<Option<_>>()?;
    (!moments.is_empty()).then_some(moments)
}
