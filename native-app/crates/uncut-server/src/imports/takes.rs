//! The files of one recording, which lie in the project already, on their way into its media and
//! onto its timeline, in one edit.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use uncut_compat::trouble;
use uncut_core::plan::{CameraPlace, PartKind, PlacedParts, TakePart, place_parts};
use uncut_media::probe::{Probe, check_path, describe_failure, probe_file, project_probe};
use uncut_media::tools::Tools;
use uncut_model::{Frame, JsonField, Media, MediaSource, Project};
use uncut_protocol::{CAPTURE_FOLDER, MultiLayout, PlacedPart, SavedMulti, SavedPart, TakeKind};

use super::adopt::{make_poster_of, matched, stored_path};
use super::canvas;
use super::names::{all_ids, media_id};
use crate::service::{OpeningId, ProjectThread};

pub(crate) struct TakeFile {
    pub path: PathBuf,
    pub kind: TakeKind,
    pub device: Option<String>,
    pub offset_ms: f64,
}

pub(crate) struct NewTake {
    pub opening: OpeningId,
    pub files: Vec<TakeFile>,
    pub name: Option<String>,
    /// Where on the timeline it goes.
    pub at: Option<Frame>,
    pub layout: MultiLayout,
    /// The turn of an agent that asked. The edit is a part of it.
    pub turn: Option<String>,
}

/// A take that is in the project now.
pub(crate) struct AddedTake {
    pub saved: SavedMulti,
    /// Of the edit.
    pub revision: Option<i64>,
}

struct Part {
    file: TakeFile,
    stored: String,
    probe: Probe,
}

impl NewTake {
    /// What can't be played is left out with a sentence. The files stay where they are when nothing
    /// comes of it.
    pub fn add(self, tools: &Tools, project: &ProjectThread) -> Result<AddedTake, String> {
        let real = |path: &Path| {
            path.canonicalize()
                .map_err(|error| trouble::sentence(&error))
        };
        let project_folder = real(&self.opening.folder)?;
        let captures = project_folder.join(CAPTURE_FOLDER);
        let mut left_out = Vec::new();
        let mut parts = Vec::new();
        for file in self.files {
            let path = real(&file.path).map_err(|_| "The recording's file isn't there.")?;
            if !path.starts_with(&captures) {
                return Err(format!(
                    "The recording isn't in the project's {CAPTURE_FOLDER} folder."
                ));
            }
            match part_of(tools, file, &project_folder) {
                Ok(part) => parts.push(part),
                Err(problem) => left_out.push(problem),
            }
        }
        if parts.is_empty() {
            return Err(left_out.join(" "));
        }
        let take = take_name(&parts, self.name.as_deref());
        let (opening, at, place) = (self.opening, self.at, place_of(self.layout));
        let added = project.ask_and_wait(move |desk| {
            let mut added = None;
            let mut has_matched = false;
            let edit = desk.edit_in(&opening, self.turn.as_deref(), |project, folder| {
                let has_it = |part: &Part| project.media.iter().any(|it| it.path == part.stored);
                if parts.iter().any(has_it) {
                    return (Vec::new(), String::new());
                }
                let canvas = parts
                    .iter()
                    .find_map(|part| matched(project, folder, &part.probe));
                has_matched = canvas.is_some();
                let added = added.insert(plan(project, canvas, &parts, &take, at.zip(Some(place))));
                (
                    std::mem::take(&mut added.ops),
                    format!("Record {}", take.name),
                )
            })?;
            if has_matched {
                let _ = fs::remove_file(canvas::marker(&opening.folder));
            }
            let revision = edit.map(|(revision, _)| revision);
            Ok(added.map(|added| (added, parts, take, revision)))
        });
        let added = added.unwrap_or_else(|| Err(crate::refusals::stopped()));
        let (added, parts, take, revision) = added
            .map_err(|refusal| refusal.message)?
            .ok_or("That recording is in the project's media already.")?;
        if let Some(part) = parts.first() {
            crate::capture::forget(&project_folder, &part.stored);
        }
        for (media, part) in added.media.iter().zip(&parts) {
            make_poster_of(tools, &project_folder, media, &part.probe);
        }
        Ok(AddedTake {
            saved: saved(added, &parts, take, left_out),
            revision,
        })
    }
}

struct Take {
    name: String,
    /// In the project.
    folder: String,
    is_single: bool,
}

struct Added {
    ops: Vec<serde_json::Value>,
    media: Vec<Media>,
    placed: PlacedParts,
    fps: f64,
}

fn part_of(tools: &Tools, file: TakeFile, project: &Path) -> Result<Part, String> {
    let what = sentence_name(file.kind);
    let nothing = |why: &str| format!("{what} recorded nothing that can be played: {why}.");
    check_path(&file.path).map_err(nothing)?;
    let probe = probe_file(tools, &file.path);
    let probe = probe.map_err(|error| nothing(&describe_failure(&error).to_string()))?;
    let stored = stored_path(&file.path, project)?;
    Ok(Part {
        file,
        stored,
        probe,
    })
}

fn take_name(parts: &[Part], wanted: Option<&str>) -> Take {
    let stored = Path::new(&parts[0].stored);
    let folder = stored.parent().unwrap_or(stored);
    let is_single = folder == Path::new(CAPTURE_FOLDER);
    let named_by = if is_single {
        stored.file_stem()
    } else {
        folder.file_name()
    };
    let of_file = named_by.unwrap_or_default().to_string_lossy().into_owned();
    let wanted = wanted.map(str::trim).filter(|name| !name.is_empty());
    Take {
        name: wanted.map_or(of_file, str::to_owned),
        folder: folder.display().to_string(),
        is_single,
    }
}

fn plan(
    project: &Arc<Project>,
    canvas: Option<uncut_model::Canvas>,
    parts: &[Part],
    take: &Take,
    at: Option<(Frame, CameraPlace)>,
) -> Added {
    let mut project = Project::clone(project);
    let mut ops = Vec::new();
    if let Some(canvas) = canvas {
        ops.push(json!({ "op": "update_project", "set": { "canvas": canvas.to_value() } }));
        project.canvas = canvas;
    }
    let fps = project.canvas.fps;
    let mut taken = all_ids(&project);
    let media: Vec<_> = parts
        .iter()
        .map(|part| media_of(part, take, fps, &mut taken))
        .collect();
    ops.extend(
        media
            .iter()
            .map(|media| json!({ "op": "add_media", "media": media.to_value() })),
    );
    let placed = at.map(|(at, place)| {
        let parts = media.iter().zip(parts).map(|(media, part)| TakePart {
            media: media.id.clone(),
            kind: kind_of(part.file.kind),
            frames: frames_of(media),
            offset_ms: part.file.offset_ms,
        });
        place_parts(&project, &parts.collect::<Vec<_>>(), at, place, &mut taken)
    });
    let placed = placed.unwrap_or_default();
    ops.extend(placed.ops.iter().map(JsonField::to_value));
    Added {
        ops,
        media,
        placed,
        fps,
    }
}

fn media_of(part: &Part, take: &Take, fps: f64, taken: &mut HashSet<String>) -> Media {
    let name = if take.is_single {
        take.name.clone()
    } else {
        format!("{} {}", take.name, part_name(part.file.kind))
    };
    let id = media_id(&name, taken);
    let mut media = Media::new(id, part.probe.kind, name, part.stored.clone());
    let mut source = MediaSource::new(module_of(part.file.kind).to_owned());
    if let Some(device) = &part.file.device {
        source.extra.insert("device".into(), device.as_str().into());
    }
    if !take.is_single {
        source
            .extra
            .insert("take".into(), take.name.as_str().into());
    }
    media.source = Some(source);
    media.probe = Some(project_probe(&part.probe, fps));
    media
}

fn saved(added: Added, parts: &[Part], take: Take, left_out: Vec<String>) -> SavedMulti {
    let shortest = added
        .media
        .iter()
        .map(frames_of)
        .fold(f64::INFINITY, f64::min);
    let placed = added.placed.items.first().map(|item| item.duration);
    let kinds = parts.iter().map(|part| part.file.kind);
    let media = added.media.into_iter().zip(kinds);
    let items = added.placed.items.into_iter();
    SavedMulti {
        seconds: placed.unwrap_or(shortest) / added.fps,
        folder: take.folder,
        name: take.name,
        media: media
            .map(|(media, kind)| SavedPart {
                media_id: media.id,
                kind,
                name: media.name,
                file: media.path,
            })
            .collect(),
        items: items
            .map(|placed| PlacedPart {
                item_id: placed.item.item,
                track_id: placed.item.track,
                kind: take_kind_of(placed.kind),
                start: placed.item.start,
                media_from: placed.media_from,
                duration: placed.duration,
            })
            .collect(),
        group: added.placed.group,
        left_out,
    }
}

fn frames_of(media: &Media) -> Frame {
    let probe = media.probe.as_ref();
    probe.and_then(|probe| probe.frames).unwrap_or_default()
}

fn place_of(layout: MultiLayout) -> CameraPlace {
    match layout {
        MultiLayout::TopLeft => CameraPlace::TopLeft,
        MultiLayout::TopRight => CameraPlace::TopRight,
        MultiLayout::BottomLeft => CameraPlace::BottomLeft,
        MultiLayout::BottomRight => CameraPlace::BottomRight,
        MultiLayout::Beside => CameraPlace::Beside,
    }
}

fn kind_of(kind: TakeKind) -> PartKind {
    match kind {
        TakeKind::Voiceover => PartKind::Voice,
        TakeKind::Camera => PartKind::Camera,
        TakeKind::Screen => PartKind::Screen,
        TakeKind::System => PartKind::MacSound,
    }
}

fn take_kind_of(kind: PartKind) -> TakeKind {
    match kind {
        PartKind::Voice => TakeKind::Voiceover,
        PartKind::Camera => TakeKind::Camera,
        PartKind::Screen => TakeKind::Screen,
        PartKind::MacSound => TakeKind::System,
    }
}

fn module_of(kind: TakeKind) -> &'static str {
    match kind {
        TakeKind::Voiceover => "capture.microphone",
        TakeKind::Camera => "capture.camera",
        TakeKind::Screen => "capture.screen",
        TakeKind::System => "capture.system",
    }
}

fn part_name(kind: TakeKind) -> &'static str {
    match kind {
        TakeKind::Voiceover => "microphone",
        TakeKind::Camera => "camera",
        TakeKind::Screen => "screen",
        TakeKind::System => "Mac sound",
    }
}

fn sentence_name(kind: TakeKind) -> &'static str {
    match kind {
        TakeKind::Voiceover => "The microphone",
        TakeKind::Camera => "The camera",
        TakeKind::Screen => "The screen",
        TakeKind::System => "The Mac's sound",
    }
}
