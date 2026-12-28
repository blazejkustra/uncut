//! Imported files that were dropped on the timeline.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_core::inside::{Opened, in_film, inner_film, still_there};
use uncut_core::plan::{
    Desk, IMAGE_SECONDS, PlaceAt, Plan, inserted_clips, only_sound_note, place_media,
    with_sound_pairs,
};
use uncut_model::{Id, Media, MediaKind, Op, Project};
use uncut_protocol::DropPlace;

const ONLY_IN_MEDIA: &str = "The files are in the media.";
const SEQUENCE_GONE: &str = "The sequence isn't in the project any more.";

/// What puts dropped files on the timeline.
pub(super) struct Dropped {
    pub ops: Vec<Op>,
    /// The clips that may want a sound of their own.
    pub clips: Vec<Id>,
    pub summary: String,
    /// The later clips of the main track move without what stands over them.
    leaves_overlays: bool,
    only_sound: Option<String>,
    /// The opened sequences, the outermost first. They go to the innermost one.
    inside: Vec<Opened>,
}

/// The edit that brings the files in, and what to say about it.
pub(super) struct Placed {
    pub ops: Vec<Op>,
    pub note: Option<String>,
}

impl Dropped {
    /// `brought` bring the media in, `project` has the canvas they set. Files that can't be placed
    /// after all are only brought in, with the reason.
    pub fn after(&self, project: &Arc<Project>, brought: Vec<Op>) -> Placed {
        let placed = match self.inside.is_empty() {
            true => self.placed(project, brought.clone()),
            false => self.placed_inside(project, &brought),
        };
        placed.unwrap_or_else(|reason| Placed {
            ops: brought,
            note: Some(format!("{reason} {ONLY_IN_MEDIA}")),
        })
    }

    fn placed_inside(&self, film: &Arc<Project>, brought: &[Op]) -> Result<Placed, String> {
        let film = Desk::new(Arc::clone(film)).draft(brought)?;
        let own = opened(&film, &self.inside).ok_or(SEQUENCE_GONE)?;
        let Placed { ops, note } = self.placed(&own, Vec::new())?;
        let after = Desk::new(own).draft(&ops)?;
        let ops = in_film(&film, &self.inside, &ops, &after)?;
        let around = self.followed(&film, ops)?;
        Ok(Placed {
            ops: [brought, &around.ops].concat(),
            note: joined(note.into_iter().chain(around.note)),
        })
    }

    fn placed(&self, project: &Arc<Project>, mut ops: Vec<Op>) -> Result<Placed, String> {
        ops.extend(self.ops.iter().cloned());
        let ops = with_sound_pairs(project, ops, &self.clips);
        let followed = self.followed(project, ops)?;
        Ok(Placed {
            ops: followed.ops,
            note: joined(self.only_sound.clone().into_iter().chain(followed.note)),
        })
    }

    /// What stands over later clips moves along with them, unless it is to stay. Refused when a
    /// locked sound would lose its picture.
    fn followed(&self, project: &Arc<Project>, ops: Vec<Op>) -> Result<Placed, String> {
        let desk = Desk::new(Arc::clone(project));
        desk.check_locked_mates(&ops)?;
        if self.leaves_overlays {
            return Ok(Placed { ops, note: None });
        }
        let summary = String::new();
        let followed = desk.following(Plan { ops, summary });
        Ok(Placed {
            ops: followed.plan.ops,
            note: followed.left.sentence(),
        })
    }
}

fn joined(notes: impl Iterator<Item = String>) -> Option<String> {
    let notes: Vec<_> = notes.collect();
    (!notes.is_empty()).then(|| notes.join(" "))
}

/// The timeline of the innermost sequence. None when one of them is gone.
fn opened(film: &Project, inside: &[Opened]) -> Option<Arc<Project>> {
    let innermost = film.sequence(&inside.last()?.sequence)?;
    let are_there = still_there(film, inside) == inside.len();
    are_there.then(|| Arc::new(inner_film(film, innermost)))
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
    let inside = place.inside.iter().map(|it| Opened {
        item: it.item.clone(),
        sequence: it.sequence.clone(),
    });
    let inside: Vec<_> = inside.collect();
    let project = &match inside.is_empty() {
        true => Arc::clone(project),
        false => opened(project, &inside)?,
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
        inside,
    })
}
