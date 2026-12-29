//! Where a long recording is split into phrases, each of which is heard on its own: a model that
//! starts to repeat itself can't spoil more than one.

use uncut_compat::number::round;

use crate::loudness::{LEVEL_RATE, to_millisecond};

/// A longer recording is heard phrase by phrase. In seconds.
pub(crate) const PHRASES_FROM: f64 = 15.0;

/// Quiet for this long ends a phrase.
const LEAST_GAP: f64 = 0.5;
/// A shorter phrase joins the one next to it, unless that is further away than `MOST_JOINED_GAP`.
const LEAST_PHRASE: f64 = 1.5;
const MOST_JOINED_GAP: f64 = 1.5;
/// A longer one is split where it's quietest. whisper hears 30 s at once.
const MOST_PHRASE: f64 = 20.0;
/// How much sound around a phrase is kept, at most half the way to the next.
const PAD: f64 = 0.25;
/// A click or a breath has less voice than this.
const LEAST_VOICE: f64 = 0.3;

fn windows(seconds: f64) -> usize {
    round(seconds * LEVEL_RATE as f64) as usize
}

/// From one moment to another, in seconds of the recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub start: f64,
    pub end: f64,
}

impl Span {
    pub fn length(self) -> f64 {
        self.end - self.start
    }
}

/// From one level to another, without the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    start: usize,
    end: usize,
}

struct Thresholds {
    /// Louder than the room.
    sound: f64,
    /// About as loud as the voice.
    voice: f64,
}

fn thresholds_of(levels: &[f32]) -> Thresholds {
    let mut sorted = levels.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |percent: f64| {
        let last = sorted.len() as f64 - 1.0;
        let index = round(percent / 100.0 * last).max(0.0) as usize;
        sorted.get(index).copied().map_or(-40.0, f64::from)
    };
    let loud = at(95.0);
    Thresholds {
        sound: (at(10.0) + 8.0).max(loud - 35.0),
        voice: loud - 25.0,
    }
}

/// The parts with sound. Quiet shorter than a gap doesn't end one.
fn loud_parts(levels: &[f32], threshold: f64) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for (index, level) in levels.iter().enumerate() {
        if f64::from(*level) < threshold {
            continue;
        }
        match parts.last_mut() {
            Some(last) if index - last.end < windows(LEAST_GAP) => last.end = index + 1,
            _ => parts.push(Part {
                start: index,
                end: index + 1,
            }),
        }
    }
    parts
}

fn has_voice(levels: &[f32], part: &Part, threshold: f64) -> bool {
    let levels = &levels[part.start..part.end];
    let voiced = levels
        .iter()
        .filter(|level| f64::from(**level) >= threshold);
    voiced.count() >= windows(LEAST_VOICE)
}

/// Joins each short part to the nearer of its neighbours, where the two fit into one phrase.
fn join_short(parts: &mut Vec<Part>, most: usize) {
    let mut index = 0;
    while index < parts.len() {
        let part = parts[index];
        if part.end - part.start >= windows(LEAST_PHRASE) {
            index += 1;
            continue;
        }
        let joined_gap = |first: Part, second: Part| {
            let gap = second.start - first.end;
            let fits = gap <= windows(MOST_JOINED_GAP) && second.end - first.start <= most;
            fits.then_some(gap)
        };
        let before = index
            .checked_sub(1)
            .and_then(|at| joined_gap(parts[at], part));
        let after = parts
            .get(index + 1)
            .and_then(|next| joined_gap(part, *next));
        match (before, after) {
            (Some(before), after) if after.is_none_or(|after| before <= after) => {
                parts[index - 1].end = part.end;
                parts.remove(index);
            }
            (_, Some(_)) => {
                parts[index + 1].start = part.start;
                parts.remove(index);
            }
            _ => index += 1,
        }
    }
}

/// The quietest moment of a part, away from its ends.
fn deepest_dip(levels: &[f32], part: Part, margin: usize) -> usize {
    let half = windows(0.1);
    let mut best = round((part.start + part.end) as f64 / 2.0) as usize;
    let mut lowest = f64::INFINITY;
    for middle in part.start + margin..part.end - margin {
        let first = part.start.max(middle.saturating_sub(half));
        let near = &levels[first..part.end.min(middle + half)];
        let sum: f64 = near.iter().map(|level| f64::from(*level)).sum();
        let level = sum / near.len().max(1) as f64;
        if level < lowest {
            lowest = level;
            best = middle;
        }
    }
    best
}

fn split_long(levels: &[f32], part: Part, most: usize, phrases: &mut Vec<Part>) {
    let length = part.end - part.start;
    if length <= most {
        phrases.push(part);
        return;
    }
    let dip = deepest_dip(levels, part, windows(LEAST_PHRASE).min(length / 4));
    split_long(levels, Part { end: dip, ..part }, most, phrases);
    split_long(levels, Part { start: dip, ..part }, most, phrases);
}

/// The phrases of a recording, from its level every 10 ms.
pub(super) fn phrases_in(levels: &[f32]) -> Vec<Span> {
    let thresholds = thresholds_of(levels);
    let most = windows(MOST_PHRASE) - 2 * windows(PAD);
    let mut parts = loud_parts(levels, thresholds.sound);
    parts.retain(|part| has_voice(levels, part, thresholds.voice));
    join_short(&mut parts, most);
    let mut phrases = Vec::new();
    for part in parts {
        split_long(levels, part, most, &mut phrases);
    }

    let seconds = |window: usize| to_millisecond(window as f64 / LEVEL_RATE as f64);
    let room = |first: Option<&Part>, second: Option<&Part>| {
        let gap = first
            .zip(second)
            .map(|(first, second)| second.start - first.end);
        gap.map_or(windows(PAD), |gap| windows(PAD).min(gap / 2))
    };
    phrases
        .iter()
        .enumerate()
        .map(|(index, phrase)| {
            let previous = index.checked_sub(1).and_then(|at| phrases.get(at));
            let before = room(previous, Some(phrase));
            let after = room(Some(phrase), phrases.get(index + 1));
            Span {
                start: seconds(phrase.start.saturating_sub(before)),
                end: seconds(levels.len().min(phrase.end + after)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Levels from (seconds, dB).
    fn levels(parts: &[(f64, f32)]) -> Vec<f32> {
        let part = |(seconds, level): &(f64, f32)| vec![*level; windows(*seconds)];
        parts.iter().flat_map(part).collect()
    }

    #[test]
    fn quiet_ends_a_phrase_and_a_click_isnt_one() {
        let sound = levels(&[
            (1.0, -70.0),
            (4.0, -20.0),
            (1.0, -70.0),
            (0.1, -20.0),
            (1.0, -70.0),
            (3.0, -22.0),
            (0.2, -70.0),
            (2.0, -22.0),
        ]);
        let span = |start, end| Span { start, end };
        assert_eq!(phrases_in(&sound), [span(0.75, 5.25), span(6.85, 12.3)]);
        assert_eq!(phrases_in(&[]), []);
    }

    #[test]
    fn a_short_phrase_joins_and_a_long_one_is_split_at_its_dip() {
        let joined = levels(&[(3.0, -20.0), (0.6, -70.0), (0.8, -20.0), (2.0, -70.0)]);
        assert_eq!(phrases_in(&joined).len(), 1);
        let long = levels(&[(12.0, -20.0), (0.3, -40.0), (15.0, -20.0), (5.0, -70.0)]);
        let phrases = phrases_in(&long);
        assert_eq!(phrases.len(), 2);
        assert!((phrases[0].end - 12.15).abs() < 0.1, "{phrases:?}");
        assert_eq!(phrases[0].end, phrases[1].start);
    }
}
