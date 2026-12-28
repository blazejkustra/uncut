//! Shots that a new shape cuts at the sides keep whoever is in them in the picture. They are framed
//! anew once somebody has looked at their footage, and remember what they were as before.

mod crops;
mod framer;
mod glide;
mod parts;
#[cfg(test)]
mod tests;

use std::ops::Range;
use std::sync::Arc;

use uncut_model::{
    Canvas, Fit, Id, Item, ItemType, Keyframe, Media, MediaKind, Object, Project, Transform,
};

use self::crops::{Crop, Piece};
use self::framer::Framer;
use self::glide::glide;
use self::parts::Parts;
use super::memory::{Origin, made_as};
use super::shots::{ALMOST, PART, has_crop};
use super::unlocked;
use crate::clip_box::{Rect, Size, fitted};
use crate::inside::{Levels, inner_film};
use crate::keys::KeyProperty;
use crate::people::{Person, SeenInMedia, Watched};
use crate::plan::box_keys::says_something;
use crate::plan::item_box::{is_keyed, item_box, keys_field, keys_of, transform_field};
use crate::plan::reframe::{self, Pan, Zone, hundredths, path_of, stops_on};
use crate::plan::shot_changes::shot_at;
use crate::plan::{Desk, Plan, Spot};
use crate::source::media_of;
use crate::vision::{
    STEP_SECONDS, Sight, check_can_be_seen, merged_steps, seconds_seen, steps_seen,
};

/// Somebody who walks is let go a little further than Auto reframe lets them.
const STROLL: Zone = Zone {
    drift: 0.25,
    begins: 0.05,
};
const SCREEN_MODULES: [&str; 2] = ["capture.screen", "argent.capture"];
const SCREEN_NAMES: [&str; 3] = ["screen recording", "screenrecording", "simulator screen"];

/// The videos of a film to look for people in, with the steps of each.
pub type Footage = Vec<(Id, Vec<Range<u32>>)>;

/// Whether a new shape cuts pictures of the film at their sides.
pub fn cuts_sides(project: &Project, (width, height): (f64, f64)) -> bool {
    let sequences = project.sequences.iter().flatten();
    let nested = sequences.flat_map(|sequence| &sequence.tracks);
    let items = project.tracks.iter().chain(nested);
    let mut items = items.flat_map(|track| &track.items);
    items.any(|item| {
        let media = media_of(project, item).filter(|_| item.item_type == ItemType::Clip);
        let media = media.filter(|it| it.kind == MediaKind::Video && !shows_a_screen(it));
        let picture = media.and_then(Size::of_media);
        picture.is_some_and(|it| it.width * height > it.height * width * 1.01)
    })
}

/// What to look at in a film that just got its shape. `before` is the one it had.
pub fn people_to_find(project: &Arc<Project>, before: Size) -> Footage {
    let mut footage: Footage = Vec::new();
    for timeline in timelines(project) {
        let desk = Desk::new(timeline);
        for shot in shots(&desk, before) {
            let Some(steps) = steps_seen(desk.project(), shot.spot.track, shot.spot.index) else {
                continue;
            };
            match footage.iter_mut().find(|(media, _)| *media == shot.media) {
                Some((_, all)) => all.push(steps),
                None => footage.push((shot.media, vec![steps])),
            }
        }
    }
    for (_, steps) in &mut footage {
        *steps = merged_steps(std::mem::take(steps));
    }
    footage
}

/// Frames the shots of a film anew for whoever was seen in them. Shots without anybody, and those
/// that somebody framed by hand, stay as they are.
pub fn keep_people(project: &Arc<Project>, before: Size, seen: &SeenInMedia) -> Plan {
    let framer = Framer { before, seen };
    let sequences = project.sequences.iter().flatten();
    let sequences = sequences.map(|sequence| Some(sequence.id.as_str()));
    let mut levels = Levels::new(project);
    let count: usize = std::iter::once(None)
        .chain(sequences)
        .map(|sequence| frame_timeline(&mut levels, sequence, &framer))
        .sum();
    let shots = match count {
        1 => "1 shot".to_owned(),
        count => format!("{count} shots"),
    };
    let summary = format!("Keep people in the picture ({shots})");
    Plan::new(levels.into_ops(), summary)
}

/// Frames all shots of a timeline together. When that can't be made, each that can be by itself.
fn frame_timeline(levels: &mut Levels, sequence: Option<&str>, framer: &Framer) -> usize {
    let Some(timeline) = levels.timeline(sequence) else {
        return 0;
    };
    let framed = framer.framed(&Desk::new(Arc::clone(&timeline)), None);
    let ops = unlocked(&timeline, framed.ops);
    if framed.is_whole && levels.add(sequence, ops).is_ok() {
        return framed.count;
    }
    let mut count = 0;
    let items = timeline.tracks.iter().flat_map(|track| &track.items);
    for item in items {
        let Some(now) = levels.timeline(sequence) else {
            break;
        };
        let alone = framer.framed(&Desk::new(Arc::clone(&now)), Some(&item.id));
        if levels.add(sequence, unlocked(&now, alone.ops)).is_ok() {
            count += alone.count;
        }
    }
    count
}

/// The film, and each sequence that plays in it.
fn timelines(project: &Arc<Project>) -> Vec<Arc<Project>> {
    let sequences = project.sequences.iter().flatten();
    let inside = sequences.map(|sequence| Arc::new(inner_film(project, sequence)));
    std::iter::once(Arc::clone(project)).chain(inside).collect()
}

fn shows_a_screen(media: &Media) -> bool {
    let module = media.source.as_ref().map(|source| source.module.as_str());
    let name = media.name.to_lowercase();
    module.is_some_and(|module| SCREEN_MODULES.contains(&module))
        || SCREEN_NAMES.iter().any(|screen| name.contains(screen))
}

/// A shot that fills the picture and that nobody framed by hand.
struct Shot<'a> {
    spot: Spot<'a>,
    media: Id,
    origin: Origin,
    near: Pan,
    far: Pan,
    view: (f64, f64),
    parts: Parts,
}

fn shots<'a>(desk: &'a Desk, before: Size) -> Vec<Shot<'a>> {
    let mut shots: Vec<Shot> = desk
        .spots()
        .filter_map(|spot| Shot::made(desk.project(), spot, before))
        .collect();
    shots.sort_by_key(|shot| (shot.spot.lane, shot.spot.index));
    for index in 1..shots.len() {
        let (before, after) = shots.split_at_mut(index);
        let (one, next) = (&mut before[index - 1], &mut after[0]);
        if is_right_after(&one.spot, &next.spot) && one.media == next.media {
            one.parts.go_on_in(&mut next.parts, one.spot.item.duration);
        }
    }
    shots.sort_by(|one, other| one.spot.start.total_cmp(&other.spot.start));
    shots
}

fn is_right_after(one: &Spot, next: &Spot) -> bool {
    one.lane == next.lane && (one.start + one.item.duration - next.start).abs() < 1.0
}

impl<'a> Shot<'a> {
    /// None when it doesn't fill the picture, or somebody framed it.
    fn made(project: &Project, spot: Spot<'a>, before: Size) -> Option<Self> {
        let item = spot.item;
        check_can_be_seen(project, item, "").ok()?;
        let media = media_of(project, item).filter(|media| !shows_a_screen(media))?;
        let origin = match item.made_for {
            Some(_) => made_as(item)?,
            None => Origin {
                item: (**item).clone(),
                size: before,
            },
        };
        let canvas = canvas_of(origin.size, &project.canvas);
        is_free(&origin.item, media, &canvas).then(|| Self::of(project, spot, origin))?
    }

    fn of(project: &Project, spot: Spot<'a>, origin: Origin) -> Option<Self> {
        let item = spot.item;
        let media = media_of(project, item)?;
        let picture = Size::of_media(media)?;
        let canvas = Size::of_canvas(&project.canvas);
        let parts = canvas_of(origin.size, &project.canvas);
        let parts = Parts::of(&origin.item, media, &parts);
        let (least, most) = scales_of(item, &parts);
        let far = Pan::new(canvas, picture, least)?;
        Some(Self {
            parts,
            media: media.id.clone(),
            near: Pan::new(canvas, picture, most)?,
            far,
            view: (canvas.width, canvas.height),
            origin,
            spot,
        })
    }

    fn piece<'s>(
        &self,
        project: &Project,
        watched: &'s Watched,
        before: Option<&Self>,
    ) -> Piece<'s> {
        let (least, most) = scales_of(self.spot.item, &self.parts);
        let is_next = |before: &Self| {
            before.spot.lane == self.spot.lane && before.spot.index + 1 == self.spot.index
        };
        let item = self.spot.item;
        let middle = seconds_seen(project, item, (item.duration / 2.0).floor());
        let shot = shot_at(&watched.starts, middle);
        Piece {
            near: self.near.clone(),
            far: self.far.clone(),
            sights: self.sights(project, watched, shot),
            frames: item.duration,
            can_move: least == most && self.parts.is_empty(),
            shot,
            is_next: before.is_some_and(is_next),
        }
    }

    /// What was seen in the part of the video that it plays, or right beside a very short one.
    fn sights<'s>(&self, project: &Project, watched: &'s Watched, shot: usize) -> Vec<&'s Sight> {
        let item = self.spot.item;
        let ends = [0.0, item.duration - 1.0].map(|at| seconds_seen(project, item, at));
        let (from, to) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
        let is_all = item.loops == Some(true) && watched.starts.is_empty();
        let shown = |sight: &&Sight| is_all || (from <= sight.seconds && sight.seconds <= to);
        let shown: Vec<&Sight> = watched.sights.iter().filter(shown).collect();
        let zoomed = self.parts.spans.iter();
        let zoomed: Vec<_> = zoomed
            .map(|part| [part.from, part.to].map(|at| seconds_seen(project, item, at)))
            .map(|ends| (ends[0].min(ends[1]), ends[0].max(ends[1])))
            .collect();
        let is_zoomed = |sight: &Sight| {
            let mut zoomed = zoomed.iter();
            zoomed.any(|(from, to)| (from..=to).contains(&&sight.seconds))
        };
        let wide = shown.iter().filter(|sight| !is_zoomed(sight));
        let wide: Vec<&Sight> = wide.copied().collect();
        if !shown.is_empty() {
            return wide;
        }
        let away = |sight: &&Sight| (sight.seconds - from).abs();
        let beside = watched.sights.iter().filter(|sight| {
            away(sight) <= STEP_SECONDS && shot_at(&watched.starts, sight.seconds) == shot
        });
        beside
            .min_by(|one, other| away(one).total_cmp(&away(other)))
            .into_iter()
            .collect()
    }

    fn framed(&self, project: &Project, crop: &Crop) -> Object {
        let item = self.spot.item;
        match crop {
            Crop::Rests(middle) => self.with_window(*middle, self.resting_keys(project, *middle)),
            Crop::Follows(person) => {
                let fps = project.canvas.fps;
                let path = path_of(&self.middles(project, person), &self.near, fps);
                let path = path.unwrap_or_default();
                let stops = match path.is_empty() {
                    true => Vec::new(),
                    false => stops_on(&path, &self.near, fps, &STROLL),
                };
                let stops = glide(&path, stops, self.near.window, fps);
                let first = stops.first().map_or(0.5, |stop| stop.middle);
                self.with_window(first, reframe::keys_of(item, &self.near, &stops))
            }
        }
    }

    fn middles(&self, project: &Project, person: &Person) -> Vec<Option<f64>> {
        let item = self.spot.item;
        let middle = |frame: usize| {
            let seconds = seconds_seen(project, item, frame as f64);
            Some(self.near.middle_of(person.head_at(seconds)))
        };
        (0..item.duration as usize).map(middle).collect()
    }

    /// Its zooms stay and look at this part of the picture. Those on a part keep theirs.
    fn resting_keys(&self, project: &Project, middle: f64) -> Vec<Keyframe> {
        let item = self.spot.item;
        let along = self.along();
        let own = keys_of(item);
        let least = scales_of(item, &self.parts).0;
        let rest = self.looks_at(project, &without_keys(item), 0.0);
        let shift =
            self.far.place_zoomed(self.inside(middle), least) - self.far.place_zoomed(rest, least);
        let mut keys = own.to_vec();
        for key in &mut keys {
            along.clear(key);
            let Some(scale) = key.scale else {
                continue;
            };
            let share = self.parts.share_at(key.frame);
            let place = match share > 0.0 {
                true => {
                    let was = self.looks_at(project, item, key.frame);
                    self.far.place_zoomed(was, scale) + shift * (1.0 - share)
                }
                false => self.far.place_zoomed(self.inside(middle), scale),
            };
            along.set(key, hundredths(place));
        }
        keys.retain(says_something);
        keys
    }

    /// The point of the picture that is in the middle of the canvas along the pan.
    fn looks_at(&self, project: &Project, item: &Item, frame: f64) -> f64 {
        let content = item_box(item, media_of(project, item), &project.canvas, frame).content;
        match self.far.is_across {
            true => (self.view.0 / 2.0 - content.x) / content.w,
            false => (self.view.1 / 2.0 - content.y) / content.h,
        }
    }

    fn along(&self) -> KeyProperty {
        match self.far.is_across {
            true => KeyProperty::X,
            false => KeyProperty::Y,
        }
    }

    fn inside(&self, middle: f64) -> f64 {
        middle.clamp(self.far.least, self.far.most)
    }

    fn with_window(&self, middle: f64, keys: Vec<Keyframe>) -> Object {
        let item = self.spot.item;
        let own = item.transform.clone().unwrap_or_else(Transform::new);
        let scale = own.scale.unwrap_or(1.0);
        let along = self.far.place_zoomed(self.inside(middle), scale);
        let size = self.far.size;
        let across = self.far.is_across;
        let beside = |now: Option<f64>, view: f64, side: f64| {
            Some(now.unwrap_or_else(|| hundredths((view - side) / 2.0)))
        };
        let grows = scale != 1.0 || is_keyed(item, KeyProperty::Scale);
        let (view_width, view_height) = self.view;
        let transform = Transform {
            x: match across {
                true => Some(along),
                false => beside(own.x, view_width, size.width),
            },
            y: match across {
                true => beside(own.y, view_height, size.height),
                false => Some(along),
            },
            w: Some(hundredths(size.width)),
            h: Some(hundredths(size.height)),
            fit: Some(Fit::Cover),
            scale_box: match grows {
                true => Some(true),
                false => own.scale_box,
            },
            ..own
        };
        Object::from_iter([transform_field(transform), keys_field(keys)])
    }
}

fn canvas_of(size: Size, now: &Canvas) -> Canvas {
    Canvas {
        width: size.width,
        height: size.height,
        ..now.clone()
    }
}

fn without_keys(item: &Item) -> Item {
    Item {
        keys: None,
        ..item.clone()
    }
}

/// How large a clip is at least and at most, but for its zooms on a part.
fn scales_of(item: &Item, parts: &Parts) -> (f64, f64) {
    let scales = |is_out: &dyn Fn(f64) -> bool| -> Vec<f64> {
        let keys = keys_of(item).iter().filter(|key| !is_out(key.frame));
        keys.filter_map(|key| key.scale).collect()
    };
    let own = item.transform.as_ref().and_then(|it| it.scale);
    let least = scales(&|frame| parts.share_at(frame) > 0.0)
        .into_iter()
        .reduce(f64::min)
        .unwrap_or(own.unwrap_or(1.0));
    let most = scales(&|frame| parts.reach(frame)).into_iter();
    (least, most.fold(least, f64::max))
}

/// The whole picture fills the canvas, and nobody chose a part of it but for a while.
fn is_free(item: &Item, media: &Media, canvas: &Canvas) -> bool {
    let parts = Parts::of(item, media, canvas);
    let least = scales_of(item, &parts).0;
    let shows_rest = parts.leave_some_of(item) && parts.leave_from_rest(item, media, canvas);
    if least < 0.999 || !shows_rest {
        return false;
    }
    let item = &parts.taken_from(item);
    let (_, most) = scales_of(item, &Parts::default());
    let is_zoomed = is_keyed(item, KeyProperty::Scale);
    let is_moved = is_keyed(item, KeyProperty::X) || is_keyed(item, KeyProperty::Y);
    let turn = item.transform.as_ref().and_then(|it| it.rotate);
    if most >= PART || (is_moved && !is_zoomed) {
        return false;
    }
    if turn.unwrap_or(0.0) != 0.0 || has_crop(item) {
        return false;
    }
    let rest = item_box(&without_keys(item), Some(media), canvas, 0.0);
    let own = rest.own();
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: canvas.width,
        h: canvas.height,
    };
    let is_whole = [
        (own.x, whole.x),
        (own.y, whole.y),
        (own.w, whole.w),
        (own.h, whole.h),
    ];
    let shown = fitted(own, rest.fit, Size::of_media(media));
    rest.fit != Fit::Fill
        && is_whole
            .iter()
            .all(|(one, other)| (one - other).abs() < 1.0)
        && (shown.w / own.w).min(shown.h / own.h) >= ALMOST
}
