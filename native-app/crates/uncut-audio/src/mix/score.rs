use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use uncut_core::source::{ReversedRange, media_of, reversed_range};
use uncut_core::{Audible, DuckCurve, Timeline};
use uncut_model::{Frame, Id, Item, ItemType, ModuleId, Project, Track};

use super::Tape;
use super::voice::Passage;
use crate::RATE;

/// Effects that work on the samples of a track. Ducking is part of the gains.
const SAMPLE_EFFECTS: [&str; 4] = [
    "audio.eq",
    "audio.compressor",
    "audio.voice-enhance",
    "audio.denoise",
];

/// Something a project asks for that the mix can't do yet. It plays without it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The item plays faster or slower like a tape, with another pitch.
    KeptPitch(Id),
    /// The clip is silent for as long as there is no backwards copy of it.
    Reversed(Id),
    Effect {
        track: Id,
        module: ModuleId,
    },
}

/// A timeline with its places in samples.
#[derive(Debug)]
pub struct Score {
    pub timeline: Arc<Timeline>,
    pub ducking: Arc<HashMap<Id, DuckCurve>>,
    samples_per_frame: f64,
    /// The span of each item that is drawn or heard, by when it begins.
    items: Vec<(Id, Range<u64>)>,
    /// Where any of them begins or ends, in order.
    edges: Vec<u64>,
    /// What the backwards copies of the reversed clips hold.
    reversed: HashMap<Id, ReversedRange>,
}

impl Score {
    pub fn new(timeline: Arc<Timeline>, ducking: Arc<HashMap<Id, DuckCurve>>) -> Self {
        let samples_per_frame = f64::from(RATE) / timeline.project().canvas.fps;
        let first_at = |frame: Frame| first_sample_at(frame, samples_per_frame);
        let playing = timeline.items_in(f64::NEG_INFINITY..f64::INFINITY);
        let items: Vec<_> = playing
            .into_iter()
            .filter(|playing| playing.frames.end > 0.0)
            .map(|playing| {
                let span = first_at(playing.frames.start)..first_at(playing.frames.end);
                (playing.item.id.clone(), span)
            })
            .collect();
        let ends = items.iter().flat_map(|(_, span)| [span.start, span.end]);
        let mut edges: Vec<_> = ends.collect();
        edges.sort_unstable();
        edges.dedup();
        Self {
            reversed: reversed_clips(timeline.project()),
            timeline,
            ducking,
            samples_per_frame,
            items,
            edges,
        }
    }

    pub fn project(&self) -> &Project {
        self.timeline.project()
    }

    /// What is heard at a sample, without the muted.
    pub fn heard(&self, sample: u64) -> Vec<Audible> {
        let frame = sample as f64 / self.samples_per_frame;
        let mut heard = self.timeline.audible_at(frame, &self.ducking);
        heard.retain(|audible| {
            let has_copy = self.reversed.contains_key(&audible.item.id);
            !audible.muted && (has_copy || !is_reversed(&audible.item))
        });
        heard
    }

    pub fn tape(&self, item: &Item) -> Option<Tape> {
        Some(Tape {
            media: item.media.clone()?,
            reversed: self.reversed.get(&item.id).copied(),
        })
    }

    /// The stretches of a range in which no item begins or ends.
    pub fn stretches(&self, range: Range<u64>) -> Vec<Range<u64>> {
        let from = self.edges.partition_point(|edge| *edge <= range.start);
        let inside = self.edges[from..].iter().copied();
        let mut stretches = Vec::new();
        let mut start = range.start;
        for edge in inside.take_while(|edge| *edge < range.end) {
            stretches.push(start..edge);
            start = edge;
        }
        stretches.push(start..range.end);
        stretches
    }

    /// The place, for `item`, of the first one that begins after a sample.
    pub fn first_after(&self, sample: u64) -> usize {
        self.items.partition_point(|(_, span)| span.start <= sample)
    }

    /// An item in the order they begin.
    pub fn item(&self, place: usize) -> Option<&(Id, Range<u64>)> {
        self.items.get(place)
    }

    /// Which moments of its media an item plays.
    pub fn passage(&self, item: &Item) -> Option<Passage> {
        let (_, span) = self.items.iter().find(|(id, _)| *id == item.id)?;
        let first = self.heard(span.start);
        let first = first.iter().find(|audible| audible.item.id == item.id)?;
        let speed = item.speed.unwrap_or(1.0);
        let origin = first.source * f64::from(RATE);
        let pass = (item.loops == Some(true)).then(|| self.length(item));
        Some(Passage {
            start: span.start,
            end: span.end,
            origin: origin.round(),
            speed,
            pass: pass.flatten(),
        })
    }

    fn length(&self, item: &Item) -> Option<f64> {
        let frames = media_of(self.project(), item)?.probe.as_ref()?.frames?;
        (frames > 0.0).then(|| (frames * self.samples_per_frame).round())
    }

    pub fn has_sound(&self) -> bool {
        let mut starts = self.items.iter().map(|(_, span)| span.start);
        starts.any(|start| !self.heard(start).is_empty())
    }

    pub fn missing(&self) -> Vec<Missing> {
        let mut missing = Vec::new();
        for track in &self.project().tracks {
            for item in &track.items {
                missing.extend(missing_of_item(item).filter(|_| self.sounds(item)));
            }
            let mut effects = missing_effects(track).peekable();
            if effects.peek().is_some() && track.items.iter().any(|item| self.sounds(item)) {
                missing.extend(effects);
            }
        }
        missing
    }

    fn sounds(&self, item: &Item) -> bool {
        let span = self.items.iter().find(|(id, _)| *id == item.id);
        span.is_some_and(|(_, span)| {
            let frame = span.start as f64 / self.samples_per_frame;
            let heard = self.timeline.audible_at(frame, &self.ducking);
            let mut unmuted = heard.iter().filter(|audible| !audible.muted);
            unmuted.any(|audible| audible.item.id == item.id)
        })
    }
}

/// The first sample at or after a frame. Never before the project's start.
fn first_sample_at(frame: Frame, samples_per_frame: f64) -> u64 {
    let is_reached = |sample: u64| sample as f64 / samples_per_frame >= frame;
    let mut sample = (frame * samples_per_frame).max(0.0).round() as u64;
    while !is_reached(sample) {
        sample += 1;
    }
    while sample > 0 && is_reached(sample - 1) {
        sample -= 1;
    }
    sample
}

fn reversed_clips(project: &Project) -> HashMap<Id, ReversedRange> {
    let mut reversed = HashMap::new();
    for track in &project.tracks {
        for (index, item) in track.items.iter().enumerate() {
            if let Some(range) = reversed_range(project, track, index) {
                reversed.insert(item.id.clone(), range);
            }
        }
    }
    reversed
}

fn is_reversed(item: &Item) -> bool {
    item.reverse == Some(true) && item.item_type == ItemType::Clip
}

fn missing_of_item(item: &Item) -> Option<Missing> {
    if is_reversed(item) {
        return Some(Missing::Reversed(item.id.clone()));
    }
    let keeps_pitch = item.keep_pitch != Some(false);
    let is_changed = (item.speed.unwrap_or(1.0) - 1.0).abs() > 1e-9;
    (is_changed && keeps_pitch).then(|| Missing::KeptPitch(item.id.clone()))
}

fn missing_effects(track: &Track) -> impl Iterator<Item = Missing> + '_ {
    let effects = track.mixer.iter().flat_map(|mixer| mixer.effects.iter());
    let working = effects.flatten().filter(|effect| {
        effect.bypass != Some(true) && SAMPLE_EFFECTS.contains(&effect.module.as_str())
    });
    working.map(|effect| Missing::Effect {
        track: track.id.clone(),
        module: effect.module.clone(),
    })
}
