//! Imported files that were dropped on the timeline.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_core::plan::{
    Desk, IMAGE_SECONDS, PlaceAt, Plan, inserted_clips, only_sound_note, place_media,
    with_sound_pairs,
};
use uncut_model::{Id, Media, MediaKind, Op, Project};
use uncut_protocol::DropPlace;

/// What puts dropped files on the timeline.
pub(super) struct Dropped {
    pub ops: Vec<Op>,
    /// The clips that may want a sound of their own.
    pub clips: Vec<Id>,
    pub summary: String,
    /// The later clips of the main track move without what stands over them.
    leaves_overlays: bool,
    only_sound: Option<String>,
}

/// The edit that brings the files in, and what to say about it.
pub(super) struct Placed {
    pub ops: Vec<Op>,
    pub note: Option<String>,
}

impl Dropped {
    /// `ops` bring the media in, `project` has the canvas they set.
    pub fn after(&self, project: &Arc<Project>, mut ops: Vec<Op>) -> Placed {
        ops.extend(self.ops.iter().cloned());
        let ops = with_sound_pairs(project, ops, &self.clips);
        let only_sound = self.only_sound.clone();
        if self.leaves_overlays {
            return Placed {
                ops,
                note: only_sound,
            };
        }
        let plan = Plan {
            ops,
            summary: String::new(),
        };
        let followed = Desk::new(Arc::clone(project)).following(plan);
        let notes = only_sound.into_iter().chain(followed.left.sentence());
        let notes: Vec<_> = notes.collect();
        Placed {
            ops: followed.plan.ops,
            note: (!notes.is_empty()).then(|| notes.join(" ")),
        }
    }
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
        leaves_overlays: place.leaves_overlays == Some(true),
        only_sound: only_sound_note(&media, &ops),
        ops,
        summary,
    })
}
