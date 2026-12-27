//! Files that Uncut made in the project's folder, on their way into its media.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::trouble;
use uncut_core::plan::{Take, TakeKind, place_take};
use uncut_media::probe::{Probe, check_path, describe_failure, probe_file, project_probe};
use uncut_media::tools::Tools;
use uncut_media::{MediaKind, Poster, make_poster};
use uncut_model::{Frame, JsonField, Media, MediaSource, Project};

use super::canvas;
use super::names::{all_ids, media_id};
use crate::service::{OpeningId, ProjectThread};

pub(crate) type Naming = Box<dyn FnOnce(&HashSet<String>) -> String + Send>;

pub(crate) struct Adoption {
    pub opening: OpeningId,
    pub path: PathBuf,
    /// Gets the names of the project's media.
    pub name: Naming,
    /// With the module that made it.
    pub source: Value,
    /// Where on the timeline it goes in the same edit.
    pub at: Option<(Frame, TakeKind)>,
    /// The turn of an agent that asked. The edit is a part of it.
    pub turn: Option<String>,
}

pub(crate) struct Adopted {
    pub media: Media,
    pub is_placed: bool,
    /// The revision and the project after it.
    pub edit: Option<(i64, Arc<Project>)>,
    folder: PathBuf,
    probe: Probe,
}

#[derive(Debug)]
pub(crate) enum NotAdopted {
    /// Nothing can be done with the file.
    Unusable(String),
    /// The project can't take it. The file is good.
    Refused(String),
}

impl Adoption {
    /// Looks at the file and adds it, in one edit of the project it was made for.
    pub fn add(self, tools: &Tools, project: &ProjectThread) -> Result<Adopted, NotAdopted> {
        let folder = self.opening.folder.clone();
        check_path(&self.path).map_err(|problem| NotAdopted::Unusable(problem.into()))?;
        let probe = probe_file(tools, &self.path)
            .map_err(|error| NotAdopted::Unusable(describe_failure(&error).to_string()))?;
        let stored = stored_path(&self.path, &folder).map_err(NotAdopted::Unusable)?;
        let source = MediaSource::from_value(self.source)
            .map_err(|error| NotAdopted::Refused(error.to_string()))?;
        let Self {
            opening,
            name,
            at,
            turn,
            ..
        } = self;
        let added = project.ask_and_wait(move |desk| {
            let mut added: Option<Adopted> = None;
            let mut has_matched = false;
            let edit = desk.edit_in(&opening, turn.as_deref(), |project, folder| {
                let names = project.media.iter().map(|media| media.name.clone());
                let mut taken = all_ids(project);
                let name = name(&names.collect());
                let canvas = matched(project, folder, &probe);
                let fps = canvas
                    .as_ref()
                    .map_or(project.canvas.fps, |canvas| canvas.fps);
                let id = media_id(&name, &mut taken);
                let mut media = Media::new(id, probe.kind, name, stored);
                media.source = Some(source);
                media.probe = Some(project_probe(&probe, fps));
                let mut ops = Vec::new();
                if let Some(canvas) = canvas {
                    has_matched = true;
                    ops.push(
                        json!({ "op": "update_project", "set": { "canvas": canvas.to_value() } }),
                    );
                }
                ops.push(json!({ "op": "add_media", "media": media.to_value() }));
                let frames = media.probe.as_ref().and_then(|probe| probe.frames);
                let place = at.zip(frames.filter(|frames| *frames > 0.0));
                if let Some(((at, kind), frames)) = place {
                    let media = &media.id;
                    let take = Take {
                        media,
                        frames,
                        at,
                        kind,
                    };
                    let (placed, _) = place_take(project, take, &mut taken);
                    ops.extend(placed.iter().map(JsonField::to_value));
                }
                let what = if place.is_some() { "Record" } else { "Import" };
                let summary = format!("{what} {}", media.name);
                added = Some(Adopted {
                    media,
                    is_placed: place.is_some(),
                    edit: None,
                    folder: folder.to_path_buf(),
                    probe,
                });
                (ops, summary)
            })?;
            if has_matched {
                let _ = fs::remove_file(canvas::marker(&opening.folder));
            }
            if let Some(added) = &mut added {
                added.edit = edit;
            }
            Ok(added)
        });
        let added = added.unwrap_or_else(|| Err(crate::refusals::stopped()));
        let added = added.map_err(|refusal| NotAdopted::Refused(refusal.message))?;
        added.ok_or_else(|| NotAdopted::Refused("nothing was added".into()))
    }
}

impl Adopted {
    /// In frames of the project, with its rate.
    pub fn length(&self) -> (Frame, f64) {
        let frames = self.media.probe.as_ref().and_then(|probe| probe.frames);
        let project = self.edit.as_ref().map(|(_, project)| project.canvas.fps);
        (frames.unwrap_or_default(), project.unwrap_or(30.0))
    }

    pub fn make_poster(&self, tools: &Tools) {
        make_poster_of(tools, &self.folder, &self.media, &self.probe);
    }
}

pub(super) fn make_poster_of(tools: &Tools, project: &Path, media: &Media, probe: &Probe) {
    if media.kind == MediaKind::Audio {
        return;
    }
    let made = make_poster(
        tools,
        &Poster {
            project,
            media_id: &media.id,
            path: &project.join(&media.path),
            kind: media.kind,
            seconds: probe.duration_seconds,
        },
    );
    if let Err(error) = made {
        tracing::warn!("no poster for {}: {error}", media.id);
    }
}

pub(super) fn matched(
    project: &Arc<Project>,
    folder: &Path,
    probe: &Probe,
) -> Option<uncut_model::Canvas> {
    let is_pending = canvas::marker(folder).exists();
    is_pending
        .then(|| canvas::matched(project, [probe]))
        .flatten()
}

/// Relative to the project, so that the file moves along with it.
pub(crate) fn stored_path(path: &Path, folder: &Path) -> Result<String, String> {
    let real = |path: &Path| path.canonicalize().map_err(|error| trouble::reason(&error));
    let (path, folder) = (real(path)?, real(folder)?);
    let inside = path.strip_prefix(&folder);
    let inside = inside.map_err(|_| "it isn't in the project's folder".to_string())?;
    Ok(inside.display().to_string())
}
