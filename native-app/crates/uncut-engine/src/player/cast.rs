//! Which clips need a lane at a moment: those on screen and those that come soon.

use uncut_core::clip_box::Rect;
use uncut_core::source::{ReversedRange, reversed_range};
use uncut_core::{Playing, Timeline, Visual};
use uncut_model::{Id, Item, Media, Track};

use super::transport::Moment;
use crate::plan::footage_of;

/// How long before it shows a clip gets its lane, in seconds.
const LOOKAHEAD: f64 = 2.5;
/// A clip that shows so soon counts as shown, so that its lane is full at the cut.
const ALMOST: f64 = 0.3;
const MOST_LANES: usize = 16;

/// A clip that shows footage.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub item: Id,
    pub media: Id,
    /// It plays the backwards copy of this part of its media.
    pub reversed: Option<ReversedRange>,
    /// The moment of the file it shows now, or first.
    pub seconds: f64,
    /// The size of its picture on the canvas, turned as it shows.
    pub drawn: (f64, f64),
    pub is_on_screen: bool,
}

/// Those on screen first, then the others in the order they come.
pub fn cast(timeline: &Timeline, moment: &Moment, looks_ahead: bool) -> Vec<Part> {
    let mut parts = on_screen(timeline, moment.shown);
    if looks_ahead {
        let rate = if moment.rate == 0.0 { 1.0 } else { moment.rate };
        for (part, wait) in coming(timeline, moment.frame, rate) {
            if parts.iter().all(|known| known.item != part.item) {
                let is_on_screen = wait <= ALMOST;
                parts.push(Part {
                    is_on_screen,
                    ..part
                });
            }
        }
    }
    parts.truncate(MOST_LANES);
    parts
}

pub fn on_screen(timeline: &Timeline, frame: f64) -> Vec<Part> {
    let visuals = timeline.visuals_at(frame);
    let parts = visuals
        .iter()
        .filter_map(|visual| part_of(timeline, visual));
    parts.collect()
}

/// The clips that show soon, each with the seconds until then.
fn coming(timeline: &Timeline, frame: f64, rate: f64) -> Vec<(Part, f64)> {
    let per_second = timeline.project().canvas.fps * rate;
    let reach = LOOKAHEAD * per_second;
    let range = frame.min(frame + reach)..frame.max(frame + reach);
    let mut coming = Vec::new();
    for playing in timeline.items_in(range) {
        let Some(first) = first_frame(&playing, frame, rate) else {
            continue;
        };
        if footage_of(&playing.item, timeline.project()).is_none() {
            continue;
        }
        let visuals = timeline.visuals_at(first);
        let visual = visuals
            .iter()
            .find(|visual| visual.item.id == playing.item.id);
        if let Some(part) = visual.and_then(|visual| part_of(timeline, visual)) {
            coming.push((part, (first - frame) / per_second));
        }
    }
    coming.sort_by(|one, other| one.1.total_cmp(&other.1));
    coming
}

/// The frame a clip shows first when it comes, or `None` when it is there already or has passed.
fn first_frame(playing: &Playing, frame: f64, rate: f64) -> Option<f64> {
    /// The end of a clip isn't part of it.
    const JUST_BEFORE: f64 = 0.01;
    if rate > 0.0 {
        Some(playing.frames.start).filter(|start| *start > frame)
    } else {
        Some(playing.frames.end - JUST_BEFORE).filter(|end| *end < frame)
    }
}

fn part_of(timeline: &Timeline, visual: &Visual) -> Option<Part> {
    let project = timeline.project();
    let media: &Media = footage_of(&visual.item, project)?;
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: project.canvas.width,
        h: project.canvas.height,
    };
    let place = visual.clip_box.map_or(whole, |clip_box| clip_box.content);
    Some(Part {
        item: visual.item.id.clone(),
        media: media.id.clone(),
        reversed: reversed_part(timeline, &visual.track, &visual.item),
        seconds: visual.source,
        drawn: (place.w, place.h),
        is_on_screen: true,
    })
}

fn reversed_part(timeline: &Timeline, track: &Track, item: &Item) -> Option<ReversedRange> {
    if item.reverse != Some(true) {
        return None;
    }
    let index = track.items.iter().position(|other| other.id == item.id)?;
    reversed_range(timeline.project(), track, index)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};
    use uncut_model::{JsonField, Project};

    use super::*;

    fn timeline() -> Timeline {
        let clip = |id: &str, from: u32| json!({ "id": id, "type": "clip", "media": "film", "in": from, "duration": 30 });
        let clips: Vec<Value> = (0..6)
            .map(|k| clip(&format!("clip-{k}"), k * 100))
            .collect();
        let project = json!({
            "format": "uncut/0", "name": "Cuts",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{
                "id": "film", "kind": "video", "name": "Film", "path": "film.mp4",
                "probe": { "frames": 900, "width": 1920, "height": 1080 },
            }],
            "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": clips }],
        });
        Timeline::new(&Arc::new(Project::from_value(project).expect("a project")))
    }

    fn at(frame: f64, rate: f64) -> Moment {
        Moment {
            frame,
            shown: frame,
            rate,
            is_waiting: false,
            is_moving: rate != 0.0,
            is_dragged: false,
            jumps: 0,
            program: 0,
        }
    }

    fn names(parts: &[Part]) -> Vec<(&str, bool)> {
        parts
            .iter()
            .map(|part| (part.item.trim_start_matches("clip-"), part.is_on_screen))
            .collect()
    }

    #[test]
    fn clips_get_their_lane_ahead_of_the_cut_on_either_way() {
        let timeline = timeline();
        let forward = cast(&timeline, &at(35.0, 1.0), true);
        assert_eq!(names(&forward), [("1", true), ("2", false), ("3", false)]);
        assert_eq!(forward[1].seconds, 200.0 / 30.0);
        let soon = cast(&timeline, &at(55.0, 1.0), true);
        assert_eq!(names(&soon)[..2], [("1", true), ("2", true)]);
        let backward = cast(&timeline, &at(125.0, -1.0), true);
        assert_eq!(
            names(&backward),
            [("4", true), ("3", true), ("2", false), ("1", false)]
        );
        assert!((backward[1].seconds - 329.99 / 30.0).abs() < 1e-6);
        let still = cast(&timeline, &at(35.0, 0.0), false);
        assert_eq!(names(&still), [("1", true)]);
    }

    #[test]
    fn a_fast_shuttle_looks_further_and_never_beyond_the_most_lanes() {
        let timeline = timeline();
        assert_eq!(cast(&timeline, &at(0.0, 8.0), true).len(), 6);
    }
}
