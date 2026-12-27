//! What of the edit goes into the video.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use uncut_core::edit::{FrameRange, slice_project};
use uncut_core::sound::{Measured, mix_note};
use uncut_core::{DuckCurve, Timeline};
use uncut_model::{Id, Item, ItemType, Project, Track, TrackKind};

use super::ExportSettings;
use crate::graphics::ended;
use crate::{EngineError, MediaLibrary};

const EMPTY: &str = "The timeline is empty: there's nothing to export yet.";

pub(super) struct Edit {
    /// What is heard, and how long it all lasts.
    pub heard: Arc<Timeline>,
    /// Without the captions, when they stay out of the picture.
    pub seen: Arc<Timeline>,
    pub measured: Arc<Measured>,
    pub frames: f64,
}

impl Edit {
    pub fn new(
        settings: &ExportSettings,
        library: &dyn MediaLibrary,
        warnings: &mut Vec<String>,
    ) -> Result<Self, EngineError> {
        let heard = Arc::new(Timeline::new(&part_of(settings)?));
        let project = heard.project();
        let frames = heard.layout().duration;
        if project.tracks.iter().all(|track| track.items.is_empty()) {
            return Err(EngineError::Refused(EMPTY.into()));
        }
        warnings.extend(mix_note(project));
        let envelope = |media: &str| library.envelope(&media.to_owned());
        let measured = Measured::of(&heard, &envelope);
        warnings.extend(duck_notes(project, &measured.ducking));
        warnings.extend(html_graphics(project));
        let seen = if settings.burn_captions {
            Arc::clone(&heard)
        } else {
            Arc::new(Timeline::new(&Arc::new(without_captions(project))))
        };
        Ok(Self {
            measured: Arc::new(measured),
            heard,
            seen,
            frames,
        })
    }
}

fn part_of(settings: &ExportSettings) -> Result<Arc<Project>, EngineError> {
    let Some(range) = &settings.range else {
        return Ok(Arc::clone(&settings.project));
    };
    let range = FrameRange {
        from: range.start,
        to: range.end,
    };
    let part = slice_project(&settings.project, range).map_err(EngineError::Refused)?;
    Ok(Arc::new(part))
}

/// What a video of the project shows, to be drawn like the preview.
pub fn shown_in_video(project: &Project, has_captions: bool) -> Project {
    let mut shown = match has_captions {
        true => project.clone(),
        false => without_captions(project),
    };
    for track in &mut shown.tracks {
        if track.items.iter().any(|item| is_html_graphic(item)) {
            Arc::make_mut(track)
                .items
                .retain(|item| !is_html_graphic(item));
        }
    }
    shown
}

fn without_captions(project: &Project) -> Project {
    let mut project = project.clone();
    for track in &mut project.tracks {
        let is_for_subtitles = is_for_subtitles(track);
        Arc::make_mut(track)
            .items
            .retain(|item| !is_for_subtitles && item.item_type != ItemType::Captions);
    }
    project
}

fn is_for_subtitles(track: &Track) -> bool {
    let rest = track.name.strip_prefix("Subtitles");
    let ends_there = |rest: &str| {
        let next = rest.chars().next();
        next.is_none_or(|next| !next.is_ascii_alphanumeric() && next != '_')
    };
    track.kind == TrackKind::Text && rest.is_some_and(ends_there)
}

/// From the time when Uncut drew graphics as web pages.
fn is_html_graphic(item: &Item) -> bool {
    item.item_type == ItemType::Graphic && ended(item).is_some()
}

fn html_graphics(project: &Project) -> Vec<String> {
    let items = project.tracks.iter().flat_map(|track| &track.items);
    let sources = items
        .filter(|item| is_html_graphic(item))
        .filter_map(|item| item.src.as_deref());
    let names = sources.map(|source| source.rsplit('/').next().unwrap_or(source));
    let unique: BTreeSet<_> = names.collect();
    let note = |file| {
        format!(
            "{file} isn't in the video: HTML graphics are no longer supported. Ask the agent to make it again."
        )
    };
    unique.into_iter().map(note).collect()
}

fn duck_notes(project: &Project, ducking: &HashMap<Id, DuckCurve>) -> Vec<String> {
    let note = |track: &Arc<Track>| {
        let curve = ducking.get(&track.id)?;
        if curve.key_tracks.is_empty() {
            return Some(format!(
                "{} ducks under nothing that is heard (the key track is muted or soloed out).",
                track.name
            ));
        }
        let missing: Vec<_> = curve
            .missing
            .iter()
            .map(|id| name_of(project, id))
            .collect();
        (!missing.is_empty()).then(|| {
            format!(
                "{}'s ducking isn't applied: it needs the loudness of {} to be measured.",
                track.name,
                missing.join(", ")
            )
        })
    };
    project.tracks.iter().filter_map(note).collect()
}

fn name_of<'a>(project: &'a Project, media: &'a Id) -> &'a str {
    let known = project.media.iter().find(|known| known.id == *media);
    known.map_or(media, |known| &known.name)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField;

    use super::*;

    #[test]
    fn a_graphic_of_the_ended_format_is_named_once() {
        let graphic = |id: &str, source: &str, start: u32| json!({ "id": id, "type": "graphic", "src": source, "start": start, "duration": 30 });
        let project = json!({
            "format": "uncut/0",
            "name": "Old",
            "canvas": { "width": 640, "height": 360, "fps": 30 },
            "media": [],
            "tracks": [{ "id": "v", "kind": "video", "name": "Graphics", "items": [
                graphic("a", "graphics/panel.html", 0),
                graphic("b", "graphics/panel.html", 30),
                graphic("c", "graphics/chart.js", 60),
            ] }],
        });
        let project = Project::from_value(project).unwrap();
        let notes = html_graphics(&project);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].starts_with("panel.html isn't in the video"));
        let shown = shown_in_video(&project, true);
        let shown: Vec<_> = shown.tracks[0].items.iter().map(|item| &*item.id).collect();
        assert_eq!(shown, ["c"]);
    }

    #[test]
    fn a_track_for_subtitles_is_known_by_its_name() {
        let named = |name: &str, kind| {
            is_for_subtitles(&Track::new("t".into(), kind, name.into(), Vec::new()))
        };
        assert!(named("Subtitles", TrackKind::Text) && named("Subtitles 2", TrackKind::Text));
        assert!(!named("Subtitlesque", TrackKind::Text));
        assert!(!named("Subtitles", TrackKind::Video));
    }
}
