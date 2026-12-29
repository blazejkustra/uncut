//! A graphic drawn over the film times its beats to the footage. When an edit only takes footage
//! away, the graphic loses the same stretch of its own time.

use std::collections::HashSet;
use std::sync::Arc;

use indexmap::IndexMap;
use uncut_compat::number::{round, to_fixed};
use uncut_model::{
    Frame, Id, Item, ItemType, JsonField, MediaKind, Op, Project, Skip, TimedModule, Track,
};

use super::desk::{Desk, Spot};
use super::fields::Fields;
use crate::arrange::named_item;
use crate::edit::{apply_unchecked, graphic_frame, keys_without};
use crate::source::media_of;

/// Frames that an edit took out of the timeline before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemovedSpan {
    pub at: Frame,
    pub frames: Frame,
}

/// A graphic that lost some of its own time with the footage.
#[derive(Clone, Debug, PartialEq)]
pub struct RetimedGraphic {
    pub id: Id,
    pub src: String,
    pub frames: Frame,
    pub cuts: usize,
    /// The first cut, on the timeline after the edit.
    pub at: Frame,
}

/// An edit with the ops that re-time graphics.
#[derive(Clone, Debug, PartialEq)]
pub struct Retimed {
    pub ops: Vec<Op>,
    pub graphics: Vec<RetimedGraphic>,
}

/// A stretch of the timeline before that is still there, `shift` frames earlier.
struct Kept {
    from: Frame,
    to: Frame,
    shift: Frame,
}

fn plays_a_time(project: &Project, item: &Item) -> bool {
    if item.item_type == ItemType::Graphic {
        return true;
    }
    if item.media.as_ref().is_none_or(String::is_empty) {
        return item.in_frame.is_some();
    }
    media_of(project, item).is_none_or(|media| media.kind != MediaKind::Image)
}

/// The part of the old item that the new one shows, when it plays the same at the same speed.
fn kept_part(project: &Project, old: &Spot, now: &Spot) -> Option<Kept> {
    let (old_item, item) = (old.item, now.item);
    let speed = |item: &Item| item.speed.unwrap_or(1.0);
    let is_plain = |item: &Item| item.speed_keys.is_none() && item.reverse != Some(true);
    let is_same_source = old_item.item_type == item.item_type
        && old_item.media == item.media
        && speed(old_item) == speed(item);
    if !is_same_source || !is_plain(old_item) || !is_plain(item) {
        return None;
    }
    if !plays_a_time(project, item) {
        let is_whole = old_item.id == item.id && old_item.duration == item.duration;
        return is_whole.then(|| Kept {
            from: old.start,
            to: old.end(),
            shift: old.start - now.start,
        });
    }
    let in_of = |item: &Item| item.in_frame.unwrap_or(0.0);
    let offset = round((in_of(item) - in_of(old_item)) / speed(item));
    if offset < 0.0 || offset + item.duration > old_item.duration {
        return None;
    }
    let from = old.start + offset;
    Some(Kept {
        from,
        to: from + item.duration,
        shift: from - now.start,
    })
}

/// What an edit cut out of the main track. None when it did anything but take frames away.
pub fn removed_spans(before: &Desk, after: &Desk) -> Option<Vec<RemovedSpan>> {
    let old: Vec<_> = before.spots_on(before.main_lane()?).collect();
    let new: Vec<_> = after.spots_on(after.main_lane()?).collect();
    let project = after.project();
    let mut kept = Vec::new();
    for now in &new {
        let same = old.iter().find(|old| old.item.id == now.item.id);
        let is_played = plays_a_time(project, now.item);
        let part = match same {
            Some(old) => kept_part(project, old, now),
            None if is_played => {
                let mut candidates = old.iter().filter(|old| old.item.media == now.item.media);
                candidates.find_map(|old| kept_part(project, old, now))
            }
            None => None,
        };
        match part {
            Some(part) => kept.push(part),
            None if same.is_none() || is_played => return None,
            None => {}
        }
    }
    let end_of = |spots: &[Spot]| spots.last().map_or(0.0, Spot::end);
    let old_end = end_of(&old);
    kept.sort_by(|one, other| one.from.total_cmp(&other.from));
    kept.push(Kept {
        from: old_end,
        to: old_end,
        shift: old_end - end_of(&new),
    });
    spans_between(&kept)
}

fn spans_between(kept: &[Kept]) -> Option<Vec<RemovedSpan>> {
    let mut spans = Vec::new();
    let (mut covered, mut shift) = (0.0, 0.0);
    for part in kept {
        if part.from < covered || part.shift < shift {
            return None;
        }
        let frames = part.shift - shift;
        if frames > 0.0 {
            if covered + frames > part.from {
                return None;
            }
            let at = part.from - frames;
            spans.push(RemovedSpan { at, frames });
        }
        covered = part.to;
        shift = part.shift;
    }
    Some(spans)
}

fn removed_before(spans: &[RemovedSpan], frame: Frame) -> Frame {
    let removed = |span: &RemovedSpan| f64::max(0.0, f64::min(frame - span.at, span.frames));
    spans.iter().map(removed).sum()
}

/// Takes the spans out of a graphic. None when none of them falls in it, or nothing would be left.
fn retime(
    spot: &Spot,
    start: Frame,
    spans: &[RemovedSpan],
    fps: f64,
) -> Option<(Op, RetimedGraphic)> {
    let item = spot.item;
    let local = spans.iter().map(|span| {
        let from = f64::max(0.0, span.at - start);
        (from, f64::min(item.duration, span.at + span.frames - start))
    });
    let local: Vec<_> = local.filter(|(from, to)| to > from).collect();
    let removed: Frame = local.iter().map(|(from, to)| to - from).sum();
    if removed == 0.0 || removed >= item.duration {
        return None;
    }

    let is_kept = |frame: &Frame| !local.iter().any(|(from, to)| (from..to).contains(&frame));
    let frames = (0..item.duration as u64).map(|frame| frame as Frame);
    let times: Vec<_> = frames
        .filter(is_kept)
        .map(|frame| graphic_frame(item, frame))
        .collect();
    let jumps = times.windows(2).zip(1_u32..);
    let skips = jumps.filter_map(|(pair, at)| {
        let frames = pair[1] - pair[0] - 1.0;
        (frames > 0.0).then(|| Skip::new(Frame::from(at), frames))
    });
    let skips: Vec<_> = skips.collect();
    let duration = times.len() as Frame;
    let new_start = start - removed_before(spans, start);

    let mut fields = Fields::new()
        .number("start", new_start)
        .number("duration", duration);
    fields = if times[0] > 0.0 || item.in_frame.is_some() {
        fields.number("in", times[0])
    } else {
        fields.null("in")
    };
    fields = or_null(fields, "skips", skips);
    if let Some(keys) = &item.keys {
        let mut keys = keys.clone();
        let mut length = item.duration;
        for (from, to) in local.iter().rev() {
            keys = keys_without(&keys, (*from, *to), fps, length);
            length -= to - from;
        }
        fields = or_null(fields, "keys", keys);
    }
    if let Some(animation) = &item.animation {
        let slots = animation.iter().map(|(slot, animation)| {
            let duration = animation.duration.min(duration);
            let animation = TimedModule {
                duration,
                ..animation.clone()
            };
            (slot.clone(), animation)
        });
        let slots: IndexMap<_, _> = slots.collect();
        fields = fields.value("animation", slots.to_value());
    }
    let retimed = RetimedGraphic {
        id: item.id.clone(),
        src: item.src.clone().unwrap_or_default(),
        frames: removed,
        cuts: local.len(),
        at: new_start + local[0].0,
    };
    Some((fields.update(&item.id), retimed))
}

fn or_null<T: JsonField>(fields: Fields, key: &str, list: Vec<T>) -> Fields {
    if list.is_empty() {
        fields.null(key)
    } else {
        fields.value(key, list.to_value())
    }
}

/// The ids an op names: of the items it changes and those it brings.
fn named(op: &Op) -> impl Iterator<Item = &str> {
    let brought = match op {
        Op::InsertItem(op) => op.item.get("id").and_then(|id| id.as_str()),
        Op::SplitItem(op) => Some(op.new_id.as_str()),
        _ => None,
    };
    named_item(op).into_iter().chain(brought)
}

/// The ops with those that take the footage's lost stretches out of the graphics over it. Locked
/// and linked graphics, and those the ops change themselves, are left alone.
pub fn with_graphic_retime(project: &Arc<Project>, ops: Vec<Op>) -> Retimed {
    let retimed = retimed_graphics(project, &ops).unwrap_or_default();
    let (extra, graphics): (Vec<_>, Vec<_>) = retimed.into_iter().unzip();
    let mut ops = ops;
    ops.extend(extra);
    Retimed { ops, graphics }
}

fn retimed_graphics(project: &Arc<Project>, ops: &[Op]) -> Option<Vec<(Op, RetimedGraphic)>> {
    let has_graphic = |track: &Arc<Track>| {
        let mut items = track.items.iter();
        !track.is_main() && items.any(|item| item.item_type == ItemType::Graphic)
    };
    if !project.tracks.iter().any(has_graphic) {
        return None;
    }
    let after = Desk::new(apply_unchecked(project, ops).ok()?);
    let before = Desk::new(Arc::clone(project));
    let spans = removed_spans(&before, &after)?;
    let touched: HashSet<_> = ops.iter().flat_map(named).collect();
    let named_text = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
    let may_change = |spot: &Spot| {
        let item = spot.item;
        !spot.is_main()
            && !spot.is_locked()
            && item.item_type == ItemType::Graphic
            && !named_text(&item.linked_to)
            && !named_text(&item.link)
            && !touched.contains(item.id.as_str())
    };
    let graphics = after.spots().filter(may_change).filter_map(|spot| {
        let start = before.find(&spot.item.id)?.start;
        retime(&spot, start, &spans, project.canvas.fps)
    });
    Some(graphics.collect())
}

/// A sentence for each re-timed graphic, for the agent that made the edit.
pub fn retime_notes(graphics: &[RetimedGraphic], fps: f64) -> Vec<String> {
    graphics.iter().map(|graphic| note(graphic, fps)).collect()
}

fn note(graphic: &RetimedGraphic, fps: f64) -> String {
    let seconds = |frames: Frame| format!("{} s", to_fixed(round(frames / fps * 10.0) / 10.0, 1));
    let later = match graphic.cuts {
        0 | 1 => String::new(),
        2 => " and 1 later cut".to_owned(),
        cuts => format!(" and {} later cuts", cuts - 1),
    };
    format!(
        "{} ({}): {} of its own time went with the footage at {}{later} (its skips), so its later beats and keys still land on the footage. Don't shift its render(t) times by hand.",
        graphic.id,
        graphic.src,
        seconds(graphic.frames),
        seconds(graphic.at),
    )
}
