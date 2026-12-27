//! A new shape of the canvas, with what lies on it moved and scaled along.

use serde_json::Value as Json;
use uncut_core::clip_box::Rect;
use uncut_core::component::usual_scale;
use uncut_core::keys::KeyProperty;
use uncut_core::text::safe_margin;
use uncut_model::{
    Canvas, Fit, Item, ItemType, JsonField as _, Keyframe, ModuleUse, Object, Op, Theme, Transform,
    UpdateItem,
};

use super::super::board::{Board, Clip};
use super::Plan;
use super::boxes::{has_place, is_keyed, keys_field, transform_field};
use super::item::{one, set_project};
use super::style::with_whole_words_in;
use crate::outlines::outline_of;
use crate::values::effects::CROP;
use crate::values::resting_box;

pub const SIDES: (f64, f64) = (16.0, 8192.0);

/// A side of the canvas is even, as video files want it.
pub fn canvas_side(side: f64) -> f64 {
    ((side / 2.0).round() * 2.0).clamp(SIDES.0, SIDES.1)
}

/// One side of the canvas, before and after.
#[derive(Clone, Copy)]
struct Side {
    from: f64,
    to: f64,
    margins: (f64, f64),
}

impl Side {
    fn share(self) -> f64 {
        self.to / self.from
    }

    fn is_filled_by(self, length: f64) -> bool {
        length >= self.from - 1.0
    }

    /// Where the free part starts and ends, before and after: within the margins for what was there,
    /// else up to the edges.
    fn room(self, at: f64, length: f64) -> Option<((f64, f64), (f64, f64))> {
        let (before, after) = self.margins;
        let rooms = [
            ((before, self.from - before), (after, self.to - after)),
            ((0.0, self.from), (0.0, self.to)),
        ];
        let is_in = |(start, end): (f64, f64)| at >= start && at + length <= end;
        rooms.into_iter().find(|(before, _)| is_in(*before))
    }

    /// The most a box can grow and still be where it was: in the picture.
    fn most(self, at: f64, length: f64) -> f64 {
        let (start, end) = self.room(at, length).map_or((0.0, self.to), |(_, it)| it);
        (end - start) / length.max(1.0)
    }

    /// The middle keeps its share of the side, and what was in the picture stays in it.
    fn place(self, at: f64, length: f64, now: f64) -> f64 {
        let place = (at + length / 2.0) * self.share() - now / 2.0;
        let room = self.room(at, length).map(|(_, now)| now);
        let kept = room.map_or(place, |(start, end)| place.min(end - now).max(start));
        kept.round()
    }
}

#[derive(Clone, Copy)]
struct Change {
    across: Side,
    down: Side,
}

/// How a box grows: a panel from edge to edge with its sides, and everything else in its shape.
#[derive(Clone, Copy, PartialEq)]
enum Growth {
    Panel,
    By(f64),
}

impl Change {
    fn new(from: &Canvas, to: &Canvas, theme: Option<&Theme>) -> Self {
        let margins = (safe_margin(from, theme), safe_margin(to, theme));
        let side = |from, to| Side { from, to, margins };
        Self {
            across: side(from.width, to.width),
            down: side(from.height, to.height),
        }
    }

    /// Of the shorter sides, so that everything is as easy to read as before.
    fn sizes(self) -> f64 {
        self.across.to.min(self.down.to) / self.across.from.min(self.down.from)
    }

    fn smallest(self) -> f64 {
        self.across.share().min(self.down.share())
    }

    fn growth(self, area: &Rect, fit: Fit) -> Growth {
        let fills = (
            self.across.is_filled_by(area.w),
            self.down.is_filled_by(area.h),
        );
        let is_whole = fills == (true, true) && (area.x, area.y) == (0.0, 0.0);
        if is_whole || fit == Fit::Cover && (fills.0 || fills.1) {
            return Growth::Panel;
        }
        let most = self.across.most(area.x, area.w);
        Growth::By(self.sizes().min(most).min(self.down.most(area.y, area.h)))
    }

    fn shares(self, growth: Growth) -> (f64, f64) {
        match growth {
            Growth::Panel => (self.across.share(), self.down.share()),
            Growth::By(share) => (share, share),
        }
    }

    fn area(self, area: &Rect, growth: Growth) -> Rect {
        let (across, down) = self.shares(growth);
        let (w, h) = (area.w * across, area.h * down);
        let place = |side: Side, at: f64, length: f64, now: f64| match growth {
            Growth::Panel => (at * side.share()).round(),
            Growth::By(_) => side.place(at, length, now),
        };
        Rect {
            x: place(self.across, area.x, area.w, w),
            y: place(self.down, area.y, area.h, h),
            w: w.round().max(1.0),
            h: h.round().max(1.0),
        }
    }

    fn boxed(self, item: &Item, area: &Rect, growth: Growth) -> Object {
        let now = self.area(area, growth);
        let (across, down) = self.shares(growth);
        let mut set = Object::new();
        if let Some(it) = &item.transform {
            let moved = Transform {
                x: it.x.map(|_| now.x),
                y: it.y.map(|_| now.y),
                w: it.w.map(|_| now.w),
                h: it.h.map(|_| now.h),
                radius: it.radius.map(|it| (it * across.min(down)).round()),
                ..it.clone()
            };
            set.extend([transform_field(moved)]);
        }
        if let Some(keys) = item.keys.as_ref().filter(|keys| !keys.is_empty()) {
            let place = |x: f64, y: f64| self.area(&Rect { x, y, ..*area }, growth);
            let keys = keys.iter().map(|key| Keyframe {
                x: key.x.map(|x| place(x, area.y).x),
                y: key.y.map(|y| place(area.x, y).y),
                mask_x: key.mask_x.map(|it| (it * across).round()),
                mask_y: key.mask_y.map(|it| (it * down).round()),
                mask_w: key.mask_w.map(|it| (it * across).round()),
                mask_h: key.mask_h.map(|it| (it * down).round()),
                ..key.clone()
            });
            set.extend([keys_field(keys.collect())]);
        }
        if let Some(effects) = &item.effects {
            let effects = effects.iter().map(|it| cropped(it, (across, down)));
            let effects = effects.map(|it| it.to_value()).collect();
            set.extend(one("effects", Json::Array(effects)));
        }
        set
    }

    /// A text wraps at its width and is as high as its lines.
    fn text(self, item: &Item) -> Object {
        let mut set = Object::new();
        let moved = |x: Option<f64>, y: Option<f64>, w: Option<f64>| {
            let wide = w.map(|w| {
                let most = self.across.most(x.unwrap_or(0.0), w);
                (w * self.sizes().min(most)).round()
            });
            let x = x.map(|x| match (w, wide) {
                (Some(w), Some(wide)) => self.across.place(x, w, wide),
                _ => (x * self.across.share()).round(),
            });
            (x, y.map(|y| (y * self.down.share()).round()), wide)
        };
        let own = item.transform.clone().unwrap_or_else(Transform::new);
        if item.transform.is_some() {
            let (x, y, w) = moved(own.x, own.y, own.w);
            let h = own.h.map(|h| (h * self.sizes()).round());
            set.extend([transform_field(Transform {
                x,
                y,
                w,
                h,
                ..own.clone()
            })]);
        }
        if let Some(keys) = item.keys.as_ref().filter(|keys| !keys.is_empty()) {
            let keys = keys.iter().map(|key| {
                let (x, y, _) = moved(key.x, key.y, own.w);
                Keyframe {
                    x,
                    y,
                    ..key.clone()
                }
            });
            set.extend([keys_field(keys.collect())]);
        }
        if let Some(style) = &item.style {
            set.extend(one("style", self.style(style).to_value()));
        }
        set
    }

    fn style(self, style: &Object) -> Object {
        let mut style = style.clone();
        if let Some(size) = style.get("size").and_then(|it| it.as_f64()) {
            let size = (size * self.sizes()).round().max(1.0);
            style.insert("size".into(), size.into());
        }
        let stroke = style.get_mut("stroke").and_then(|it| it.as_object_mut());
        if let Some((stroke, width)) =
            stroke.and_then(|it| it.get("width")?.as_f64().map(|width| (it, width)))
        {
            let width = (width * self.sizes() * 100.0).round() / 100.0;
            stroke.insert("width".into(), width.into());
        }
        style
    }
}

/// A crop counts in pixels of the box.
fn cropped(effect: &ModuleUse, (across, down): (f64, f64)) -> ModuleUse {
    let mut effect = effect.clone();
    let params = effect.params.as_mut();
    if let Some(params) = params.filter(|_| effect.module == CROP.module) {
        for (key, share) in [("x", across), ("y", down), ("w", across), ("h", down)] {
            if let Some(now) = params.get(key).and_then(Json::as_f64) {
                params.insert(key.into(), (now * share).round().to_value());
            }
        }
    }
    effect
}

struct Boxed<'a> {
    clip: &'a Clip,
    area: Rect,
    growth: Growth,
}

impl Boxed<'_> {
    fn is_seen_with(&self, other: &Self) -> bool {
        self.clip.start < other.clip.end() && other.clip.start < self.clip.end()
    }
}

fn overlap(one: &Rect, other: &Rect) -> bool {
    let share = |at: f64, length: f64, other: f64, other_length: f64| {
        (at + length).min(other + other_length) - at.max(other)
    };
    share(one.x, one.w, other.x, other.w) > 1.0 && share(one.y, one.h, other.y, other.h) > 1.0
}

/// Boxes side by side stay side by side: those that would grow into each other keep their share of
/// the canvas.
fn keep_apart(change: Change, boxes: &mut [Boxed]) {
    let small = Growth::By(change.smallest());
    let grown: Vec<Rect> = boxes
        .iter()
        .map(|it| change.area(&it.area, it.growth))
        .collect();
    for first in 0..boxes.len() {
        for second in first + 1..boxes.len() {
            let (one, other) = (&boxes[first], &boxes[second]);
            let is_new = one.is_seen_with(other)
                && !overlap(&one.area, &other.area)
                && overlap(&grown[first], &grown[second]);
            for index in [first, second] {
                if is_new && boxes[index].growth != Growth::Panel {
                    boxes[index].growth = small;
                }
            }
        }
    }
}

fn boxes_of(board: &Board, change: Change) -> Vec<Boxed<'_>> {
    let clips = board.clips().map(|(_, clip)| clip);
    let has_box = |clip: &&Clip| {
        !matches!(clip.item.item_type, ItemType::Audio | ItemType::Text) && has_place(&clip.item)
    };
    let boxed = clips.filter(has_box).map(|clip| {
        let shown = resting_box(board, clip);
        let growth = change.growth(&shown.area, shown.fit);
        Boxed {
            clip,
            area: shown.area,
            growth,
        }
    });
    boxed.collect()
}

fn changed(clip: &Clip, mut set: Object) -> Option<Op> {
    let now = clip.item.to_value();
    set.retain(|key, value| now.get(key) != Some(value));
    (!set.is_empty()).then(|| UpdateItem::new(clip.item.id.clone(), set).into())
}

/// An end card that was made for a wide picture gets the size for this one.
fn sized(item: &Item, canvas: &Canvas) -> Option<(String, Json)> {
    let size = usual_scale(item.component.as_deref()?, canvas)?;
    let mut props = item.props.clone().unwrap_or_default();
    if props.contains_key("size") {
        return None;
    }
    props.insert("size".into(), size.to_value());
    Some(("props".into(), Json::Object(props)))
}

/// Moves the texts that would hang over an edge of the new canvas into it.
fn moved_in(board: &Board, plan: &Plan, texts: &[&Clip], change: Change) -> Vec<Op> {
    let Some(made) = plan.made(board) else {
        return Vec::new();
    };
    let items = made.project().tracks.iter().flat_map(|track| &track.items);
    let moved = items.filter_map(|item| {
        let clip = texts.iter().find(|clip| clip.item.id == item.id)?;
        let middle = clip.start + (clip.duration / 2.0).floor();
        let own = item.transform.as_ref()?;
        let area = outline_of(&made, middle, &item.id)?.area;
        let past = |side: Side, at: f64, length: f64| {
            let margin = side.margins.1;
            (at + length - (side.to - margin)).min(at - margin).max(0.0)
        };
        let free = |property| !is_keyed(item, property);
        let left = past(change.across, area.x, area.w);
        let up = past(change.down, area.y, area.h);
        let x = own.x.filter(|_| left > 0.0 && free(KeyProperty::X));
        let y = own.y.filter(|_| up > 0.0 && free(KeyProperty::Y));
        (x.is_some() || y.is_some()).then(|| {
            let transform = Transform {
                x: x.map(|x| (x - left).floor()).or(own.x),
                y: y.map(|y| (y - up).floor()).or(own.y),
                ..own.clone()
            };
            let set = [transform_field(transform)].into_iter().collect();
            UpdateItem::new(item.id.clone(), set).into()
        })
    });
    moved.collect()
}

/// What lies on the canvas goes along with its new shape, as easy to read as it was, unless every
/// place is to stay.
pub fn resize_canvas(board: &Board, (width, height): (f64, f64), keeps_places: bool) -> Plan {
    let project = &board.project;
    let now = &project.canvas;
    let next = Canvas {
        width: canvas_side(width),
        height: canvas_side(height),
        ..now.clone()
    };
    if (next.width, next.height) == (now.width, now.height) {
        return Plan::default();
    }
    let summary = format!("Canvas {} × {}", next.width, next.height);
    let mut plan = set_project(project, one("canvas", next.to_value()), summary);
    if keeps_places {
        return plan;
    }
    let change = Change::new(now, &next, project.theme.as_ref());
    let mut boxes = boxes_of(board, change);
    keep_apart(change, &mut boxes);
    plan.ops.extend(boxes.iter().filter_map(|it| {
        let mut set = change.boxed(&it.clip.item, &it.area, it.growth);
        set.extend(sized(&it.clip.item, &next));
        changed(it.clip, set)
    }));
    let clips = board.clips().map(|(_, clip)| clip);
    let texts: Vec<&Clip> = clips
        .filter(|clip| clip.item.item_type == ItemType::Text)
        .collect();
    let moved = texts
        .iter()
        .filter_map(|clip| changed(clip, change.text(&clip.item)));
    plan.ops.extend(moved);
    let plan = with_whole_words_in(board, plan, texts.iter().map(|clip| clip.id().to_string()));
    let moved_in = moved_in(board, &plan, &texts, change);
    let mut plan = plan;
    plan.ops.extend(moved_in);
    plan
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::super::board::tests::board;
    use super::*;

    #[test]
    fn a_new_shape_takes_along_what_lies_on_the_canvas() {
        let board = board(
            json!([{ "id": "main", "kind": "video", "role": "main", "name": "Main",
            "items": [
                { "id": "whole", "type": "clip", "media": "m", "in": 0, "duration": 30,
                  "transform": { "x": 0, "y": 0, "w": 1920, "h": 1080 } },
                { "id": "small", "type": "clip", "media": "m", "in": 0, "duration": 30,
                  "transform": { "x": 1440, "y": 0, "w": 480, "h": 270 } },
                { "id": "half", "type": "clip", "media": "m", "in": 0, "duration": 30,
                  "transform": { "x": -180, "y": 0, "w": 980, "h": 1080, "fit": "cover" } },
            ] }]),
        );
        let made = |keeps| {
            let plan = resize_canvas(&board, (1080.0, 1920.0), keeps);
            let made = board.desk().draft(&plan.ops).unwrap();
            let items = &made.tracks[0].items;
            let place = |index: usize| {
                let it = items[index].transform.clone().unwrap();
                (it.x.unwrap(), it.y.unwrap(), it.w.unwrap(), it.h.unwrap())
            };
            [place(0), place(1), place(2)]
        };
        let along = [
            (0.0, 0.0, 1080.0, 1920.0),
            (600.0, 105.0, 480.0, 270.0),
            (-101.0, 0.0, 551.0, 1920.0),
        ];
        assert_eq!(made(false), along);
        let kept = [
            (0.0, 0.0, 1920.0, 1080.0),
            (1440.0, 0.0, 480.0, 270.0),
            (-180.0, 0.0, 980.0, 1080.0),
        ];
        assert_eq!(made(true), kept);
        assert_eq!(resize_canvas(&board, (1919.6, 1080.0), false).ops, []);
    }
}
