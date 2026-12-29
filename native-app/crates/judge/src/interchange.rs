//! The answers about timelines as files of other editors.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use uncut_compat::json::{number, stringify};
use uncut_core::flatten_sequences;
use uncut_core::interchange::{
    MediaRef, SourceFile, TimelineClip, TimelineFormat, TimelineSource, import_timeline,
    read_fcpxml, write_timeline,
};
use uncut_model::{JsonField, MediaKind, Project};

fn text<'a>(input: &'a Value, key: &str) -> Result<&'a str> {
    input[key].as_str().with_context(|| format!("no {key}"))
}

pub fn write(input: &Value, project: &Value) -> Result<Value> {
    let project = Arc::new(Project::from_value(project.clone())?);
    let project = flatten_sequences(&project).map_err(|refused| anyhow!(refused.message))?;
    let format = match text(input, "format")? {
        "edl" => TimelineFormat::Edl,
        _ => TimelineFormat::Fcpxml,
    };
    let written = write_timeline(&project, format, |media| {
        SourceFile::new(media.path.clone())
    });
    Ok(json!({ "text": written.text, "warnings": written.warnings }))
}

pub fn read(input: &Value) -> Result<Value> {
    let file = match read_fcpxml(text(input, "text")?) {
        Ok(file) => file,
        Err(problem) => return Ok(json!({ "problem": problem })),
    };
    let mut answer = json!({
        "name": file.name,
        "fps": number(file.fps),
        "clips": file.clips.iter().map(described).collect::<Value>(),
        "warnings": file.warnings,
    });
    if let Some(canvas) = file.canvas {
        answer["canvas"] = canvas.to_value();
    }
    Ok(answer)
}

fn described(clip: &TimelineClip) -> Value {
    let mut described = json!({
        "lane": number(clip.lane),
        "start": number(clip.start),
        "in": number(clip.in_frame),
        "duration": number(clip.duration),
    });
    let (kind, key, source) = match &clip.plays {
        TimelineSource::File(path) => ("picture", "path", path),
        TimelineSource::Title(text) => ("text", "text", text),
    };
    described["kind"] = kind.into();
    described[key] = source.as_str().into();
    if let Some(name) = &clip.name {
        described["name"] = name.as_str().into();
    }
    if let Some(gain) = clip.gain_db {
        described["gainDb"] = number(gain);
    }
    if let Some(dissolve) = clip.dissolve {
        described["dissolve"] = number(dissolve);
    }
    described
}

fn media_ref(media: &Value) -> Result<(String, MediaRef)> {
    let kind = match text(media, "kind")? {
        "audio" => MediaKind::Audio,
        "image" => MediaKind::Image,
        _ => MediaKind::Video,
    };
    let id = text(media, "id")?.to_owned();
    Ok((text(media, "path")?.to_owned(), MediaRef { id, kind }))
}

pub fn plan(input: &Value, project: &Value) -> Result<Value> {
    let project = Project::from_value(project.clone())?;
    let file = match read_fcpxml(text(input, "text")?) {
        Ok(file) => file,
        Err(problem) => return Ok(json!({ "problem": problem })),
    };
    let media = input["media"].as_array().context("media is a list")?;
    let found: HashMap<_, _> = media.iter().map(media_ref).collect::<Result<_>>()?;
    let media = project.media.iter().map(|media| media.id.clone());
    let tracks = project.tracks.iter().map(|track| track.id.clone());
    let mut taken: HashSet<_> = media.chain(tracks).collect();
    let media_of = |clip: &TimelineClip| match &clip.plays {
        TimelineSource::File(path) => found.get(path).cloned(),
        TimelineSource::Title(_) => None,
    };
    let planned = match import_timeline(&project, &file, media_of, &mut taken) {
        Ok(planned) => planned,
        Err(problem) => return Ok(json!({ "problem": problem })),
    };
    let ops: Value = planned.ops.iter().map(JsonField::to_value).collect();
    Ok(json!({
        "ops": stringify(&ops),
        "warnings": planned.warnings,
        "clips": planned.clips(),
    }))
}
