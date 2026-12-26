//! Imported files that were dropped on the timeline.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_core::plan::{IMAGE_SECONDS, PlaceAt, inserted_clips, place_media};
use uncut_model::{Id, Media, MediaKind, Op, Project};
use uncut_protocol::DropPlace;

/// What puts dropped files on the timeline.
pub(super) struct Dropped {
    pub ops: Vec<Op>,
    /// The clips that may want a sound of their own.
    pub clips: Vec<Id>,
    pub summary: String,
}

/// Nothing when no file has a length, or when the track is locked: they are imported all the same.
pub(super) fn dropped(
    project: &Arc<Project>,
    media: &[&Media],
    place: &DropPlace,
    taken: &mut HashSet<Id>,
) -> Option<Dropped> {
    let has_length = |media: &&&Media| {
        let probe = media.probe.as_ref();
        let frames = probe.and_then(|probe| probe.frames);
        media.kind == MediaKind::Image || frames.is_some_and(|frames| frames != 0.0)
    };
    let media: Vec<&Media> = media.iter().filter(has_length).copied().collect();
    let summary = match media.as_slice() {
        [] => return None,
        [only] => format!("Add {} to the timeline", only.name),
        several => format!("Add {} files to the timeline", several.len()),
    };
    let at = PlaceAt {
        track: place.track.as_deref(),
        image_seconds: IMAGE_SECONDS,
        ..PlaceAt::frame(place.frame)
    };
    let ops = place_media(project, &media, at, taken).ok()?.ops;
    Some(Dropped {
        clips: inserted_clips(&ops),
        ops,
        summary,
    })
}
