//! What `media_analyze` and `beat_grid` say of the beats.

use serde_json::{Value, json};
use uncut_compat::number::round;

use super::shape::{Fields, Frames, Range, Toward, list_in, number_in, to_hundredth};
use crate::beats::bars_of;

/// Without a range.
const FIRST_BEATS: usize = 32;
/// With one.
const MOST_BEATS: usize = 400;
const MOST_ONSETS: usize = 200;

const MOST_GRID_BEATS: usize = 400;
const MOST_GRID_BARS: usize = 120;
const MOST_HITS: usize = 24;
const STRONG: f64 = 0.6;
const BEATS_IN_BAR: usize = 4;

pub(super) const NOTE: &str = "tempo (bpm) and beats found from the sound's onsets on this Mac. confidence 0–1 is how clear the pulse is (above about 0.5: a steady beat; under 0.15 there's none to speak of and bpm is null). Beat frames are project frames of the media, the frame nearest each beat (use them as in): a clip of this media at timeline frame S with in I hits a beat b at S + (b − I) (at speed 1). beatFrames is the gap between beats in frames. Without range only the first beats come back; pass range (project frames of the media) for the beats and onsets inside it. Onsets are every hit (drums, notes), strength 0–1.";

const GRID_NOTE: &str = "Timeline frames. Put cuts and state changes on beats, big moments (the reveal, the logo, the end card) on downbeats, and start a whoosh or hit sound 1 to 2 frames before the frame it hits. off is how far the beat is from your frame (move it by that). drop is the downbeat where the kick and bass step up (rise: how many times louder the 2 bars after it are than the 2 before; else where the onsets get 1.5 times busier), null on an even track: land the reveal there.";

fn beat_length(bpm: f64, fps: f64) -> f64 {
    to_hundredth(60.0 / bpm * fps)
}

pub(super) fn beats(
    result: &Value,
    is_cached: bool,
    frames: Frames,
    range: Option<(Range, &Value)>,
) -> Value {
    let told = Fields::done(is_cached);
    if result["hasAudio"] != true {
        let note = "This media has no sound, so there are no beats.";
        return told.with("hasAudio", false).with("note", note).into();
    }
    let onsets = list_in(result, "onsets");
    let told = told
        .with("hasAudio", true)
        .maybe("seconds", result.get("seconds").cloned())
        .with("bpm", result["bpm"].clone())
        .with("confidence", number_in(result, "confidence"));
    let beats = list_in(result, "beats").iter().filter_map(Value::as_f64);
    let beats: Vec<_> = beats
        .map(|seconds| (frames.at(seconds, Toward::Nearest), seconds))
        .collect();
    let bpm = result["bpm"].as_f64();
    let (Some(bpm), Some(first), Some(last)) = (bpm, beats.first(), beats.last()) else {
        let note =
            "No steady beat found (speech, ambience or silence), so there are no beats to cut to.";
        return told
            .with("beatCount", 0)
            .with("onsetCount", onsets.len())
            .with("note", note)
            .into();
    };
    let beat = |(frame, seconds): &(f64, f64)| json!({ "frame": frame, "seconds": seconds });
    told.with("beatCount", beats.len())
        .with("beatFrames", beat_length(bpm, frames.fps))
        .with("firstBeat", beat(first))
        .with("lastBeat", beat(last))
        .with("beats", told_beats(&beats, range))
        .with("onsetCount", onsets.len())
        .maybe(
            "onsets",
            range.map(|(range, _)| told_onsets(onsets, frames, range)),
        )
        .into()
}

fn is_between(frame: f64, range: Range) -> bool {
    frame >= range.start && frame < range.end
}

fn told_beats(beats: &[(f64, f64)], range: Option<(Range, &Value)>) -> Fields {
    let is_in = |frame: f64| range.is_none_or(|(range, _)| is_between(frame, range));
    let listed: Vec<_> = beats.iter().filter(|(frame, _)| is_in(*frame)).collect();
    let most = range.map_or(FIRST_BEATS, |_| MOST_BEATS);
    let shown = &listed[..listed.len().min(most)];
    let truncated = (listed.len() > most).then(|| match range {
        Some(_) => format!(
            "Only the first {most} of {} in the range; narrow the range for the rest.",
            listed.len()
        ),
        None => format!(
            "The first {most} of {}; pass range for the others.",
            beats.len()
        ),
    });
    Fields::new()
        .maybe("range", range.map(|(_, asked)| asked.clone()))
        .maybe("count", range.map(|_| listed.len()))
        .with(
            "frames",
            shown.iter().map(|(frame, _)| *frame).collect::<Value>(),
        )
        .with(
            "seconds",
            shown.iter().map(|(_, seconds)| *seconds).collect::<Value>(),
        )
        .maybe("truncated", truncated)
}

fn told_onsets(onsets: &[Value], frames: Frames, range: Range) -> Fields {
    let hits = onsets.iter().map(|onset| {
        let frame = frames.at(number_in(onset, "t"), Toward::Nearest);
        (frame, onset)
    });
    let hits: Vec<_> = hits
        .filter(|(frame, _)| is_between(*frame, range))
        .collect();
    let count = hits.len();
    let list = hits.iter().take(MOST_ONSETS).map(|(frame, onset)| {
        json!({ "frame": frame, "seconds": onset["t"], "strength": onset["strength"] })
    });
    let truncated = (count > MOST_ONSETS).then(|| {
        format!("Only the first {MOST_ONSETS} of {count}; narrow the range for the rest.")
    });
    Fields::new()
        .with("count", count)
        .with("list", list.collect::<Value>())
        .maybe("truncated", truncated)
}

/// The sound on the timeline whose beats are asked for.
pub(super) struct Played {
    pub item: String,
    pub start: f64,
    /// The first frame of the media that plays.
    pub first: f64,
    pub duration: f64,
    pub speed: f64,
}

impl Played {
    fn frame_of(&self, seconds: f64, fps: f64) -> f64 {
        let speed = if self.speed == 0.0 { 1.0 } else { self.speed };
        round(self.start + (seconds * fps - self.first) / speed)
    }

    fn plays(&self, frame: f64) -> bool {
        frame >= self.start && frame < self.start + self.duration
    }
}

/// The nearest of some frames. The first of two that are as near.
fn nearest(frames: &[f64], to: f64) -> Option<f64> {
    let nearer = |best: f64, frame: f64| {
        if (frame - to).abs() < (best - to).abs() {
            frame
        } else {
            best
        }
    };
    frames.iter().copied().reduce(nearer)
}

/// The beats, bars and hits of a sound in frames of the timeline.
pub(super) fn grid(
    result: &Value,
    played: &Played,
    fps: f64,
    range: Option<Range>,
    snap: &[f64],
) -> Value {
    let is_in =
        |frame: f64| played.plays(frame) && range.is_none_or(|range| is_between(frame, range));
    let bars = bars_of(result);
    let all = list_in(result, "beats").iter().filter_map(Value::as_f64);
    let all: Vec<_> = all.map(|seconds| played.frame_of(seconds, fps)).collect();
    let mut beats = all.clone();
    beats.retain(|frame| is_in(*frame));
    let downbeats = all.iter().copied().skip(bars.first).step_by(BEATS_IN_BAR);
    let downbeats: Vec<_> = downbeats.filter(|frame| is_in(*frame)).collect();
    let drop = bars.drop.map(|drop| {
        let frame = played.frame_of(drop.seconds, fps);
        (frame, drop.rise)
    });
    let drop = drop.filter(|(frame, _)| played.plays(*frame));
    let snaps: Vec<_> = snap
        .iter()
        .map(|frame| told_snap(*frame, &beats, &downbeats))
        .collect();
    let bpm = result["bpm"].as_f64();
    Fields::new()
        .with("item", played.item.as_str())
        .with("bpm", bpm)
        .with("confidence", number_in(result, "confidence"))
        .with("beatFrames", bpm.map(|bpm| beat_length(bpm, fps)))
        .with("beats", &beats[..beats.len().min(MOST_GRID_BEATS)])
        .with(
            "downbeats",
            &downbeats[..downbeats.len().min(MOST_GRID_BARS)],
        )
        .with(
            "hits",
            hits(result, |seconds| played.frame_of(seconds, fps), is_in),
        )
        .with(
            "drop",
            drop.map(|(frame, rise)| json!({ "frame": frame, "rise": rise })),
        )
        .maybe("snaps", (!snaps.is_empty()).then_some(snaps))
        .with("note", GRID_NOTE)
        .into()
}

/// The strongest onsets, in their order.
fn hits(result: &Value, frame_of: impl Fn(f64) -> f64, is_in: impl Fn(f64) -> bool) -> Value {
    let onsets = list_in(result, "onsets").iter();
    let mut hits: Vec<_> = onsets
        .map(|onset| {
            let strength = to_hundredth(number_in(onset, "strength"));
            (frame_of(number_in(onset, "t")), strength)
        })
        .filter(|(frame, strength)| is_in(*frame) && *strength >= STRONG)
        .collect();
    hits.sort_by(|a, b| b.1.total_cmp(&a.1));
    hits.truncate(MOST_HITS);
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let hits = hits.iter();
    hits.map(|(frame, strength)| json!({ "frame": frame, "strength": strength }))
        .collect()
}

fn told_snap(frame: f64, beats: &[f64], downbeats: &[f64]) -> Value {
    let beat = nearest(beats, frame);
    Fields::new()
        .with("frame", frame)
        .maybe("beat", beat)
        .maybe("off", beat.map(|beat| beat - frame))
        .maybe("downbeat", nearest(downbeats, frame))
        .into()
}
