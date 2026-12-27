//! Which frames of a film the critic is shown and Uncut compares: those around its changes, and the
//! rest now and then.

use std::ops::Range;

use uncut_compat::number::round;
use uncut_protocol::agent::{Storyboard, StoryboardBeat};

use super::cast::Cast;
use super::intent::Intent;
use super::motion::LEAST_JUMP;
use super::picture::{Look, difference};
use crate::hosts::Sample;
use crate::js::patterns_in_any_case;

const MOST_WORDS: usize = 4;
const MOST_STRIPS: usize = 6;
const STRIP_FRAMES: i64 = 6;
/// Seconds between the frames of a strip.
const STRIP_STEP: f64 = 1.0 / 12.0;
const MOST_SCANNED: i64 = 240;
/// Frames that are scanned on each side of a change.
const AROUND: i64 = 5;
/// Seconds between two frames of the rest at most.
const SAMPLED: f64 = 0.15;

/// Changes that are looked at again frame by frame, the frames that may take, and how far apart in
/// seconds two samples may be for it.
const MOST_CLOSER: usize = 16;
const MOST_CLOSER_FRAMES: usize = 200;
const WIDEST_GAP: f64 = 0.5;

/// Every frame of these is compared at its full size, from so many seconds after a change on.
const MOST_RUNS: usize = 3;
const RUN_FRAMES: i64 = 16;
const RUN_AFTER: f64 = 0.1;

patterns_in_any_case! {
    DROP = r"\bdrop\b";
    QUOTED = "\"([^\"]{1,80})\"|“([^”]{1,80})”|«([^»]{1,80})»";
}

/// A moment where the picture is expected to change.
#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub frame: i64,
    pub label: String,
}

fn is_drop(beat: &StoryboardBeat) -> bool {
    DROP.is_match(&beat.title)
        || beat
            .sound
            .as_deref()
            .is_some_and(|sound| DROP.is_match(sound))
}

/// The words in quotes that a shot of the storyboard shows.
pub fn promised_words(beat: &StoryboardBeat) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for text in [&beat.title, &beat.entry, &beat.exit] {
        for found in QUOTED.captures_iter(text) {
            let quoted = (1..=3).find_map(|group| found.get(group));
            let quoted = quoted.map_or("", |quoted| quoted.as_str()).trim();
            let is_said = quoted.chars().any(char::is_alphanumeric);
            if is_said && words.iter().all(|known| known != quoted) {
                words.push(quoted.to_string());
            }
        }
    }
    words.truncate(MOST_WORDS);
    words
}

/// The frame of the shot that lands on the drop of the music.
pub fn drop_of(storyboard: Option<&Storyboard>, part: &Range<i64>, fps: f64) -> Option<i64> {
    let beat = storyboard?.beats.iter().find(|beat| is_drop(beat))?;
    let frame = part.start + round(beat.start * fps) as i64;
    part.contains(&frame).then_some(frame)
}

/// The beginnings of the shots, or a moment every 2 seconds. The first, the last and the drop always.
pub fn anchors(storyboard: Option<&Storyboard>, part: &Range<i64>, fps: f64) -> Vec<Anchor> {
    let beats = storyboard.iter().flat_map(|storyboard| &storyboard.beats);
    let beats = beats.enumerate().map(|(number, beat)| Anchor {
        frame: part.start + round(beat.start * fps) as i64,
        label: format!("shot {} {}", number + 1, beat.title),
    });
    let mut all: Vec<_> = beats.filter(|it| part.contains(&it.frame)).collect();
    if all.is_empty() {
        let every = (round(2.0 * fps) as usize).max(1);
        let frames = part.clone().step_by(every);
        all.extend(frames.map(|frame| Anchor {
            frame,
            label: "a moment".to_string(),
        }));
    }
    all.sort_by_key(|it| it.frame);
    all.dedup_by_key(|it| it.frame);
    let last = all.len().saturating_sub(1);
    if all.len() <= MOST_STRIPS {
        return all;
    }
    let picked = (0..MOST_STRIPS).map(|place| place * last / (MOST_STRIPS - 1));
    let mut picked: Vec<_> = picked.collect();
    let drop = drop_of(storyboard, part, fps);
    let drop = drop.and_then(|frame| all.iter().position(|it| it.frame == frame));
    if let Some(drop) = drop.filter(|drop| !picked.contains(drop)) {
        let inner = picked[1..MOST_STRIPS - 1].iter_mut();
        let nearest = inner.min_by_key(|place| place.abs_diff(drop));
        nearest.into_iter().for_each(|place| *place = drop);
    }
    picked.into_iter().map(|place| all[place].clone()).collect()
}

/// The frames of the row around each moment: two before it, the rest from it on.
pub fn strips(anchors: &[Anchor], part: &Range<i64>, fps: f64) -> Vec<(String, Vec<i64>)> {
    let step = (round(STRIP_STEP * fps) as i64).max(1);
    let strip = |anchor: &Anchor| {
        let first = (anchor.frame - 2 * step).min(part.end - 1 - (STRIP_FRAMES - 1) * step);
        let first = first.max(part.start);
        let frames = (0..STRIP_FRAMES).map(|place| first + place * step);
        let frames = frames.filter(|frame| part.contains(frame)).collect();
        (anchor.label.clone(), frames)
    };
    anchors.iter().map(strip).collect()
}

/// Every frame of a short film. Otherwise those around the changes, and the rest now and then.
pub fn scan_frames(anchors: &[Anchor], part: &Range<i64>, fps: f64) -> Vec<i64> {
    let length = part.end - part.start;
    if length <= MOST_SCANNED {
        return part.clone().collect();
    }
    let mut frames = vec![part.start, part.start + 1, part.end - 2, part.end - 1];
    let around = |anchor: &Anchor| anchor.frame - AROUND..=anchor.frame + AROUND;
    frames.extend(anchors.iter().flat_map(around));
    let left = (MOST_SCANNED - frames.len() as i64).max(8);
    let every = (round(SAMPLED * fps) as i64).max(length / left + 1);
    frames.extend(part.clone().step_by(every as usize));
    frames.retain(|frame| part.contains(frame));
    frames.sort_unstable();
    frames.dedup();
    frames
}

/// The frames that say exactly where an empty stretch begins and ends, and where a film that never
/// cuts jumps: those between two samples of which one has it and the other doesn't.
pub fn closer_frames(
    samples: &[Sample],
    width: usize,
    part: &Range<i64>,
    fps: f64,
    intent: Intent,
    cast: &Cast,
) -> Vec<i64> {
    let widest = round(WIDEST_GAP * fps) as i64;
    let is_blank: Vec<_> = samples
        .iter()
        .map(|it| it.is_empty(width) || it.is_thin(width))
        .collect();
    let mut gaps: Vec<(f64, Range<i64>)> = Vec::new();
    for (at, two) in samples.windows(2).enumerate() {
        let (from, to) = (two[0].frame, two[1].frame);
        if !(2..=widest).contains(&(to - from)) {
            continue;
        }
        if is_blank[at] != is_blank[at + 1] {
            gaps.push((1.0, from..to + 1));
        } else if intent.is_one_take && !cast.cuts_within(from..to + 1) {
            let change = difference(&two[0], &two[1]);
            if change >= LEAST_JUMP {
                gaps.push((change, from - 2..to + 3));
            }
        }
    }
    gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
    let known = |frame: &i64| samples.binary_search_by_key(frame, |it| it.frame).is_ok();
    let mut frames: Vec<_> = gaps
        .into_iter()
        .take(MOST_CLOSER)
        .flat_map(|(_, frames)| frames)
        .filter(|frame| part.contains(frame) && !known(frame))
        .take(MOST_CLOSER_FRAMES)
        .collect();
    frames.sort_unstable();
    frames.dedup();
    frames
}

/// Runs of frames in which something of a graphic comes to rest, where words may shake by a pixel.
pub fn runs(
    anchors: &[Anchor],
    samples: &[Sample],
    part: &Range<i64>,
    fps: f64,
    cast: &Cast,
) -> Vec<Range<i64>> {
    let moves = |run: &Range<i64>| {
        let shown = samples.iter().filter(|it| run.contains(&it.frame));
        let shown: Vec<_> = shown.collect();
        shown.len() < 2 || shown.windows(2).any(|two| two[0].grey != two[1].grey)
    };
    let run = |anchor: &Anchor| {
        let first = anchor.frame + round(RUN_AFTER * fps) as i64;
        first..(first + RUN_FRAMES).min(part.end)
    };
    let all = anchors.iter().map(run);
    let all = all.filter(|run| run.end - run.start > 2 && cast.has_graphic(run) && moves(run));
    let all: Vec<_> = all.collect();
    let count = all.len();
    let is_picked = |place: usize| {
        count <= MOST_RUNS || place * MOST_RUNS / count != (place + 1) * MOST_RUNS / count
    };
    let picked = all
        .into_iter()
        .enumerate()
        .filter(|(place, _)| is_picked(*place));
    picked.map(|(_, run)| run).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_long_film_is_scanned_around_its_changes() {
        let part = 0..3000;
        let anchors = anchors(None, &part, 30.0);
        assert_eq!((anchors.len(), anchors[0].frame), (MOST_STRIPS, 0));
        let frames = scan_frames(&anchors, &part, 30.0);
        assert!(frames.len() <= 250 && frames.is_sorted());
        let around = anchors[2].frame - AROUND..=anchors[2].frame + AROUND;
        assert!(around.into_iter().all(|frame| frames.contains(&frame)));
        let strips = strips(&anchors, &part, 30.0);
        assert!(strips.iter().all(|(_, frames)| frames.len() == 6));
        assert_eq!(strips[5].1.last(), Some(&2949));
    }

    #[test]
    fn the_drop_always_has_its_strip() {
        let beat = |at: usize| {
            let title = if at == 5 { "The drop" } else { "A shot" };
            json!({ "start": at, "end": at + 1, "title": title })
        };
        let beats: Vec<_> = (0..12).map(beat).collect();
        let storyboard = crate::plan::storyboard(&json!({ "beats": beats })).unwrap();
        let anchors = anchors(Some(&storyboard), &(0..360), 30.0);
        let frames: Vec<_> = anchors.iter().map(|it| it.frame).collect();
        assert_eq!((frames.len(), frames.contains(&150)), (MOST_STRIPS, true));
        assert!(frames.is_sorted());
    }
}
