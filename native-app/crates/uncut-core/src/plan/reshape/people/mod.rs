//! Shots that a new shape cuts at the sides keep whoever is in them in the picture. They are framed
//! anew once somebody has looked at their footage, and remember what they were as before.

mod crops;
mod glide;
#[cfg(test)]
mod tests;

use std::ops::Range;
use std::sync::Arc;

use uncut_model::{
    Canvas, EditSequence, Fit, Id, Item, ItemType, Keyframe, Media, MediaKind, Object, Op, Project,
    Transform, sequence_timeline,
};

use self::crops::{Crop, Piece, crops_of};
use self::glide::glide;
use super::memory::{made_as, reframed};
use super::shots::{ALMOST, PART, has_crop};
use super::unlocked;
use crate::clip_box::{Rect, Size, fitted};
use crate::keys::KeyProperty;
use crate::people::{Person, SeenInMedia};
use crate::plan::box_keys::says_something;
use crate::plan::item_box::{is_keyed, item_box, keys_field, keys_of, transform_field};
use crate::plan::reframe::{self, Pan, Zone, hundredths, path_of, stops_on};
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
    let mut framed = Framer::new(project, before, seen);
    let ops = framed.ops_of(Arc::clone(project));
    let mut ops = unlocked(project, ops);
    for sequence in project.sequences.iter().flatten() {
        let inside = Arc::new(sequence_timeline(project, sequence));
        let changed = framed.ops_of(Arc::clone(&inside));
        if !changed.is_empty() {
            let changed = unlocked(&inside, changed);
            ops.push(EditSequence::new(sequence.id.clone(), changed).into());
        }
    }
    let shots = match framed.count {
        1 => "1 shot".to_owned(),
        count => format!("{count} shots"),
    };
    Plan::new(ops, format!("Keep people in the picture ({shots})"))
}

/// The film, and each sequence that plays in it.
fn timelines(project: &Arc<Project>) -> Vec<Arc<Project>> {
    let sequences = project.sequences.iter().flatten();
    let inside = sequences.map(|sequence| Arc::new(sequence_timeline(project, sequence)));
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
    near: Pan,
    far: Pan,
    view: (f64, f64),
}

fn shots<'a>(desk: &'a Desk, before: Size) -> Vec<Shot<'a>> {
    let mut shots: Vec<Shot> = desk
        .spots()
        .filter_map(|spot| Shot::of(desk.project(), spot, before))
        .collect();
    shots.sort_by(|one, other| one.spot.start.total_cmp(&other.spot.start));
    shots
}

impl<'a> Shot<'a> {
    fn of(project: &Project, spot: Spot<'a>, before: Size) -> Option<Self> {
        let item = spot.item;
        check_can_be_seen(project, item, "").ok()?;
        let media = media_of(project, item).filter(|media| !shows_a_screen(media))?;
        let (origin, size) = match item.made_for {
            Some(_) => made_as(item)?,
            None => ((**item).clone(), before),
        };
        if !is_free(&origin, media, &project.canvas, size) {
            return None;
        }
        let picture = Size::of_media(media)?;
        let canvas = Size::of_canvas(&project.canvas);
        let (least, most) = scales_of(item);
        let far = Pan::new(canvas, picture, least)?;
        Some(Self {
            media: media.id.clone(),
            near: Pan::new(canvas, picture, most)?,
            far,
            view: (canvas.width, canvas.height),
            spot,
        })
    }

    fn piece<'s>(&self, project: &Project, seen: &'s [Sight], before: Option<&Self>) -> Piece<'s> {
        let (least, most) = scales_of(self.spot.item);
        let follows = |before: &Self| {
            before.spot.lane == self.spot.lane && before.spot.index + 1 == self.spot.index
        };
        Piece {
            near: self.near.clone(),
            far: self.far.clone(),
            sights: self.sights(project, seen),
            frames: self.spot.item.duration,
            can_move: least == most,
            goes_on: before.is_some_and(follows),
        }
    }

    /// What was seen in the part of the video that it plays, or right beside a very short one.
    fn sights<'s>(&self, project: &Project, seen: &'s [Sight]) -> Vec<&'s Sight> {
        let item = self.spot.item;
        let ends = [0.0, item.duration - 1.0].map(|at| seconds_seen(project, item, at));
        let (from, to) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
        let is_all = item.loops == Some(true);
        let shown = |sight: &&Sight| is_all || (from <= sight.seconds && sight.seconds <= to);
        let shown: Vec<&Sight> = seen.iter().filter(shown).collect();
        if !shown.is_empty() {
            return shown;
        }
        let away = |sight: &&Sight| (sight.seconds - from).abs();
        let nearest = seen
            .iter()
            .min_by(|one, other| away(one).total_cmp(&away(other)));
        nearest
            .filter(|sight| away(sight) <= STEP_SECONDS)
            .into_iter()
            .collect()
    }

    fn framed(&self, project: &Project, crop: Crop) -> Object {
        let item = self.spot.item;
        match crop {
            Crop::Rests(middle) => self.with_window(middle, self.resting_keys(middle)),
            Crop::Follows(person) => {
                let fps = project.canvas.fps;
                let path = path_of(&self.middles(project, &person), &self.near, fps);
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

    /// Its zooms stay and look at this part of the picture.
    fn resting_keys(&self, middle: f64) -> Vec<Keyframe> {
        let along = self.along();
        let mut keys = keys_of(self.spot.item).to_vec();
        for key in &mut keys {
            along.clear(key);
            if let Some(scale) = key.scale {
                along.set(key, self.far.place_zoomed(self.inside(middle), scale));
            }
        }
        keys.retain(says_something);
        keys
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

/// How large a clip is at least and at most.
fn scales_of(item: &Item) -> (f64, f64) {
    let keyed = keys_of(item).iter().filter_map(|key| key.scale);
    let (least, most) = keyed.fold((f64::MAX, f64::MIN), |(least, most), scale| {
        (least.min(scale), most.max(scale))
    });
    if least <= most {
        return (least, most);
    }
    let scale = item.transform.as_ref().and_then(|it| it.scale);
    let scale = scale.unwrap_or(1.0);
    (scale, scale)
}

/// The whole picture fills a canvas of this size, and nobody chose a part of it.
fn is_free(item: &Item, media: &Media, canvas: &Canvas, size: Size) -> bool {
    let canvas = Canvas {
        width: size.width,
        height: size.height,
        ..canvas.clone()
    };
    let (least, most) = scales_of(item);
    let is_zoomed = is_keyed(item, KeyProperty::Scale);
    let is_moved = is_keyed(item, KeyProperty::X) || is_keyed(item, KeyProperty::Y);
    let turn = item.transform.as_ref().and_then(|it| it.rotate);
    if least < 0.999 || most >= PART || (is_moved && !is_zoomed) {
        return false;
    }
    if turn.unwrap_or(0.0) != 0.0 || has_crop(item) {
        return false;
    }
    let mut still = item.clone();
    still.keys = None;
    let rest = item_box(&still, Some(media), &canvas, 0.0);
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

struct Framer<'a> {
    before: Size,
    canvas: &'a Canvas,
    seen: &'a SeenInMedia,
    count: usize,
}

impl<'a> Framer<'a> {
    fn new(project: &'a Project, before: Size, seen: &'a SeenInMedia) -> Self {
        Self {
            before,
            canvas: &project.canvas,
            seen,
            count: 0,
        }
    }

    fn ops_of(&mut self, timeline: Arc<Project>) -> Vec<Op> {
        let desk = Desk::new(timeline);
        let mut ops = Vec::new();
        let mut shots = shots(&desk, self.before);
        while let Some(first) = shots.first() {
            let media = first.media.clone();
            let (own, others) = shots.into_iter().partition(|shot| shot.media == media);
            shots = others;
            if let Some(seen) = self.seen.get(&media) {
                ops.extend(self.framed(desk.project(), &own, seen));
            }
        }
        self.count += ops.len();
        ops
    }

    /// The shots of one video.
    fn framed(&self, project: &Project, shots: &[Shot], seen: &[Sight]) -> Vec<Op> {
        let before = std::iter::once(None).chain(shots.iter().map(Some));
        let pieces = shots.iter().zip(before);
        let pieces = pieces.map(|(shot, before)| shot.piece(project, seen, before));
        let pieces: Vec<Piece> = pieces.collect();
        let crops = shots.iter().zip(crops_of(&pieces));
        let ops = crops.filter_map(|(shot, crop)| {
            let set = shot.framed(project, crop?);
            reframed(shot.spot.item, set, self.before, self.canvas)
        });
        ops.collect()
    }
}
