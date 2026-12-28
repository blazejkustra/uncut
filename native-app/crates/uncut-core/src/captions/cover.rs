//! Captions over the whole film grow and shrink with it, until someone trims them.

use std::sync::Arc;

use uncut_model::timeline::{main_end, project_duration};
use uncut_model::{Frame, Item, ItemType, Keyframe, Project, Track};

use crate::plan::box_keys::set_keys;
use crate::plan::fields::Fields;

/// Where captions of the main track, or of any track, end at the latest.
pub(super) fn film_end(project: &Project, any_track: bool) -> Frame {
    let end = if any_track {
        project_duration(&project.tracks)
    } else {
        main_end(project)
    };
    end.max(1.0)
}

/// Whether the block reaches both ends of the film.
pub(super) fn reaches_ends(project: &Project, item: &Item) -> bool {
    let start = item.start.unwrap_or(0.0);
    let end = film_end(project, item.any_track == Some(true));
    start <= 0.0 && start + item.duration >= end
}

/// Whether captions that grow with the film still reach both ends of it.
pub(super) fn covers_film(project: &Project, item: &Item) -> bool {
    is_covering(item) && reaches_ends(project, item)
}

fn is_covering(item: &Item) -> bool {
    item.item_type == ItemType::Captions && item.covers_main == Some(true)
}

/// Captions from the start of the film on, whose keys stay at the frames of the film they were at.
/// `halves` are the parts they were split into, in the order of time.
pub(super) fn from_the_start(set: Fields, halves: &[&Item]) -> Fields {
    let mut keys: Vec<Keyframe> = Vec::new();
    for half in halves {
        let start = half.start.unwrap_or(0.0);
        let moved = half.keys.iter().flatten().map(|key| Keyframe {
            frame: key.frame + start,
            ..key.clone()
        });
        let moved: Vec<_> = moved.collect();
        keys.retain(|known| moved.iter().all(|key| key.frame != known.frame));
        keys.extend(moved);
    }
    keys.sort_by(|one, other| one.frame.total_cmp(&other.frame));
    let is_same = keys == halves[0].keys.as_deref().unwrap_or_default();
    set.number("start", 0.0)
        .when(!is_same, |set| set_keys(set, &keys))
}

/// The project after an edit, with captions that still cover the film as long as it is now. Those
/// the edit made shorter than the film cover it no more.
pub(crate) fn with_covering_captions(before: &Project, after: Project) -> Project {
    let mut changes = Vec::new();
    for (lane, track) in after.tracks.iter().enumerate() {
        for (index, item) in track.items.iter().enumerate() {
            let is_locked = track.locked == Some(true) || item.locked == Some(true);
            if is_covering(item) && !is_locked {
                changes.extend(covering(before, &after, track, item).map(|it| (lane, index, it)));
            }
        }
    }
    let mut after = after;
    for (lane, index, item) in changes {
        Arc::make_mut(&mut after.tracks[lane]).items[index] = Arc::new(item);
    }
    after
}

/// The captions as they should be, when they aren't.
fn covering(before: &Project, after: &Project, track: &Track, item: &Item) -> Option<Item> {
    let mut items = before.tracks.iter().flat_map(|track| &track.items);
    let untouched = items
        .find(|old| old.id == item.id && old.start == item.start && old.duration == item.duration);
    let Some(old) = untouched else {
        return (!reaches_ends(after, item)).then(|| Item {
            covers_main: None,
            ..item.clone()
        });
    };
    let any_track = item.any_track == Some(true);
    let end = film_end(after, any_track);
    if !covers_film(before, old) || end == film_end(before, any_track) {
        return None;
    }
    let others = track.items.iter().filter(|other| other.id != item.id);
    let next = others.filter_map(|other| other.start);
    let room = next.fold(f64::INFINITY, f64::min);
    let duration = end.min(room);
    (duration != item.duration).then(|| Item {
        duration,
        ..item.clone()
    })
}
