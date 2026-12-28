//! Texts and captions, as easy to read as before and inside the margins.

use uncut_model::{
    Canvas, Item, ItemType, JsonField as _, Keyframe, Object, Op, Project, Theme, Transform,
    UpdateItem,
};

use super::side::{Change, Side};
use super::stage::{Clip, Stage};
use super::{TextRuler, changed, whole_words};
use crate::Timeline;
use crate::captions::{automatic_line_length, caption_box, caption_height};
use crate::clip_box::Rect;
use crate::plan::item_box::{keys_field, keys_of, transform_field};
use crate::text::TextPlacement;

/// Between two texts that would lie on each other, as a share of the shorter side.
const APART: f64 = 0.015;
/// What of a style is as large as the letters are, in pixels.
const LENGTHS: [(&str, &[&str]); 3] = [
    ("stroke", &["width"]),
    ("shadow", &["x", "y", "blur"]),
    ("background", &["padding", "radius"]),
];
/// A text this close to the middle was put there, as a share of the side.
const NEAR_MIDDLE: f64 = 0.005;

fn style(by: f64, style: &Object) -> Object {
    let mut style = style.clone();
    if let Some(size) = style.get("size").and_then(|it| it.as_f64()) {
        let size = (size * by).round().max(1.0);
        style.insert("size".into(), size.into());
    }
    for (part, lengths) in LENGTHS {
        let Some(part) = style.get_mut(part).and_then(|it| it.as_object_mut()) else {
            continue;
        };
        for length in lengths {
            if let Some(own) = part.get(*length).and_then(|it| it.as_f64()) {
                let own = (own * by * 100.0).round() / 100.0;
                part.insert((*length).into(), own.into());
            }
        }
    }
    style
}

/// A text wraps at its width and is as high as its lines.
fn resized(change: Change, item: &Item) -> Object {
    let mut set = Object::new();
    let (across, down) = (change.across, change.down);
    let moved = |x: Option<f64>, y: Option<f64>, w: Option<f64>| {
        let wide = w.map(|w| {
            let most = across.most(x.unwrap_or(0.0), w);
            (w * change.sizes().min(most)).round()
        });
        let x = x.map(|x| match (w, wide) {
            (Some(w), Some(wide)) => across.place(x, w, wide).round(),
            _ => (x * across.share()).round(),
        });
        (x, y.map(|y| (y * down.share()).round()), wide)
    };
    let own = item.transform.clone().unwrap_or_else(Transform::new);
    if item.transform.is_some() {
        let (x, y, w) = moved(own.x, own.y, own.w);
        let h = own.h.map(|h| (h * change.sizes()).round());
        set.extend([transform_field(Transform {
            x,
            y,
            w,
            h,
            ..own.clone()
        })]);
    }
    if !keys_of(item).is_empty() {
        let keys = keys_of(item).iter().map(|key| {
            let (x, y, _) = moved(key.x, key.y, own.w);
            Keyframe {
                x,
                y,
                ..key.clone()
            }
        });
        set.extend([keys_field(keys.collect())]);
    }
    if let Some(own) = &item.style {
        set.insert("style".into(), style(change.sizes(), own).to_value());
    }
    set
}

/// The item with the numbers of its look as its own.
fn with_place(item: &Item, canvas: &Canvas, theme: Option<&Theme>) -> Item {
    let place = TextPlacement::new(item.transform.as_ref(), item.style.as_ref(), canvas, theme);
    let own = item.transform.clone().unwrap_or_else(Transform::new);
    Item {
        transform: Some(Transform {
            x: Some(place.x.round()),
            y: Some(place.y.round()),
            w: place.w.map(f64::round),
            ..own
        }),
        ..item.clone()
    }
}

/// The item with its place and the places of its keys moved.
fn shifted(item: &Item, (across, down): (f64, f64)) -> Object {
    let own = item.transform.clone().unwrap_or_else(Transform::new);
    let keys = keys_of(item).iter().map(|key| Keyframe {
        x: key.x.map(|x| x + across),
        y: key.y.map(|y| y + down),
        ..key.clone()
    });
    let mut set = Object::from_iter([transform_field(Transform {
        x: own.x.map(|x| x + across),
        y: own.y.map(|y| y + down),
        ..own
    })]);
    if !keys_of(item).is_empty() {
        set.extend([keys_field(keys.collect())]);
    }
    set
}

/// How far a side of a text has to go back to lie between the margins.
fn way_in(side: Side, at: f64, length: f64) -> f64 {
    let (start, end) = side.free();
    let past = (at + length - end).min(at - start).max(0.0);
    -past.ceil()
}

/// Where a text without a width starts. One in the middle stays there, and so does the middle of
/// centred lines.
fn aligned(side: Side, item: &Item, was: Rect, now: Rect) -> f64 {
    let has_place = |it: &Transform| it.x.is_some() && it.w.is_none();
    let is_in_the_middle = (was.middle().0 - side.from / 2.0).abs() < side.from * NEAR_MIDDLE;
    let style = item.style.as_ref();
    let is_centred = style.and_then(|it| it.get("align")?.as_str()) == Some("center");
    if item.transform.as_ref().is_some_and(has_place) && (is_in_the_middle || is_centred) {
        return side.place(was.x, was.w, now.w);
    }
    now.x
}

fn middle_of(clip: &Clip) -> f64 {
    clip.start + (clip.duration / 2.0).floor()
}

/// Texts without a width that would go on past the margin get the one they had, or all there is.
fn narrowed(
    stage: &Stage,
    ops: &[Op],
    texts: &[&Clip],
    change: Change,
    ruler: &mut dyn TextRuler,
) -> Vec<Op> {
    let Some(made) = made(stage, ops) else {
        return Vec::new();
    };
    let before = Timeline::new(&stage.project);
    let (start, end) = change.across.free();
    let items = made.project().tracks.iter().flat_map(|track| &track.items);
    let narrowed = items.filter_map(|item| {
        let clip = texts.iter().find(|it| it.item.id == item.id)?;
        let own = item.transform.clone().filter(|own| own.w.is_none())?;
        let (was, now) = (area_of(ruler, &before, clip)?, area_of(ruler, &made, clip)?);
        let is_past = change.across.holds(was.x, was.w) && now.x + now.w > end;
        let wide = (was.w * change.sizes()).ceil() + 1.0;
        let set = transform_field(Transform {
            w: Some(wide.min((end - start).floor())),
            ..own
        });
        is_past.then(|| UpdateItem::new(item.id.clone(), Object::from_iter([set])).into())
    });
    narrowed.collect()
}

struct Laid<'a> {
    clip: &'a Clip,
    before: Rect,
    now: Rect,
    /// Captions belong to the whole film, so the others make room for them.
    is_fixed: bool,
}

impl Laid<'_> {
    fn is_with(&self, other: &Self) -> bool {
        self.clip.start < other.clip.end() && other.clip.start < self.clip.end()
    }

    fn lies_under(&self, other: &Self) -> bool {
        self.before.y >= other.before.y + other.before.h - 1.0
    }

    fn lies_on(&self, other: &Self) -> bool {
        let shared = self.now.cut_to(&other.now);
        shared.w > 1.0 && shared.h > 1.0
    }
}

fn made(stage: &Stage, ops: &[Op]) -> Option<Timeline> {
    stage.after(ops).map(|project| Timeline::new(&project))
}

fn area_of(ruler: &mut dyn TextRuler, timeline: &Timeline, clip: &Clip) -> Option<Rect> {
    ruler.area(timeline, middle_of(clip), clip.id())
}

/// Texts one above the other stay so when one of them has more lines now.
fn put_apart(laid: &mut [Laid], change: Change) {
    let gap = change.across.to.min(change.down.to) * APART;
    laid.sort_by(|one, other| one.before.y.total_cmp(&other.before.y));
    for index in 1..laid.len() {
        let (above, rest) = laid.split_at_mut(index);
        let own = &mut rest[0];
        if own.is_fixed {
            continue;
        }
        for other in above.iter() {
            if own.is_with(other) && own.lies_under(other) && own.lies_on(other) {
                own.now.y = other.now.y + other.now.h + gap;
            }
        }
    }
    let end = change.down.free().1;
    for index in (0..laid.len()).rev() {
        let (rest, below) = laid.split_at_mut(index + 1);
        let own = &mut rest[index];
        if own.is_fixed {
            continue;
        }
        if own.before.y + own.before.h <= change.down.from {
            own.now.y = own.now.y.min(end - own.now.h);
        }
        for other in below.iter() {
            if own.is_with(other) && other.lies_under(own) && own.lies_on(other) {
                own.now.y = other.now.y - own.now.h - gap;
            }
        }
    }
}

fn captions_laid<'a>(stage: &'a Stage, made: &Timeline) -> Vec<Laid<'a>> {
    let place = |project: &Project, id: &str| {
        let mut items = project.tracks.iter().flat_map(|track| &track.items);
        let item = items.find(|it| it.id == id)?;
        let at = caption_box(item, &project.canvas, project.theme.as_ref());
        Some(Rect {
            x: at.x,
            y: at.y,
            w: at.w.unwrap_or(project.canvas.width - at.x),
            h: at.height,
        })
    };
    let captions = stage
        .clips
        .iter()
        .filter(|clip| clip.item.item_type == ItemType::Captions);
    let laid = captions.filter_map(|clip| {
        Some(Laid {
            clip,
            before: place(&stage.project, clip.id())?,
            now: place(made.project(), clip.id())?,
            is_fixed: true,
        })
    });
    laid.collect()
}

/// The texts moved between the margins and off each other, as they are laid out now.
fn settled(
    stage: &Stage,
    ops: &[Op],
    texts: &[&Clip],
    change: Change,
    ruler: &mut dyn TextRuler,
) -> Vec<Op> {
    let Some(made) = made(stage, ops) else {
        return Vec::new();
    };
    let before = Timeline::new(&stage.project);
    let now = texts.iter().filter_map(|clip| {
        let (was, area) = (area_of(ruler, &before, clip)?, area_of(ruler, &made, clip)?);
        let way = |side: Side, was: (f64, f64), now: (f64, f64)| match side.holds(was.0, was.1) {
            true => way_in(side, now.0, now.1),
            false => 0.0,
        };
        let x = aligned(change.across, &clip.item, was, area);
        let across = x - area.x + way(change.across, (was.x, was.w), (x, area.w));
        let down = way(change.down, (was.y, was.h), (area.y, area.h));
        let laid = Laid {
            clip,
            before: was,
            now: Rect {
                x: area.x + across,
                y: area.y + down,
                ..area
            },
            is_fixed: false,
        };
        Some((laid, area))
    });
    let (mut laid, areas): (Vec<Laid>, Vec<Rect>) = now.unzip();
    let areas: Vec<(&str, Rect)> = laid.iter().map(|it| it.clip.id()).zip(areas).collect();
    laid.extend(captions_laid(stage, &made));
    put_apart(&mut laid, change);
    let project = made.project();
    let items = project.tracks.iter().flat_map(|track| &track.items);
    let moved = items.filter_map(|item| {
        let to = laid.iter().find(|it| it.clip.item.id == item.id)?;
        let (_, from) = areas.iter().find(|(id, _)| *id == item.id)?;
        let way = ((to.now.x - from.x).round(), (to.now.y - from.y).round());
        let item = with_place(item, &project.canvas, project.theme.as_ref());
        let is_moved = way != (0.0, 0.0);
        is_moved.then(|| UpdateItem::new(item.id.clone(), shifted(&item, way)).into())
    });
    moved.collect()
}

/// Captions hang from the lower edge of their block, so the whole block goes to its new place.
fn captions(
    change: Change,
    item: &Item,
    (from, to): (&Canvas, &Canvas),
    theme: Option<&Theme>,
) -> Object {
    let before = caption_box(item, from, theme);
    let (across, down) = (change.across, change.down);
    let mut now = item.clone();
    let by = caption_height(to) / caption_height(from);
    now.style = item.style.as_ref().map(|own| style(by, own));
    if let Some(own) = &mut now.transform {
        let most = across.most(before.x, own.w.unwrap_or(1.0));
        own.w = own.w.map(|w| (w * change.sizes().min(most)).round());
    }
    let after = caption_box(&now, to, theme);
    let widths = before.w.zip(after.w);
    let beside = |x: f64| match widths {
        Some((was, now)) => across.place(x, was, now).round(),
        None => (x * across.share()).round(),
    };
    let under = |y: f64| down.place(y, before.height, after.height).round();
    if let Some(own) = &mut now.transform {
        (own.x, own.y) = (own.x.map(beside), own.y.map(under));
    }
    let keys = keys_of(item).iter().map(|key| Keyframe {
        x: key.x.map(beside),
        y: key.y.map(under),
        ..key.clone()
    });
    now.keys = item.keys.is_some().then(|| keys.collect());
    let most = automatic_line_length(&now, to, theme);
    if let Some(lines) = &mut now.lines {
        lines.max_chars = lines.max_chars.map(|own| own.min(most));
    }
    let mut set = now.to_value().as_object().cloned().unwrap_or_default();
    set.retain(|key, _| ["transform", "style", "keys", "lines"].contains(&key.as_str()));
    set
}

/// The ops of a new shape with what becomes of the texts and the captions after them.
pub(super) fn with_words(
    stage: &Stage,
    mut ops: Vec<Op>,
    change: Change,
    next: &Canvas,
    ruler: &mut dyn TextRuler,
) -> Vec<Op> {
    let project = &stage.project;
    let of_type = |wanted: ItemType| {
        let clips = stage.clips.iter();
        clips.filter(move |clip| clip.item.item_type == wanted)
    };
    let texts: Vec<&Clip> = of_type(ItemType::Text).collect();
    let moved = texts
        .iter()
        .filter_map(|clip| changed(clip, resized(change, &clip.item)));
    ops.extend(moved);
    let canvases = (&project.canvas, next);
    ops.extend(of_type(ItemType::Captions).filter_map(|clip| {
        let set = captions(change, &clip.item, canvases, project.theme.as_ref());
        changed(clip, set)
    }));
    ops.extend(narrowed(stage, &ops, &texts, change, ruler));
    if let Some(made) = made(stage, &ops) {
        let ids = texts.iter().map(|clip| clip.id());
        ops.extend(whole_words(&made, ids, ruler));
    }
    ops.extend(settled(stage, &ops, &texts, change, ruler));
    ops
}
