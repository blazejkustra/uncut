//! What a plugin asks of Uncut after it recorded: to bring its file in, or to put it in the place of
//! a media that is there.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use uncut_core::plan::{NewTake, Overrun, Reshoot, plan_reshoot};
use uncut_media::probe::{check_path, describe_failure, probe_file, project_probe};
use uncut_media::tools::Tools;
use uncut_model::{JsonField, MediaSource};
use uncut_protocol::{CAPTURE_FOLDER, Refusal};

use super::is_in_captures;
use crate::imports::{Adopted, Adoption, NotAdopted, stored_path};
use crate::service::{OpeningId, ProjectThread};

pub(crate) struct Recording {
    pub path: PathBuf,
    /// With the module that made it.
    pub source: Value,
    pub name: Option<String>,
}

/// What became of it.
pub(crate) struct Applied {
    /// For the agent.
    pub note: Value,
    /// Of the edit, if the project changed.
    pub revision: Option<i64>,
    pub summary: String,
    /// What it did to clips, in sentences.
    pub warnings: Vec<String>,
    /// The id of a media that is new.
    pub added: Option<String>,
}

pub(crate) enum Declared {
    Media(Recording),
    Replace {
        media: String,
        recording: Recording,
        overrun: Overrun,
    },
}

impl Declared {
    /// Nothing when the plugin asks for something that Uncut doesn't know. `module` is its own id,
    /// whatever it says.
    pub fn read(asked: &Map<String, Value>, module: &str) -> Option<Self> {
        let recording = |of: &Value| {
            let mut source = json!({ "module": module });
            for key in ["device", "flow"] {
                if let Some(value) = text(&of["source"], key) {
                    source[key] = value.into();
                }
            }
            Some(Recording {
                path: PathBuf::from(text(of, "path")?),
                source,
                name: text(of, "name").map(str::to_owned),
            })
        };
        if let Some(media) = asked.get("media") {
            return recording(media).map(Self::Media);
        }
        let replace = asked.get("replace")?;
        Some(Self::Replace {
            media: text(replace, "media")?.to_owned(),
            recording: recording(replace)?,
            overrun: if replace["overrun"] == "hold" {
                Overrun::Hold
            } else {
                Overrun::Trim
            },
        })
    }

    /// Does it in one edit of the turn, and says what an agent reads about it.
    pub fn apply(
        self,
        tools: &Tools,
        project: &ProjectThread,
        opening: OpeningId,
        turn: Option<String>,
    ) -> Result<Applied, String> {
        match self {
            Self::Media(recording) => {
                let added = recording.bring(tools, project, opening, turn)?;
                Ok(Applied {
                    note: imported_note(&added),
                    revision: added.edit.as_ref().map(|(revision, _)| *revision),
                    summary: format!("Imported {}", added.media.name),
                    warnings: Vec::new(),
                    added: Some(added.media.id),
                })
            }
            Self::Replace {
                media,
                recording,
                overrun,
            } => recording.replace(tools, project, &opening, &media, overrun, turn.as_deref()),
        }
    }
}

impl Recording {
    pub fn bring(
        self,
        tools: &Tools,
        project: &ProjectThread,
        opening: OpeningId,
        turn: Option<String>,
    ) -> Result<Adopted, String> {
        self.check(&opening.folder)?;
        let file = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let name = self.name.clone().unwrap_or_else(|| file.into_owned());
        let adoption = Adoption {
            opening,
            path: self.path,
            name: Box::new(move |_| name),
            source: self.source,
            at: None,
            turn,
        };
        let added = adoption
            .add(tools, project)
            .map_err(|problem| match problem {
                NotAdopted::Unusable(why) | NotAdopted::Refused(why) => {
                    format!("The recording wasn't added: {why}")
                }
            })?;
        added.make_poster(tools);
        Ok(added)
    }

    fn replace(
        self,
        tools: &Tools,
        project: &ProjectThread,
        opening: &OpeningId,
        media: &str,
        overrun: Overrun,
        turn: Option<&str>,
    ) -> Result<Applied, String> {
        self.check(&opening.folder)?;
        let wrong = |why: &str| format!("The new take wasn't put in: {why}");
        check_path(&self.path).map_err(wrong)?;
        let probe = probe_file(tools, &self.path);
        let probe = probe.map_err(|error| wrong(&describe_failure(&error).to_string()))?;
        let path = stored_path(&self.path, &opening.folder).map_err(|why| wrong(&why))?;
        let source = MediaSource::from_value(self.source);
        let source = source.map_err(|error| wrong(&error.to_string()))?;
        let (opening, media) = (opening.clone(), media.to_owned());
        let turn = turn.map(str::to_owned);
        let edited = project.ask_and_wait(move |desk| {
            let mut planned: Result<Reshoot, String> = Err("The project didn't change.".to_owned());
            let mut again = String::new();
            let edit = desk.edit_in(&opening, turn.as_deref(), |project, _| {
                let take = NewTake {
                    path: path.clone(),
                    probe: project_probe(&probe, project.canvas.fps),
                    name: None,
                    source: Some(source),
                };
                let name = project.media.iter().find(|known| known.id == media);
                let name = name.map_or(media.as_str(), |known| known.name.as_str());
                let summary = format!("Record {name} again");
                again.clone_from(&summary);
                planned = plan_reshoot(project, &media, &take, overrun);
                let ops = planned
                    .as_ref()
                    .map(|plan| plan.ops.iter().map(JsonField::to_value));
                (ops.map(Iterator::collect).unwrap_or_default(), summary)
            })?;
            Ok(planned.map(|plan| (plan.warnings, edit, media, path, again)))
        });
        let edited: Result<_, Refusal> = edited.ok_or("Uncut is closing.")?;
        let edited = edited.map_err(|refusal| wrong(&refusal.message))?;
        let (warnings, edit, media, path, summary) = edited.map_err(|why| wrong(&why))?;
        let revision = edit.map(|(revision, _)| revision);
        let note = json!({
            "replaced": { "id": media, "path": path },
            "revision": revision,
            "warnings": warnings,
            "note": "The new take is swapped in everywhere the media is used, as one edit of this turn.",
        });
        Ok(Applied {
            note,
            revision,
            summary,
            warnings,
            added: None,
        })
    }

    fn check(&self, project: &Path) -> Result<(), String> {
        if is_in_captures(project, &self.path) {
            return Ok(());
        }
        Err(format!(
            "The recording wasn't added: its file isn't in the project's {CAPTURE_FOLDER} folder."
        ))
    }
}

fn imported_note(added: &Adopted) -> Value {
    let (frames, fps) = added.length();
    let probe = added.media.probe.as_ref();
    json!({
        "imported": [{
            "id": added.media.id,
            "name": added.media.name,
            "path": added.media.path,
            "frames": frames,
            "seconds": (frames / fps * 100.0).round() / 100.0,
            "width": probe.and_then(|probe| probe.width),
            "height": probe.and_then(|probe| probe.height),
            "hasAudio": probe.and_then(|probe| probe.has_audio),
        }],
        "revision": added.edit.as_ref().map(|(revision, _)| revision),
        "note": "The recording is in the project as media (an edit of this turn: Undo turn removes it). Place it with timeline_edit; frames are project frames.",
    })
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    let text = value[key].as_str()?.trim();
    (!text.is_empty()).then_some(text)
}
