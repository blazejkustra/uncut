//! What is seen in the footage of clips: which part of a media has to be looked at, and where its
//! faces are at a moment. Everything counts in the media's own seconds.

use std::ops::Range;

use uncut_model::{Id, Item, ItemType, MediaKind, Project, Track};

use crate::clip_box::Rect;
use crate::effects::Cutout;
use crate::source::{known_length, media_of};
use crate::span::transitions_at;

/// Footage is looked at in whole steps, so that a small trim needs nothing new.
pub const STEP_SECONDS: f64 = 2.0;
/// The frame of a moment is the last one that starts by then, or this much later.
pub const FRAME_EPSILON: f64 = 0.0001;

/// A face that is missing on some frames is drawn between its boxes across a gap this long, and
/// held this long after its last one.
const FACE_GAP: f64 = 0.5;
const FACE_HOLD: f64 = 0.25;

/// The media's own seconds of the frame that a clip shows `local` frames after its start. Unlike
/// `source::seconds_at` it never counts in a reversed copy.
pub fn seconds_seen(project: &Project, item: &Item, local: f64) -> f64 {
    let fps = project.canvas.fps;
    let frames = item.in_frame.unwrap_or(0.0) + item.source_frames(local);
    let length = media_of(project, item).and_then(known_length);
    let shown = match length {
        Some(length) if item.reverse == Some(true) => length - 1.0 - (frames + 1e-9).floor(),
        Some(length) if frames >= length && item.loops == Some(true) => frames % length,
        Some(length) if frames >= length => length - 1.0,
        _ => frames,
    };
    shown.max(0.0) / fps
}

/// The steps of a clip's media that it shows, with what its transitions play beyond its ends.
pub fn steps_seen(project: &Project, track: &Track, index: usize) -> Option<Range<u32>> {
    let item = &track.items[index];
    let fps = project.canvas.fps;
    let length = known_length(media_of(project, item)?)? / fps;
    let last_step = (length / STEP_SECONDS).ceil().max(1.0) as u32;
    if item.loops == Some(true) {
        return Some(0..last_step);
    }
    let (into, out) = transitions_at(track, index);
    let half = |transition: Option<&uncut_model::TimedModule>| {
        transition.map_or(0.0, |transition| transition.duration / 2.0)
    };
    let ends = [
        seconds_seen(project, item, -half(into)),
        seconds_seen(project, item, (item.duration + half(out) - 1.0).max(0.0)),
    ];
    let first = (ends[0].min(ends[1]) / STEP_SECONDS + 1e-6).floor() as u32;
    let end = ((ends[0].max(ends[1]) + 1.0 / fps) / STEP_SECONDS - 1e-6).ceil() as u32;
    let end = end.min(last_step);
    (first < end).then_some(first..end)
}

/// Steps of one video without gaps and overlaps between them.
pub fn merged_steps(mut steps: Vec<Range<u32>>) -> Vec<Range<u32>> {
    steps.sort_by_key(|steps| steps.start);
    let mut merged: Vec<Range<u32>> = Vec::with_capacity(steps.len());
    for steps in steps {
        match merged.last_mut() {
            Some(last) if steps.start <= last.end => last.end = last.end.max(steps.end),
            _ => merged.push(steps),
        }
    }
    merged
}

/// Why nothing can be seen in an item. `what` begins the sentence: "Face blur".
pub fn check_can_be_seen(project: &Project, item: &Item, what: &str) -> Result<(), String> {
    let media = media_of(project, item);
    let media = media
        .filter(|media| item.item_type == ItemType::Clip && media.kind == MediaKind::Video)
        .ok_or_else(|| format!("{what} works on video clips."))?;
    if known_length(media).is_none() {
        return Err("Uncut doesn't know this video's length yet, so it can't analyse it.".into());
    }
    Ok(())
}

/// The index of the frame that shows at a moment, among the times at which frames start.
pub fn frame_at(times: &[f64], seconds: f64) -> usize {
    let after = times.partition_point(|time| *time <= seconds + FRAME_EPSILON);
    after.saturating_sub(1)
}

/// One face through a video.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub id: u32,
    /// The frames it is seen on, rising, and its box on each: 0 to 1 of the picture.
    pub frames: Vec<usize>,
    pub boxes: Vec<Rect>,
}

/// The faces of a part of a video.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Faces {
    /// When each frame starts.
    pub times: Vec<f64>,
    pub faces: Vec<Face>,
}

/// A face for somebody to pick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceSeen {
    pub id: u32,
    pub from: f64,
    pub to: f64,
}

impl Faces {
    pub fn covers(&self, seconds: f64) -> bool {
        match (self.times.first(), self.times.last()) {
            (Some(first), Some(last)) => {
                *first <= seconds + FRAME_EPSILON && seconds <= last + STEP_SECONDS
            }
            _ => false,
        }
    }

    /// The faces on the picture at a moment.
    pub fn at(&self, seconds: f64) -> Vec<(u32, Rect)> {
        if self.times.is_empty() {
            return Vec::new();
        }
        let frame = frame_at(&self.times, seconds);
        let faces = self.faces.iter();
        let shown = faces.filter_map(|face| Some((face.id, face.at(&self.times, frame)?)));
        shown.collect()
    }

    /// In the order in which they are first seen.
    pub fn list(&self) -> Vec<FaceSeen> {
        let mut list: Vec<_> = self
            .faces
            .iter()
            .filter_map(|face| {
                Some(FaceSeen {
                    id: face.id,
                    from: self.times[*face.frames.first()?],
                    to: self.times[*face.frames.last()?],
                })
            })
            .collect();
        list.sort_by(|one, other| one.from.total_cmp(&other.from).then(one.id.cmp(&other.id)));
        list
    }
}

impl Face {
    fn at(&self, times: &[f64], frame: usize) -> Option<Rect> {
        let last = self.frames.partition_point(|seen| *seen <= frame);
        let last = last.checked_sub(1)?;
        let own = self.boxes[last];
        let since = times[frame] - times[self.frames[last]];
        if self.frames[last] == frame {
            return Some(own);
        }
        if let Some(next) = self.frames.get(last + 1) {
            let gap = times[*next] - times[self.frames[last]];
            if gap <= FACE_GAP {
                return Some(between(own, self.boxes[last + 1], since / gap));
            }
        }
        (since <= FACE_HOLD).then_some(own)
    }
}

fn between(from: Rect, to: Rect, share: f64) -> Rect {
    let mix = |from: f64, to: f64| from + (to - from) * share;
    Rect {
        x: mix(from.x, to.x),
        y: mix(from.y, to.y),
        w: mix(from.w, to.w),
        h: mix(from.h, to.h),
    }
}

/// What stands out at a moment of a video: boxes 0 to 1 of the picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sight {
    pub seconds: f64,
    pub faces: Vec<Rect>,
    pub people: Vec<Rect>,
    /// Where one would look, when there is nobody.
    pub salient: Option<Rect>,
}

/// Further than this share of the picture away, somebody else is meant.
const SAME_SUBJECT: f64 = 0.15;

/// Who a camera would follow at each moment: the same person for as long as they are there, else
/// the largest one, and in a video without people whatever stands out.
pub fn lead_of(sights: &[Sight]) -> Vec<(f64, Option<Rect>)> {
    let has_people = sights
        .iter()
        .any(|sight| !sight.faces.is_empty() || !sight.people.is_empty());
    let mut lead: Option<Rect> = None;
    let mut follow = |sight: &Sight| {
        let seen = match (sight.faces.is_empty(), sight.people.is_empty()) {
            (false, _) => sight.faces.clone(),
            (true, false) => sight.people.clone(),
            (true, true) => sight
                .salient
                .iter()
                .copied()
                .filter(|_| !has_people)
                .collect(),
        };
        let nearest = lead.and_then(|lead| {
            let away = |one: &Rect| distance(*one, lead);
            let nearest = seen
                .iter()
                .min_by(|one, other| away(one).total_cmp(&away(other)));
            nearest.copied().filter(|one| away(one) <= SAME_SUBJECT)
        });
        let area = |one: &Rect| one.w * one.h;
        let largest = || {
            seen.iter()
                .max_by(|one, other| area(one).total_cmp(&area(other)))
        };
        let next = nearest.or_else(|| largest().copied());
        lead = next.or(lead);
        (sight.seconds, next)
    };
    sights.iter().map(&mut follow).collect()
}

fn distance(one: Rect, other: Rect) -> f64 {
    let middle = |area: Rect| (area.x + area.w / 2.0, area.y + area.h / 2.0);
    let (one, other) = (middle(one), middle(other));
    f64::hypot(one.0 - other.0, one.1 - other.1)
}

/// The lead at any second, the one before for as long as nobody is there.
pub fn lead_at(leads: &[(f64, Option<Rect>)], seconds: f64) -> Option<Rect> {
    let until = leads.partition_point(|(at, _)| *at <= seconds + FRAME_EPSILON);
    leads[..until.max(1).min(leads.len())]
        .iter()
        .rev()
        .find_map(|(_, lead)| *lead)
}

/// A clip whose effects need something seen in its footage.
#[derive(Clone, Debug, PartialEq)]
pub struct Looked {
    pub item: Id,
    pub media: Id,
    pub needs: Need,
    pub steps: Range<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Need {
    /// The mattes of people.
    Person,
    /// Those of whatever stands out.
    Subject,
    Faces,
}

impl Cutout {
    pub fn needs(&self) -> Need {
        if self.person {
            Need::Person
        } else {
            Need::Subject
        }
    }
}

/// What the effects of a project's clips need, those of its nested sequences when they are played
/// out. Hidden tracks too: showing one again mustn't start from nothing.
pub fn looked_at(project: &Project) -> Vec<Looked> {
    let mut all = Vec::new();
    for track in &project.tracks {
        for (index, item) in track.items.iter().enumerate() {
            let needs = needs_of(item);
            let media = item.media.as_ref();
            let (Some(media), false) = (media, needs.is_empty()) else {
                continue;
            };
            if check_can_be_seen(project, item, "").is_err() {
                continue;
            }
            let Some(steps) = steps_seen(project, track, index) else {
                continue;
            };
            all.extend(needs.into_iter().map(|needs| Looked {
                item: item.id.clone(),
                media: media.clone(),
                needs,
                steps: steps.clone(),
            }));
        }
    }
    all
}

fn needs_of(item: &Item) -> Vec<Need> {
    let live = |module: &str| {
        let effects = item.effects.iter().flatten();
        let mut live = effects.filter(|effect| effect.bypass != Some(true));
        live.rfind(|effect| effect.module == module)
    };
    let cutout = live("effect.cutout").map(|effect| {
        let mode = effect.params.as_ref().and_then(|params| params.get("mode"));
        match mode.and_then(|mode| mode.as_str()) {
            Some("subject") => Need::Subject,
            _ => Need::Person,
        }
    });
    let faces = live("effect.face-blur").map(|_| Need::Faces);
    cutout.into_iter().chain(faces).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};
    use uncut_model::JsonField;

    use super::*;

    fn project(clip: Value) -> Arc<Project> {
        let mut item = json!({ "id": "c", "type": "clip", "media": "m", "duration": 60 });
        let fields = item.as_object_mut().unwrap();
        fields.extend(clip.as_object().cloned().unwrap());
        let project = json!({
            "format": "uncut/0", "name": "Seen",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "m", "path": "m.mp4",
                "probe": { "frames": 300, "width": 1920, "height": 1080 } }],
            "tracks": [{ "id": "t", "kind": "video", "role": "main", "name": "Main", "items": [item] }],
        });
        Arc::new(Project::from_value(project).unwrap())
    }

    #[test]
    fn a_clip_needs_the_steps_that_it_shows() {
        let steps = |clip| {
            let project = project(clip);
            steps_seen(&project, &project.tracks[0], 0)
        };
        assert_eq!(steps(json!({})), Some(0..1));
        assert_eq!(steps(json!({ "in": 59 })), Some(0..2));
        assert_eq!(steps(json!({ "in": 60 })), Some(1..2));
        assert_eq!(steps(json!({ "reverse": true })), Some(4..5));
        assert_eq!(steps(json!({ "loop": true })), Some(0..5));
        let reversed = project(json!({ "reverse": true, "in": 10 }));
        let item = &reversed.tracks[0].items[0];
        assert_eq!(seconds_seen(&reversed, item, 0.0), 289.0 / 30.0);
    }

    #[test]
    fn clips_of_one_media_are_looked_at_once() {
        let merged = merged_steps(vec![5..6, 0..2, 1..3, 3..4]);
        assert_eq!(merged, [0..4, 5..6]);
    }

    #[test]
    fn the_camera_stays_with_the_person_it_follows() {
        let boxed = |x, w| Rect {
            x,
            y: 0.2,
            w,
            h: 0.2,
        };
        let sight = |seconds, faces: Vec<Rect>| Sight {
            seconds,
            faces,
            ..Sight::default()
        };
        let leads = lead_of(&[
            sight(0.0, vec![boxed(0.1, 0.1), boxed(0.7, 0.08)]),
            sight(0.5, vec![boxed(0.12, 0.08), boxed(0.7, 0.1)]),
            sight(1.0, vec![]),
            sight(1.5, vec![boxed(0.7, 0.1)]),
        ]);
        let x = |seconds| lead_at(&leads, seconds).map(|lead| lead.x);
        assert_eq!(
            [x(0.0), x(0.6), x(1.2), x(9.0)],
            [Some(0.1), Some(0.12), Some(0.12), Some(0.7)]
        );
    }

    #[test]
    fn a_face_bridges_short_gaps_and_is_held_for_a_moment() {
        let boxed = |x| Rect {
            x,
            y: 0.1,
            w: 0.2,
            h: 0.2,
        };
        let faces = Faces {
            times: (0..60).map(|frame| f64::from(frame) / 10.0).collect(),
            faces: vec![Face {
                id: 3,
                frames: vec![0, 4, 20],
                boxes: vec![boxed(0.0), boxed(0.4), boxed(0.8)],
            }],
        };
        let x = |seconds| faces.at(seconds).first().map(|(_, face)| face.x);
        assert!((x(0.2).unwrap() - 0.2).abs() < 1e-9);
        assert_eq!(x(0.6), Some(0.4));
        assert_eq!(x(0.9), None);
        assert_eq!(x(2.0), Some(0.8));
        assert_eq!(
            faces.list()[0],
            FaceSeen {
                id: 3,
                from: 0.0,
                to: 2.0
            }
        );
    }
}
