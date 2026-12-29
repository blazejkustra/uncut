//! `media_import`, and what else brings files into the project's media.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_compat::number::to_fixed;
use uncut_compat::text::trim;
use uncut_core::words::describe_op;
use uncut_model::{JsonField, Media, Op, Project};
use uncut_protocol::ImportedTimeline;
use uncut_protocol::agent::TurnEdit;

use super::arguments::given;
use super::import_plan::{Place, Planned, Skipped, add_skipped, plan};
use super::outline::hdr;
use super::{Arguments, Call, ToolAnswer};
use crate::hosts::{Arrived, ImportAsked, MediaDesk};
use crate::permissions::Access;
use crate::permissions::paths::shown;
use crate::posix::basename;

pub(super) const NOT_HERE: &str = "Nothing here can bring in media.";
const CLOSED: &str = "Uncut is closing.";
const COPIED: &str = "These lived inside another project or in .cache/work/, so they were copied into this project's media/imports (D12).";
const FRAMES: &str =
    "Frames, in and duration are project frames; probe frames is each file's length in them.";
const LUTS: &str = "To grade a clip, timeline_edit its effects with {\"module\":\"effect.look\",\"params\":{\"look\":\"<the LUT's id>\",\"intensity\":1}}.";
const TIMELINE: &str =
    "Its clips are on the timeline now. What they lost on the way is under failed.";
const CHANGED: &str = "The user or another agent changed the project since your read; the revision above includes their changes. Keep them.";

/// The files as they go into the project.
struct Files {
    paths: Vec<String>,
    /// Those that were copied, for people.
    copied: Vec<String>,
}

pub async fn import(call: Call) -> ToolAnswer {
    let (paths, name) = match asked(&call.arguments) {
        Ok(asked) => asked,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    match bring(&call, paths, name).await {
        Ok(answer) => ToolAnswer::value(&answer),
        Err(problem) => ToolAnswer::refused(problem),
    }
}

fn asked(arguments: &Arguments) -> Result<(Vec<Value>, Option<String>), &'static str> {
    let paths = match (given(arguments, "path"), given(arguments, "paths")) {
        (Some(path), None) => vec![path.clone()],
        (None, Some(paths)) => paths
            .as_array()
            .ok_or("paths must be a list of absolute paths.")?
            .clone(),
        _ => return Err("Pass path (one file or folder) or paths (a list of them), not both."),
    };
    let name = given(arguments, "name").map(|name| trim(name.as_str().unwrap_or_default()));
    if name.is_some_and(str::is_empty) {
        return Err("name must be a non-empty string.");
    }
    Ok((paths, name.map(str::to_string)))
}

impl Place {
    pub(super) async fn of(call: &Call) -> Self {
        let is_auto = call.caller.access() == Access::Auto;
        Self {
            project: call.view.folder.to_string_lossy().into_owned(),
            home: call.caller.home(),
            data_folder: call.caller.data_folder().to_string_lossy().into_owned(),
            is_only_here: !is_auto && call.caller.is_web_used().await,
        }
    }
}

/// Imports the files that paths mean, as an edit of the turn.
pub(super) async fn bring(
    call: &Call,
    paths: Vec<Value>,
    name: Option<String>,
) -> Result<Value, String> {
    let desk = call.caller.hosts().media.clone().ok_or(NOT_HERE)?;
    let place = Place::of(call).await;
    let looked = tokio::task::spawn_blocking(move || {
        let planned = plan(&paths, &place);
        (planned, place)
    });
    let (planned, place) = looked.await.map_err(|_| CLOSED)?;
    let Planned { files, skipped } = planned?;
    if name.is_some() && files.len() != 1 {
        return Err(
            "name is only for importing one file; leave it out for a folder or several paths."
                .into(),
        );
    }
    if files.is_empty() {
        let mut answer = json!({ "imported": [] });
        add_skipped(&mut answer, &skipped);
        answer["failed"] = json!([]);
        answer["note"] = "Nothing to import: no media files there.".into();
        return Ok(answer);
    }
    for file in files.iter().filter(|file| place.is_elsewhere(file)) {
        if let Some(why) = call.caller.why_never_read(file).await {
            return Err(why);
        }
    }
    let files = usable_here(&*desk, files, &place).await;
    let asked = ImportAsked {
        opening: call.view.opening,
        turn: call.caller.turn().to_string(),
        paths: files.paths,
        name,
        source: None,
        is_relative: !files.copied.is_empty(),
        work: call.caller.work().clone(),
    };
    let caller = call.caller.clone();
    let imported = call.caller.to_the_end(async move {
        let arrived = desk.import(asked).await;
        let arrived = arrived.map_err(|refusal| refusal.message)?;
        let changes = match edit_of(&arrived) {
            Some(edit) => caller.note_edit(edit, true).await,
            None => String::new(),
        };
        Ok::<_, String>((arrived, changes))
    });
    let imported = imported.await.unwrap_or_else(|| Err(CLOSED.to_string()));
    let (arrived, changes) =
        imported.map_err(|problem| format!("The import didn't finish: {problem}"))?;
    Ok(in_words(
        call,
        &place,
        skipped,
        &files.copied,
        &arrived,
        changes,
    ))
}

/// Files of other projects and scratch files are copied into this project first.
async fn usable_here(desk: &dyn MediaDesk, files: Vec<String>, place: &Place) -> Files {
    let mut usable = Files {
        paths: Vec::new(),
        copied: Vec::new(),
    };
    for file in files {
        let reused = desk.reuse(PathBuf::from(&place.project), PathBuf::from(&file));
        match reused.await {
            Ok(reused) => {
                let path = reused.path.to_string_lossy().into_owned();
                if reused.is_copy {
                    let shown = shown(&path, &place.real(&place.project), &place.home);
                    usable.copied.push(shown);
                }
                usable.paths.push(path);
            }
            Err(_) => usable.paths.push(file),
        }
    }
    usable
}

pub(super) fn line_of(media: &Media, project: &Project) -> String {
    let op = Op::from_value(json!({ "op": "add_media", "media": media.to_value() }));
    op.map_or_else(
        |_| format!("Imported {}", media.name),
        |op| describe_op(&op, project, None),
    )
}

fn edit_of(arrived: &Arrived) -> Option<TurnEdit> {
    let (revision, project) = arrived.edit.as_ref()?;
    let media = arrived.media.iter().map(|media| line_of(media, project));
    let subtitles = arrived.subtitles.iter().map(|one| {
        let plural = if one.cues == 1 { "" } else { "s" };
        let (cues, file, track) = (one.cues, basename(&one.path), &one.track);
        format!("Imported {cues} subtitle cue{plural} from {file} as track {track}")
    });
    let luts = arrived.luts.iter();
    let luts = luts.map(|lut| format!("Imported LUT {}", lut.name));
    let timeline = arrived.timeline.iter().map(line_of_timeline);
    let lines: Vec<_> = media.chain(subtitles).chain(luts).chain(timeline).collect();
    let summary = summary_of(arrived, lines.len());
    let added: Vec<_> = arrived.media.iter().map(|media| media.id.clone()).collect();
    Some(TurnEdit {
        revision: *revision,
        summary,
        lines,
        at: None,
        media: (!added.is_empty()).then_some(added),
    })
}

fn line_of_timeline(timeline: &ImportedTimeline) -> String {
    let plural = if timeline.clips == 1 { "" } else { "s" };
    let (clips, file) = (timeline.clips, basename(&timeline.path));
    format!("Imported timeline {file} with {clips} clip{plural}")
}

fn summary_of(arrived: &Arrived, count: usize) -> String {
    if let Some(timeline) = &arrived.timeline {
        return format!("Imported timeline {}", basename(&timeline.path));
    }
    match (&*arrived.media, &*arrived.subtitles, &*arrived.luts) {
        ([only], [], []) => format!("Imported {}", only.name),
        ([], [only], []) => format!("Imported subtitles {}", basename(&only.path)),
        ([], [], [only]) => format!("Imported LUT {}", only.name),
        _ => format!("Imported {count} files"),
    }
}

fn in_words(
    call: &Call,
    place: &Place,
    mut skipped: Vec<Skipped>,
    copied: &[String],
    arrived: &Arrived,
    changes: String,
) -> Value {
    let project = match &arrived.edit {
        Some((_, project)) => project,
        None => &call.view.project,
    };
    let fps = project.canvas.fps;
    let mut answer = json!({});
    if let Some((revision, _)) = &arrived.edit {
        answer["revision"] = (*revision).into();
    }
    let imported = arrived.media.iter().map(|media| facts_of(media, fps));
    answer["imported"] = imported.collect();
    if !arrived.subtitles.is_empty() {
        let subtitles = arrived.subtitles.iter().map(|one| {
            json!({
                "path": one.path,
                "track": one.track,
                "cues": one.cues,
                "note": format!("Text items on track {}, one per cue; subtitles_export writes them (with any captions) as .srt or .vtt.", one.track),
            })
        });
        answer["subtitles"] = subtitles.collect();
    }
    if !arrived.luts.is_empty() {
        let luts = arrived.luts.iter();
        let luts = luts.map(|lut| json!({ "id": lut.id, "name": lut.name }));
        answer["luts"] = luts.collect();
        answer["lutNote"] = LUTS.into();
    }
    if let Some(timeline) = &arrived.timeline {
        answer["timeline"] = json!(timeline);
        answer["timelineNote"] = TIMELINE.into();
    }
    let of_import = arrived.skipped.iter().map(|one| Skipped {
        media: media_at(project, place, &one.path),
        ..Skipped::new(&one.path, &one.reason)
    });
    skipped.extend(of_import);
    add_skipped(&mut answer, &skipped);
    answer["failed"] = json!(arrived.failed);
    if !copied.is_empty() {
        answer["copied"] = copied.into();
        answer["copiedNote"] = COPIED.into();
    }
    if !arrived.media.is_empty() {
        answer["note"] = FRAMES.into();
    }
    if !changes.is_empty() {
        answer["userChanges"] = changes.into();
        answer["userNote"] = CHANGED.into();
    }
    answer
}

/// The media that has this file.
fn media_at(project: &Arc<Project>, place: &Place, path: &str) -> Option<String> {
    let folder = Path::new(&place.project);
    let real = |path: &Path| place.real(&path.to_string_lossy());
    let file = real(&folder.join(path));
    let mut media = project.media.iter().rev();
    let same = media.find(|media| real(&folder.join(&media.path)) == file);
    same.map(|media| media.id.clone())
}

fn rounded(value: f64, digits: u8) -> Value {
    number(to_fixed(value, digits).parse().unwrap_or_default())
}

/// A media with what is known of its file, in frames of the project.
pub(super) fn facts_of(media: &Media, fps: f64) -> Value {
    let mut facts = json!({
        "id": media.id,
        "kind": media.kind.to_value(),
        "name": media.name,
        "path": media.path,
    });
    let probe = media.probe.as_ref();
    let filled = |value: Option<f64>| value.filter(|value| *value != 0.0);
    if let Some(frames) = filled(probe.and_then(|probe| probe.frames)) {
        facts["frames"] = number(frames);
        facts["seconds"] = rounded(frames / fps, 2);
    }
    if let Some(rate) = filled(probe.and_then(|probe| probe.fps)) {
        facts["fps"] = rounded(rate, 3);
    }
    if let Some(width) = filled(probe.and_then(|probe| probe.width)) {
        facts["width"] = number(width);
        let height = probe.and_then(|probe| probe.height);
        facts["height"] = height.map_or(Value::Null, number);
    }
    let has_audio = probe.and_then(|probe| probe.has_audio);
    facts["hasAudio"] = has_audio.unwrap_or_default().into();
    if let Some(hdr) = hdr(&media.to_value()) {
        facts["hdr"] = hdr.into();
    }
    facts
}
