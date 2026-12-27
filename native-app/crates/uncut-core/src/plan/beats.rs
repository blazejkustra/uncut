use std::collections::HashMap;

use uncut_compat::number::round;
use uncut_model::{Edge, Frame, Id, Item};

use super::desk::{Desk, Spot};
use super::snap::SNAP_PIXELS;
use crate::sound::sound_media;
use crate::source::known_length;

/// Beats closer than this on the screen are neither drawn nor snapped to: every drop would stick
/// to one.
pub const LEAST_BEAT_PIXELS: f64 = 2.0 * SNAP_PIXELS;

/// The seconds of each media at which its beats are.
pub type BeatMap = HashMap<Id, Vec<f64>>;

/// The beats a snap may use, and the zoom.
#[derive(Clone, Copy, Debug)]
pub struct Beats<'a> {
    pub by_media: &'a BeatMap,
    pub pixels_per_frame: f64,
}

impl Beats<'_> {
    fn of(&self, item: &Item) -> Option<&[f64]> {
        let beats = self.by_media.get(item.media.as_ref()?)?;
        Some(beats)
    }
}

impl Desk {
    /// The item's own frames, with a fraction, at which its beats fall. A loop repeats them.
    pub fn beats_in(&self, item: &Item, beats: &[f64]) -> Vec<Frame> {
        if beats.is_empty() || sound_media(self.project(), item).is_none() {
            return Vec::new();
        }
        let fps = self.fps();
        let from = item.in_frame.unwrap_or(0.0);
        let length = self.media_of(item).and_then(known_length);
        let backwards = length.filter(|_| item.is_reversed());
        let local = |frame: Frame| {
            let played = backwards.map_or(frame, |length| length - frame);
            item.local_frame(played - from)
        };
        let is_inside = |local: &Frame| (0.0..item.duration).contains(local);
        let looped = item.loops == Some(true);
        let Some(length) = length.filter(|_| looped) else {
            let locals = beats.iter().map(|beat| local(beat * fps));
            let mut locals: Vec<_> = locals.filter(is_inside).collect();
            if backwards.is_some() {
                locals.reverse();
            }
            return locals;
        };
        let end = from + item.source_span();
        let mut locals = Vec::new();
        let mut base = 0.0;
        while base < end {
            let frames = beats.iter().map(|beat| beat * fps);
            let heard = frames.filter(|frame| *frame < length);
            locals.extend(heard.map(|frame| local(frame + base)).filter(is_inside));
            base += length;
        }
        locals.sort_by(f64::total_cmp);
        locals
    }

    /// The beats of an item as drawn: none when they would be closer than `least_pixels`.
    pub fn visible_beats(&self, item: &Item, beats: &Beats, least_pixels: f64) -> Vec<Frame> {
        let Some(seconds) = beats.of(item) else {
            return Vec::new();
        };
        let locals = self.beats_in(item, seconds);
        let is_crowded = median_gap(&locals) * beats.pixels_per_frame < least_pixels;
        if locals.len() > 1 && is_crowded {
            return Vec::new();
        }
        locals
    }

    /// The frames of the timeline at which the items that `includes` accepts have a beat.
    pub(super) fn beat_targets(
        &self,
        beats: Option<&Beats>,
        includes: impl Fn(&Spot) -> bool,
    ) -> Vec<Frame> {
        let Some(beats) = beats.filter(|beats| !beats.by_media.is_empty()) else {
            return Vec::new();
        };
        let with_beats = |spot: &Spot| beats.of(spot.item).is_some() && includes(spot);
        let frames = self.spots().filter(with_beats).flat_map(|spot| {
            let locals = self.visible_beats(spot.item, beats, LEAST_BEAT_PIXELS);
            let start = spot.start;
            locals.into_iter().map(move |local| round(start + local))
        });
        frames.collect()
    }

    /// The beats of a trimmed item that stay put while its edge moves, as far as its media reaches.
    /// A main clip trimmed at its start keeps its place, so its content moves and none stays.
    pub(super) fn own_trim_beats(
        &self,
        spot: &Spot,
        edge: Edge,
        beats: Option<&Beats>,
    ) -> Vec<Frame> {
        let item = spot.item;
        let moves_content = edge == Edge::Start && spot.is_main();
        let is_even = item.speed_curve().is_none() && !item.is_reversed();
        let Some(beats) =
            beats.filter(|beats| beats.of(item).is_some() && !moves_content && is_even)
        else {
            return Vec::new();
        };
        let speed = item.speed.unwrap_or(1.0);
        let from = item.in_frame.unwrap_or(0.0);
        let length = self.media_of(item).and_then(known_length);
        let reach = match length.filter(|_| item.loops != Some(true)) {
            Some(length) => f64::max(item.duration, ((length - from) / speed).floor()),
            None => item.duration * 2.0,
        };
        let mut whole = Item::clone(item);
        let mut base = spot.start;
        if edge == Edge::End {
            whole.duration = reach;
        } else {
            whole.in_frame = Some(0.0);
            whole.duration = item.duration + from / speed;
            base -= from / speed;
        }
        let locals = self.visible_beats(&whole, beats, LEAST_BEAT_PIXELS);
        locals
            .into_iter()
            .map(|local| round(base + local))
            .collect()
    }
}

/// 0 for fewer than two values.
fn median_gap(frames: &[Frame]) -> Frame {
    let mut gaps: Vec<_> = frames.windows(2).map(|pair| pair[1] - pair[0]).collect();
    gaps.sort_by(f64::total_cmp);
    gaps.get(gaps.len() / 2).copied().unwrap_or(0.0)
}
