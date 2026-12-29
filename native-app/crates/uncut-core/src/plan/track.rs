//! A text, a sticker or an image that follows something in the clip beneath it.

use serde_json::Value;
use uncut_compat::number::round;
use uncut_compat::text::trim;
use uncut_model::{Frame, Id, Item, ItemType, JsonField, Keyframe, MediaKind, TrackKind};

use super::box_keys::set_keys;
use super::desk::{Desk, Spot};
use super::fields::Fields;
use super::reframe::{hundredths, keys_without, smooth};
use super::{GONE, Plan, Planned, item_name};
use crate::clip_box::Rect;
use crate::component::is_drawn;
use crate::keys::{KeyProperty, value_at};
use crate::text::TextPlacement;
use crate::vision::{FRAME_EPSILON, frame_at, seconds_seen};

/// The time constants of the smoothing, in seconds.
const SMOOTH_PLACE: f64 = 0.08;
const SMOOTH_SIZE: f64 = 0.4;
/// How far the keys may leave the path: a share of the canvas's longer side, and of the size.
const PLACE_TOLERANCE: f64 = 0.0015;
const SIZE_TOLERANCE: f64 = 0.01;
const SMALLEST_BOX: f64 = 4.0;
const LONGEST_NAME: usize = 24;

const PLACE_KEYS: [KeyProperty; 2] = [KeyProperty::X, KeyProperty::Y];
const ALL_KEYS: [KeyProperty; 3] = [KeyProperty::X, KeyProperty::Y, KeyProperty::Scale];

/// What somebody wants followed: a box around it on the canvas at a frame of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackAsk {
    /// What follows.
    pub item: Id,
    /// The clip it follows something in.
    pub target: Id,
    pub frame: Frame,
    pub area: Rect,
    /// Whether it grows and shrinks with the object.
    pub scales: bool,
}

/// The same in the footage: what to look for, and in which of its seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub start: f64,
    pub end: f64,
    /// 0 to 1 in the picture.
    pub area: Rect,
}

/// Where the object is on a frame of the footage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackedFrame {
    pub seconds: f64,
    /// 0 to 1 in the picture. None on the frame where it was lost, which is the last one.
    pub area: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tracked {
    pub plan: Plan,
    /// Told when the object was lost on the way.
    pub note: Option<String>,
}

impl Desk {
    /// The clips under an item that it may follow something in.
    pub fn track_targets(&self, item: &str) -> Vec<Spot<'_>> {
        let Some(over) = self.find(item) else {
            return Vec::new();
        };
        let is_under = |spot: &Spot| {
            spot.lane > over.lane
                && spot.track.kind == TrackKind::Video
                && spot.track.hidden != Some(true)
                && self.is_video_clip(spot.item)
                && spot.start < over.end()
                && over.start < spot.end()
        };
        self.spots().filter(is_under).collect()
    }

    fn is_video_clip(&self, item: &Item) -> bool {
        let media = self.media_of(item);
        item.item_type == ItemType::Clip && media.is_some_and(|it| it.kind == MediaKind::Video)
    }

    /// Whether an item can follow something: a text, a sticker or an image.
    pub fn may_follow(&self, item: &Item) -> bool {
        match item.item_type {
            ItemType::Text => true,
            ItemType::Clip => self
                .media_of(item)
                .is_some_and(|media| media.kind == MediaKind::Image),
            _ => is_drawn(item),
        }
    }

    fn check_follower(&self, item: &str) -> Result<Spot<'_>, String> {
        let spot = self.find(item).filter(|spot| self.may_follow(spot.item));
        let spot =
            spot.ok_or("Tracking moves a text, a sticker or an image: pick one of those.")?;
        if spot.is_locked() {
            return Err("That item is locked: unlock it to track.".into());
        }
        Ok(spot)
    }

    fn check_pair(&self, item: &str, target: &str) -> Result<(Spot<'_>, Spot<'_>), String> {
        let over = self.check_follower(item)?;
        let under = self.find(target);
        let under = under.filter(|under| self.is_video_clip(under.item));
        let under =
            under.ok_or("Tracking follows something in a video clip: pick one under this item.")?;
        let problem = if under.lane <= over.lane {
            "That clip isn't under this item: pick a video clip on a track below it."
        } else if under.item.reverse == Some(true) {
            "Tracking doesn't work on a clip that plays backwards: turn Play backwards off first."
        } else if under.item.loops == Some(true) {
            "Tracking doesn't work on a looped clip: turn Loop off first."
        } else if self.length_of(under.item).is_none() {
            "Uncut doesn't know this video's length yet, so it can't track in it."
        } else {
            return Ok((over, under));
        };
        Err(problem.into())
    }

    fn length_of(&self, item: &Item) -> Option<f64> {
        let frames = self.media_of(item)?.probe.as_ref()?.frames;
        frames.filter(|frames| *frames > 0.0)
    }

    /// What to look for in the footage.
    pub fn mark_of(&self, ask: &TrackAsk) -> Result<Mark, String> {
        let (over, under) = self.check_pair(&ask.item, &ask.target)?;
        let shown = f64::max(over.start, under.start)..f64::min(over.end(), under.end());
        if ask.frame.fract() != 0.0 || !shown.contains(&ask.frame) {
            return Err("Move the playhead to a frame where both the item and the clip show, then draw the box there.".into());
        }
        let local = ask.frame - under.start;
        let picture = self.picture_at(under.item, local)?;
        let area = overlap(ask.area, picture)
            .filter(|area| area.w >= SMALLEST_BOX && area.h >= SMALLEST_BOX)
            .ok_or("Draw the box around the object, on the clip's picture.")?;
        let fps = self.fps();
        let start = seconds_seen(self.project(), under.item, local);
        let last = seconds_seen(self.project(), under.item, shown.end - 1.0 - under.start);
        let length = self.length_of(under.item).unwrap_or(f64::INFINITY) / fps;
        Ok(Mark {
            start,
            end: (last + 1.0 / fps).min(length).max(start + 1.0 / fps),
            area: Rect {
                x: (area.x - picture.x) / picture.w,
                y: (area.y - picture.y) / picture.h,
                w: area.w / picture.w,
                h: area.h / picture.h,
            },
        })
    }

    fn picture_at(&self, item: &Item, local: Frame) -> Result<Rect, String> {
        let shown = self.box_at(item, local).ok_or(GONE)?;
        Ok(shown.content)
    }

    /// Keys that keep the item where it is on the object. `frames` are those of the footage from
    /// `start` on, a second of the media.
    pub fn track_item(
        &self,
        ask: &TrackAsk,
        start: f64,
        frames: &[TrackedFrame],
    ) -> Planned<Tracked> {
        let (over, under) = self.check_pair(&ask.item, &ask.target)?;
        let showing = (0..under.item.duration as usize).find(|local| {
            seconds_seen(self.project(), under.item, *local as f64) >= start - FRAME_EPSILON
        });
        let showing = showing
            .ok_or("The clip doesn't show that moment any more, so the track wasn't applied.")?;
        let first = f64::max(under.start + showing as f64, over.start);
        let end = f64::min(over.end(), under.end());
        if first >= end {
            return Err(
                "The item and the clip no longer overlap there, so the track wasn't applied."
                    .into(),
            );
        }
        let (path, lost) = self.path_of(&under, frames, first - under.start, end - under.start)?;
        let lost = lost.map(|local| moment_label(under.start + local, self.fps()));
        if let Some(lost) = lost.as_ref().filter(|_| path.len() < 2) {
            return Err(format!(
                "The tracker lost the object straight away, at {lost}. Draw a tighter box on something with clear edges."
            ));
        }
        let from = path
            .first()
            .ok_or("The tracker found nothing at that moment, so the track wasn't applied.")?;
        let local = first - over.start;
        let rest = self.rest_at(over.item, local)?;
        let along = |value: fn(&Seen) -> f64, rest: f64| -> Vec<f64> {
            path.iter()
                .map(|seen| rest + value(seen) - value(from))
                .collect()
        };
        let fps = self.fps();
        let x = settled(&along(|seen| seen.x, rest.x), fps, SMOOTH_PLACE);
        let y = settled(&along(|seen| seen.y, rest.y), fps, SMOOTH_PLACE);
        let sizes = path.iter().map(|seen| rest.size * seen.size / from.size);
        let size = ask
            .scales
            .then(|| settled(&sizes.collect::<Vec<_>>(), fps, SMOOTH_SIZE));

        let canvas = &self.project().canvas;
        let near = PLACE_TOLERANCE * f64::max(canvas.width, canvas.height);
        let mut ways = vec![(&x, near), (&y, near)];
        ways.extend(size.as_ref().map(|size| (size, SIZE_TOLERANCE)));
        let gone = if ask.scales {
            &ALL_KEYS[..]
        } else {
            &PLACE_KEYS[..]
        };
        let mut keys = keys_without(over.item.keys.as_deref(), local, gone);
        for at in needed_points(&ways) {
            let mut key = Keyframe::new(local + at as f64);
            key.x = Some(hundredths(x[at]));
            key.y = Some(hundredths(y[at]));
            key.scale = size.as_ref().map(|size| round(size[at] * 1000.0) / 1000.0);
            keys.push(key);
        }
        keys.sort_by(|one, other| one.frame.total_cmp(&other.frame));
        let mut set = set_keys(Fields::new(), &keys);
        if over.item.item_type == ItemType::Text {
            set = set.value("transform", self.text_rest(over.item, &rest));
        }
        let (item, target) = (self.short_name(over.item), self.short_name(under.item));
        Ok(Tracked {
            plan: Plan::new(
                vec![set.update(&ask.item)],
                format!("Track {item} to {target}"),
            ),
            note: lost.map(|lost| {
                format!("The object was lost at {lost}, so the item stays at its last position from there.")
            }),
        })
    }

    /// The object on the canvas at each frame of the clip, and the frame at which it was lost.
    fn path_of(
        &self,
        under: &Spot,
        frames: &[TrackedFrame],
        from: Frame,
        to: Frame,
    ) -> Result<(Vec<Seen>, Option<Frame>), String> {
        let lost = frames.iter().find(|frame| frame.area.is_none());
        let lost = lost.map(|frame| frame.seconds);
        let seen: Vec<_> = frames
            .iter()
            .map_while(|frame| Some((frame.seconds, frame.area?)))
            .collect();
        let times: Vec<_> = seen.iter().map(|(seconds, _)| *seconds).collect();
        let mut path = Vec::new();
        let mut local = from;
        while local < to && !seen.is_empty() {
            let seconds = seconds_seen(self.project(), under.item, local);
            if lost.is_some_and(|lost| seconds >= lost - FRAME_EPSILON) {
                return Ok((path, Some(local)));
            }
            let (_, area) = seen[frame_at(&times, seconds)];
            let picture = self.picture_at(under.item, local)?;
            let (w, h) = (area.w * picture.w, area.h * picture.h);
            path.push(Seen {
                x: picture.x + (area.x + area.w / 2.0) * picture.w,
                y: picture.y + (area.y + area.h / 2.0) * picture.h,
                size: (w * h).sqrt(),
            });
            local += 1.0;
        }
        Ok((path, None))
    }

    /// Where the item is without the track, and how large.
    fn rest_at(&self, item: &Item, local: Frame) -> Result<Seen, String> {
        if item.item_type != ItemType::Text {
            let shown = self.box_at(item, local).ok_or(GONE)?;
            let own = shown.own();
            return Ok(Seen {
                x: own.x,
                y: own.y,
                size: shown.scale,
            });
        }
        let place = self.text_place(item);
        let keyed = |property| value_at(item.keys.as_deref(), property, local, self.fps());
        Ok(Seen {
            x: keyed(KeyProperty::X).unwrap_or(place.x),
            y: keyed(KeyProperty::Y).unwrap_or(place.y),
            size: keyed(KeyProperty::Scale).unwrap_or(1.0),
        })
    }

    fn text_place(&self, item: &Item) -> TextPlacement {
        let project = self.project();
        TextPlacement::new(
            item.transform.as_ref(),
            item.style.as_ref(),
            &project.canvas,
            project.theme.as_ref(),
        )
    }

    /// A text loses the width of its look once it has an x of its own, and one that moves mustn't
    /// break its lines anew.
    fn text_rest(&self, item: &Item, rest: &Seen) -> Value {
        let own = item.transform.clone();
        let mut transform = own.unwrap_or(uncut_model::Transform::new());
        transform.x = Some(hundredths(rest.x));
        transform.y = Some(hundredths(rest.y));
        transform.w = self.text_place(item).w;
        transform.to_value()
    }

    fn short_name(&self, item: &Item) -> String {
        let name = item_name(self.project(), item);
        trim(&name).chars().take(LONGEST_NAME).collect()
    }

    /// Takes away the keys that a track has set. The item stays where it rests.
    pub fn untrack(&self, item: &str) -> Planned {
        let spot = self.find(item).ok_or(GONE)?;
        if spot.is_locked() {
            return Err("That item is locked: unlock it first.".into());
        }
        let mut keys = spot.item.keys.clone().unwrap_or_default();
        for key in keys.iter_mut().filter(|key| key.x.is_some()) {
            KeyProperty::Scale.clear(key);
        }
        let keys = keys_without(Some(&keys), f64::NEG_INFINITY, &PLACE_KEYS);
        let name = self.short_name(spot.item);
        Ok(Plan::new(
            vec![set_keys(Fields::new(), &keys).update(item)],
            format!("Remove the track on {name}"),
        ))
    }
}

pub fn has_position_keys(item: &Item) -> bool {
    let mut keys = item.keys.iter().flatten();
    keys.any(|key| key.x.is_some() || key.y.is_some())
}

/// The middle of the object, or the place of the item, on the canvas.
#[derive(Clone, Copy)]
struct Seen {
    x: f64,
    y: f64,
    size: f64,
}

fn overlap(one: Rect, other: Rect) -> Option<Rect> {
    let (x, y) = (one.x.max(other.x), one.y.max(other.y));
    let w = (one.x + one.w).min(other.x + other.w) - x;
    let h = (one.y + one.h).min(other.y + other.h) - y;
    (w > 0.0 && h > 0.0).then_some(Rect { x, y, w, h })
}

/// Smoothed as if the path went on at both ends as it came, so that they don't bend inwards. The
/// first value stays.
fn settled(values: &[f64], fps: f64, seconds: f64) -> Vec<f64> {
    let count = values.len();
    let pad = (count - 1).min((4.0 * seconds * fps).ceil() as usize);
    let (first, last) = (values[0], values[count - 1]);
    let before = (1..=pad).rev().map(|at| 2.0 * first - values[at]);
    let after = (1..=pad).map(|at| 2.0 * last - values[count - 1 - at]);
    let padded: Vec<_> = before.chain(values.iter().copied()).chain(after).collect();
    let smooth = &smooth(&padded, fps, seconds)[pad..pad + count];
    let shift = first - smooth[0];
    smooth.iter().map(|value| value + shift).collect()
}

/// The points between which straight lines stay within the tolerance of every way
/// (Ramer-Douglas-Peucker). Only the first one when nothing moves.
fn needed_points(ways: &[(&Vec<f64>, f64)]) -> Vec<usize> {
    let moves = |(way, tolerance): &(&Vec<f64>, f64)| {
        way.iter().any(|value| (value - way[0]).abs() > *tolerance)
    };
    if !ways.iter().any(moves) {
        return vec![0];
    }
    let last = ways[0].0.len() - 1;
    let mut points = vec![0, last];
    let mut spans = vec![(0, last)];
    while let Some((from, to)) = spans.pop() {
        if let Some(worst) = worst_between(ways, from, to) {
            points.push(worst);
            spans.extend([(from, worst), (worst, to)]);
        }
    }
    points.sort_unstable();
    points.dedup();
    points
}

fn worst_between(ways: &[(&Vec<f64>, f64)], from: usize, to: usize) -> Option<usize> {
    let miss = |at: usize| {
        let share = (at - from) as f64 / (to - from) as f64;
        let misses = ways.iter().map(|(way, tolerance)| {
            let line = way[from] + (way[to] - way[from]) * share;
            (way[at] - line).abs() / tolerance
        });
        misses.fold(0.0, f64::max)
    };
    let points = (from + 1..to).map(|at| (at, miss(at)));
    let worst = points.max_by(|one, other| one.1.total_cmp(&other.1))?;
    (worst.1 > 1.0).then_some(worst.0)
}

/// "1:04.5"
pub fn moment_label(frame: Frame, fps: f64) -> String {
    let tenths = round(frame / fps * 10.0) as u64;
    let (minutes, rest) = (tenths / 600, tenths % 600);
    match rest % 10 {
        0 => format!("{minutes}:{:02}", rest / 10),
        tenth => format!("{minutes}:{:02}.{tenth}", rest / 10),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use uncut_model::Project;

    use super::*;
    use crate::plan::desk::try_sentence;

    fn desk() -> Desk {
        let project = json!({
            "format": "uncut/0", "name": "Track",
            "canvas": { "width": 1000, "height": 1000, "fps": 10 },
            "media": [{ "id": "m", "kind": "video", "name": "m", "path": "m.mp4",
                "probe": { "frames": 100, "width": 1000, "height": 1000 } }],
            "tracks": [
                { "id": "over", "kind": "text", "name": "Text", "items": [{
                    "id": "t", "type": "text", "text": "Look", "start": 5, "duration": 20,
                    "transform": { "x": 100, "y": 50 },
                    "keys": [{ "frame": 0, "opacity": 0 }, { "frame": 5, "opacity": 1, "x": 3 }],
                }] },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                    { "id": "c", "type": "clip", "media": "m", "in": 10, "duration": 30 },
                ] },
            ],
        });
        Desk::new(Arc::new(Project::from_value(project).unwrap()))
    }

    fn boxed(x: f64) -> Rect {
        Rect {
            x,
            y: 0.4,
            w: 0.1,
            h: 0.1,
        }
    }

    #[test]
    fn a_text_stays_where_it_is_on_the_object_until_that_is_lost() {
        let desk = desk();
        let area = Rect {
            x: 200.0,
            y: 400.0,
            w: 100.0,
            h: 100.0,
        };
        let ask = TrackAsk {
            item: "t".into(),
            target: "c".into(),
            frame: 7.0,
            area,
            scales: false,
        };
        let mark = desk.mark_of(&ask).unwrap();
        assert_eq!((mark.start, mark.end), (1.7, 3.5));
        assert!((mark.area.x - 0.2).abs() < 1e-9);
        let frames: Vec<_> = (0..11)
            .map(|step| TrackedFrame {
                seconds: 1.7 + f64::from(step) / 10.0,
                area: (step < 10).then(|| boxed(0.2 + 0.02 * f64::from(step))),
            })
            .collect();
        let tracked = desk.track_item(&ask, mark.start, &frames).unwrap();
        assert!(tracked.note.unwrap().contains("0:01.7"));
        let after = try_sentence(desk.project(), &tracked.plan.ops).unwrap();
        let text = &after.tracks[0].items[0];
        let keys = text.keys.as_deref();
        let x = |local| value_at(keys, KeyProperty::X, local, 10.0).unwrap();
        assert!(
            (x(2.0) - 3.0).abs() < 2.0 && (x(11.0) - 183.0).abs() < 4.0,
            "{keys:?}"
        );
        assert_eq!(x(19.0), x(11.0));
        assert_eq!(value_at(keys, KeyProperty::Opacity, 5.0, 10.0), Some(1.0));
        assert!(has_position_keys(text));

        let plan = Desk::new(after).untrack("t").unwrap();
        let clean = try_sentence(desk.project(), &plan.ops).unwrap();
        assert!(!has_position_keys(&clean.tracks[0].items[0]));
    }

    #[test]
    fn only_a_clip_beneath_can_be_followed() {
        let desk = desk();
        let targets = desk.track_targets("t");
        assert_eq!(
            targets
                .iter()
                .map(|spot| &*spot.item.id)
                .collect::<Vec<_>>(),
            ["c"]
        );
        assert!(desk.track_targets("c").is_empty());
        let area = Rect {
            x: 0.0,
            y: 0.0,
            w: 50.0,
            h: 50.0,
        };
        let ask = TrackAsk {
            item: "t".into(),
            target: "c".into(),
            frame: 40.0,
            area,
            scales: false,
        };
        assert!(desk.mark_of(&ask).unwrap_err().contains("playhead"));
    }
}
