use indexmap::IndexMap;
use uncut_compat::number::{self, round};
use uncut_model::{
    Edge, Frame, GainKey, Item, ItemType, Keyframe, Media, Skip, SpeedKey, TimedModule,
};

use super::cut_keys::with_cut_key;
use super::draft::{Halt, Part, refuse};
use crate::sound::GainCurve;

/// How far below a whole frame the sum of a speed ramp may end.
const RAMP_SLACK: f64 = 1e-9;

/// What cutting an item asks of its project.
#[derive(Clone, Copy)]
pub(super) struct Cutter<'a> {
    pub media: &'a [Part<Media>],
    pub fps: f64,
}

impl Cutter<'_> {
    /// Whether the item plays from a moment of something. A still doesn't.
    fn has_moment(&self, item: &Item) -> bool {
        if matches!(item.item_type, ItemType::Graphic | ItemType::Sequence) {
            return true;
        }
        let Some(id) = media_id(item) else {
            return item.in_frame.is_some();
        };
        let media = self.media.iter().find(|media| media.id() == id);
        !media.is_some_and(Part::is_image)
    }

    /// The in point that lies `frames` later, for a part of `rest` frames. In between two frames of
    /// the media it is the nearer one, unless the part would then play past the media's end.
    fn moment_after(&self, item: &Item, frames: Frame, rest: Frame) -> Frame {
        let near = in_of(item) + whole_source_frames(item, frames);
        let is_past = |length: Frame| near + item.source_frames(rest) > length;
        if item.speed_curve().is_none() && self.length_for(item).is_some_and(is_past) {
            return in_of(item) + (item.source_frames(frames) + RAMP_SLACK).floor();
        }
        near
    }

    /// The length of the media, when the item can run out of it.
    fn length_for(&self, item: &Item) -> Option<Frame> {
        let id = media_id(item).filter(|_| item.loops != Some(true) && !item.is_held())?;
        let media = self.media.iter().find(|media| media.id() == id)?;
        media.length()
    }

    /// Takes frames off one end of an item, or gives it some back when negative.
    pub fn trim(&self, item: &mut Item, edge: Edge, frames: Frame) -> Result<(), Halt> {
        if item.duration - frames < 1.0 {
            let frames = number::to_text(frames);
            return refuse(format!(
                "Trimming {frames} frames would leave \"{}\" empty",
                item.id
            ));
        }
        let whole = item.duration;
        item.duration -= frames;
        match edge {
            Edge::Start => self.trim_start(item, frames, whole)?,
            Edge::End => self.trim_end(item, whole),
        }
        if item.keys.as_ref().is_some_and(Vec::is_empty) {
            item.keys = None;
        }
        Ok(())
    }

    fn trim_start(&self, item: &mut Item, frames: Frame, whole: Frame) -> Result<(), Halt> {
        if item.item_type == ItemType::Graphic {
            let moment = if frames > 0.0 {
                graphic_frame(item, frames)
            } else {
                let speed = item.speed.unwrap_or(1.0);
                f64::max(0.0, in_of(item) + round(frames * speed))
            };
            if moment > 0.0 || item.in_frame.is_some() {
                item.in_frame = Some(moment);
            }
            if let Some(skips) = item.skips.take() {
                item.skips = skips_from(&skips, frames);
            }
        } else if self.has_moment(item) {
            item.in_frame = Some(self.moment_after(item, frames, item.duration));
        }
        if let Some(keys) = &item.speed_keys {
            item.speed_keys = Some(speed_keys_within(moved(keys, frames), item.duration));
        }
        if let Some(start) = &mut item.start {
            *start += frames;
        }
        if item.in_frame.is_some_and(|frame| frame < 0.0) {
            return refuse(format!(
                "\"{}\" can't extend before the start of its media",
                item.id
            ));
        }
        if let Some(keys) = &item.keys {
            let keys = if frames > 0.0 {
                keys_from(&with_cut_key(keys, frames, self.fps, whole), frames)
            } else {
                moved(keys, frames)
            };
            item.keys = Some(keys);
        }
        if let Some(keys) = item.gain_keys.as_ref().filter(|keys| !keys.is_empty()) {
            let mut kept = keys_from(keys, frames);
            let has_first = kept.iter().any(|key| key.frame == 0.0);
            if !has_first && kept.len() < keys.len() {
                let level = GainCurve::new(Some(keys)).at(frames);
                kept.insert(0, GainKey::new(0.0, level));
            }
            item.gain_keys = Some(kept);
        }
        Ok(())
    }

    fn trim_end(&self, item: &mut Item, whole: Frame) {
        let duration = item.duration;
        if let Some(keys) = item.speed_keys.take() {
            item.speed_keys = Some(speed_keys_within(keys, duration));
        }
        if let Some(keys) = &item.keys
            && keys.iter().any(|key| key.frame > duration)
        {
            item.keys = Some(keys_to(
                with_cut_key(keys, duration, self.fps, whole),
                duration,
            ));
        }
        if item
            .gain_keys
            .iter()
            .flatten()
            .any(|key| key.frame > duration)
        {
            let keys = item.gain_keys.take().unwrap_or_default();
            item.gain_keys = filled(keys_to(with_cut_level(keys, duration), duration));
        }
        if let Some(skips) = item.skips.take() {
            item.skips = skips_before(skips, duration);
        }
    }

    /// Plays the media from another frame. Nothing moves on the timeline.
    pub fn slip(&self, item: &mut Item, frames: Frame) -> Result<(), Halt> {
        let is_played = matches!(item.item_type, ItemType::Clip | ItemType::Audio);
        if !is_played || media_id(item).is_none() || !self.has_moment(item) {
            return refuse(format!(
                "\"{}\" has no media time to slip: only clips and sounds with video or audio slip",
                item.id
            ));
        }
        let first = self.moment_after(item, frames, item.duration);
        if first < 0.0 {
            let most = (-item.local_frame(-in_of(item))).floor();
            return refuse(format!(
                "Slipping \"{}\" by {} would start before its media (it can go back {} frames)",
                item.id,
                number::to_text(frames),
                number::to_text(most)
            ));
        }
        item.in_frame = Some(first);
        Ok(())
    }

    /// Parts an item at one of its frames. It keeps the first part, the second is returned.
    pub fn split(&self, item: &mut Item, at: Frame, new_id: &str) -> Result<Item, Halt> {
        if at < 1.0 || at >= item.duration {
            return refuse(format!(
                "Split point {} is outside \"{}\"",
                number::to_text(at),
                item.id
            ));
        }
        let whole = item.duration;
        let mut second = item.clone();
        new_id.clone_into(&mut second.id);
        second.duration = whole - at;
        second.transition_in = None;
        second.gap = None;
        second.fade_in = None;
        second.start = item.start.map(|start| start + at);
        if item.item_type == ItemType::Graphic {
            second.in_frame = Some(graphic_frame(item, at));
        } else if self.has_moment(item) {
            second.in_frame = Some(self.moment_after(item, at, second.duration));
        }
        if let Some(keys) = item.speed_keys.take() {
            second.speed_keys = Some(speed_keys_within(moved(&keys, at), second.duration));
            item.speed_keys = Some(speed_keys_within(keys, at));
        }
        if let Some(skips) = item.skips.take() {
            second.skips = skips_from(&skips, at);
            item.skips = skips_before(skips, at);
        }
        item.duration = at;
        item.fade_out = None;
        item.fade_in = item.fade_in.map(|fade| fade.min(item.duration));
        second.fade_out = second.fade_out.map(|fade| fade.min(second.duration));
        split_animation(item, &mut second);
        if let Some(keys) = item.keys.take() {
            let keys = with_cut_key(&keys, at, self.fps, whole);
            second.keys = filled(keys_from(&keys, at));
            item.keys = filled(keys_to(keys, at));
        }
        if let Some(keys) = item.gain_keys.take() {
            let keys = with_cut_level(keys, at);
            second.gain_keys = filled(keys_from(&keys, at));
            item.gain_keys = filled(keys_to(keys, at));
        }
        Ok(second)
    }
}

fn media_id(item: &Item) -> Option<&str> {
    item.media.as_deref().filter(|id| !id.is_empty())
}

fn in_of(item: &Item) -> Frame {
    item.in_frame.unwrap_or(0.0)
}

/// Whole frames of its media that an item plays in this many of its own. Rounded down on a ramp, so
/// that a part never reads past the end of the whole.
pub(crate) fn whole_source_frames(item: &Item, frames: Frame) -> Frame {
    let played = item.source_frames(frames);
    if item.speed_curve().is_some() {
        (played + RAMP_SLACK).floor()
    } else {
        round(played)
    }
}

/// The frame of its own time a graphic shows at a frame of the item.
pub fn graphic_frame(item: &Item, local: Frame) -> Frame {
    let skips = item.skips.iter().flatten();
    let skipped: Frame = skips
        .filter(|skip| skip.at <= local)
        .map(|skip| skip.frames)
        .sum();
    in_of(item) + local + skipped
}

fn filled<T>(list: Vec<T>) -> Option<Vec<T>> {
    (!list.is_empty()).then_some(list)
}

fn skips_from(skips: &[Skip], from: Frame) -> Option<Vec<Skip>> {
    let later = skips.iter().filter(|skip| skip.at > from);
    let moved = later.map(|skip| Skip {
        at: skip.at - from,
        ..skip.clone()
    });
    filled(moved.collect())
}

fn skips_before(mut skips: Vec<Skip>, end: Frame) -> Option<Vec<Skip>> {
    skips.retain(|skip| skip.at < end);
    filled(skips)
}

/// A key at a frame of its item.
trait Keyed: Clone {
    fn frame(&self) -> Frame;
    fn at(self, frame: Frame) -> Self;
}

macro_rules! keyed {
    ($($key:ident)*) => {
        $(impl Keyed for $key {
            fn frame(&self) -> Frame {
                self.frame
            }

            fn at(self, frame: Frame) -> Self {
                Self { frame, ..self }
            }
        })*
    };
}

keyed! { Keyframe GainKey SpeedKey }

/// The keys counted from another frame.
fn moved<K: Keyed>(keys: &[K], from: Frame) -> Vec<K> {
    let moved = keys.iter().cloned();
    moved
        .map(|key| {
            let frame = key.frame() - from;
            key.at(frame)
        })
        .collect()
}

/// The keys of the part that begins at a frame.
fn keys_from<K: Keyed>(keys: &[K], from: Frame) -> Vec<K> {
    let mut kept = moved(keys, from);
    kept.retain(|key| key.frame() >= 0.0);
    kept
}

/// The keys of the part that ends at a frame.
fn keys_to<K: Keyed>(mut keys: Vec<K>, end: Frame) -> Vec<K> {
    keys.retain(|key| key.frame() <= end);
    keys
}

/// The keys that shape the speed over the item's own frames: those in it and one on each side.
pub(crate) fn speed_keys_within(mut keys: Vec<SpeedKey>, duration: Frame) -> Vec<SpeedKey> {
    keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    let first = keys.partition_point(|key| key.frame < 0.0);
    let end = keys.partition_point(|key| key.frame <= duration);
    keys.truncate(end + 1);
    keys.drain(..first.saturating_sub(1));
    keys
}

/// Volume keys with one at the cut, so that the level doesn't step there.
fn with_cut_level(mut keys: Vec<GainKey>, at: Frame) -> Vec<GainKey> {
    if keys.is_empty() {
        return keys;
    }
    if !keys.iter().any(|key| key.frame == at) {
        let level = GainCurve::new(Some(&keys)).at(at);
        keys.push(GainKey::new(at, level));
    }
    keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    keys
}

/// The first part keeps how the item comes in, the second how it goes out, both what repeats.
fn split_animation(first: &mut Item, second: &mut Item) {
    let Some(mut animation) = first.animation.take() else {
        return;
    };
    let mut slot = |name: &str, duration: Frame| {
        let mut module = animation.shift_remove(name)?;
        module.duration = module.duration.min(duration);
        Some((name.to_owned(), module))
    };
    let repeat = slot("loop", first.duration.min(second.duration));
    let into = slot("in", first.duration);
    let out = slot("out", second.duration);
    first.animation = slots([into, repeat.clone()]);
    second.animation = slots([out, repeat]);
}

type Slot = Option<(String, TimedModule)>;

fn slots(slots: [Slot; 2]) -> Option<IndexMap<String, TimedModule>> {
    let slots: IndexMap<_, _> = slots.into_iter().flatten().collect();
    (!slots.is_empty()).then_some(slots)
}
