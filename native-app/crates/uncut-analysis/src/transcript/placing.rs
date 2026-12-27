//! Where words lie in the sound. The model's attention says a moment inside each word, and the
//! sound between two such moments says where one ends and the next starts.

use std::f64::consts::PI;

use uncut_core::transcript::Quiet;

use super::speech::Word;
use crate::loudness::{each_sample, to_millisecond};

const SAMPLE_RATE: f64 = 16_000.0;
/// Levels a second, each of twice its length.
const RATE: f64 = 200.0;
const HOP: usize = 80;
/// Hum and rumble below this say nothing of speech.
const LOWEST_PITCH: f64 = 80.0;

/// Quiet this long, in levels, is a gap between words.
const GAP: usize = 20;
/// Between two words even this much is one. The stop inside a consonant is shorter.
const LEAST_GAP: usize = 12;
/// What is quiet is told from this much sound around it.
const AROUND: usize = 300;
const QUIET_SHARE: f64 = 0.05;
const LOUD_SHARE: f64 = 0.95;
/// Speech is at most this much quieter in one part of a recording than in the whole.
const QUIETER_SPEECH_DB: f64 = 10.0;
const ABOVE_FLOOR_DB: f64 = 6.0;
const SHARE_OF_RANGE: f64 = 0.22;
const MOST_BELOW_PEAK_DB: f64 = 32.0;
const LEAST_BELOW_PEAK_DB: f64 = 8.0;

/// How far before its moment the first word is looked for, and the last one after it.
const REACH: usize = 200;
/// The length of a word before or after its moment, where the sound never gets quiet.
const UNHEARD_EDGE: usize = 40;
/// Moments further apart than this have more than two words' sound between them.
const FAR_APART: usize = 300;
/// The moment of a word lies this far into it, by how much of it is left.
const LEFT_AFTER_MOMENT: f64 = 0.25;
const GONE_BEFORE_MOMENT: f64 = 0.72;
/// A dip of so many dB is worth going so many levels away from where the lengths put the edge.
const DIP_DB: f64 = 8.0;
const DRIFT: f64 = 6.0;

/// The words in order, each between moments inside it. False when a word has no moment.
pub(super) fn place(words: &mut [Word], samples: &[u8]) -> bool {
    let levels = SpeechLevels::of(samples);
    let Some(mut moments) = levels.moments_of(words) else {
        return false;
    };
    settle(&mut moments);
    let (Some(first), Some(last)) = (moments.first(), moments.last()) else {
        return true;
    };
    let (start, is_quiet_before) = levels.start_before(first.0);
    let (end, is_quiet_after) = levels.end_after(last.1);
    words[0].start = seconds(start);
    words[0].quiet.before = is_quiet_before;
    for index in 1..words.len() {
        let letters = (letters_in(&words[index - 1]), letters_in(&words[index]));
        let edge = levels.edge_between(moments[index - 1].1, moments[index].0, letters);
        words[index - 1].end = seconds(edge.end);
        words[index - 1].quiet.after = edge.is_quiet;
        words[index].start = seconds(edge.start);
        words[index].quiet.before = edge.is_quiet;
    }
    if let Some(word) = words.last_mut() {
        word.end = seconds(end);
        word.quiet = Quiet {
            after: is_quiet_after,
            ..word.quiet
        };
    }
    true
}

fn seconds(level: usize) -> f64 {
    to_millisecond(level as f64 / RATE)
}

fn letters_in(word: &Word) -> f64 {
    let letters = word.text.chars().filter(|letter| letter.is_alphanumeric());
    letters.count().max(1) as f64
}

/// The model may put a word's moment before that of the word it follows.
fn settle(moments: &mut [(usize, usize)]) {
    let mut last = 0;
    for (first, end) in moments {
        *first = (*first).max(last);
        *end = (*end).max(*first);
        last = *end;
    }
}

/// The level that a share of them lies below.
fn level_above(levels: &[f64], share: f64) -> f64 {
    let mut sorted = levels.to_vec();
    sorted.sort_by(f64::total_cmp);
    let place = (sorted.len().saturating_sub(1) as f64 * share).round() as usize;
    sorted.get(place).copied().unwrap_or(f64::NEG_INFINITY)
}

struct Edge {
    end: usize,
    start: usize,
    is_quiet: bool,
}

struct SpeechLevels {
    db: Vec<f64>,
    /// The loud parts of the whole recording.
    peak: f64,
}

impl SpeechLevels {
    fn of(samples: &[u8]) -> Self {
        let mut filter = LowCut::new();
        let mut power = Vec::with_capacity(samples.len() / 2);
        each_sample(samples, &mut None, |sample| {
            let heard = filter.pass(f64::from(sample) / 32768.0);
            power.push(heard * heard);
        });
        let level = |index: usize| {
            let first = (index * HOP).saturating_sub(HOP / 2);
            let window = &power[first..(index * HOP + HOP * 3 / 2).min(power.len())];
            10.0 * (window.iter().sum::<f64>() / (2 * HOP) as f64 + 1e-10).log10()
        };
        let db: Vec<f64> = (0..power.len() / HOP).map(level).collect();
        let peak = level_above(&db, LOUD_SHARE);
        Self { db, peak }
    }

    fn moments_of(&self, words: &[Word]) -> Option<Vec<(usize, usize)>> {
        let last = self.db.len().checked_sub(1)?;
        let level = |moment: f64| ((moment * RATE).max(0.0) as usize).min(last);
        let moments = words.iter().map(|word| {
            let (first, end) = word.moments?;
            Some((level(first), level(end)))
        });
        moments.collect()
    }

    /// What is quieter than this between two levels isn't speech.
    fn quiet_level(&self, from: usize, to: usize) -> f64 {
        let around = from.saturating_sub(AROUND)..(to + AROUND).min(self.db.len());
        let floor = level_above(&self.db[around.clone()], QUIET_SHARE);
        let peak = level_above(&self.db[around], LOUD_SHARE).max(self.peak - QUIETER_SPEECH_DB);
        (floor + ABOVE_FLOOR_DB)
            .max(floor + SHARE_OF_RANGE * (peak - floor))
            .max(peak - MOST_BELOW_PEAK_DB)
            .min(peak - LEAST_BELOW_PEAK_DB)
    }

    /// The stretches of quiet from one level to another.
    fn quiets(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        let quiet = self.quiet_level(from, to);
        let mut at = from;
        let runs = self.db[from..to].chunk_by(|a, b| (*a < quiet) == (*b < quiet));
        let runs = runs.filter_map(|run| {
            let start = at;
            at += run.len();
            (run[0] < quiet).then_some((start, at))
        });
        runs.collect()
    }

    fn start_before(&self, moment: usize) -> (usize, bool) {
        let from = moment.saturating_sub(REACH);
        let quiets = self.quiets(from, moment);
        let gap = quiets
            .iter()
            .rfind(|(start, end)| end - start >= GAP || *start == 0);
        match gap {
            Some((_, end)) => (*end, true),
            None if from == 0 => (0, true),
            None => (moment.saturating_sub(UNHEARD_EDGE), false),
        }
    }

    fn end_after(&self, moment: usize) -> (usize, bool) {
        let to = (moment + REACH).min(self.db.len());
        let quiets = self.quiets(moment, to);
        let gap = quiets
            .iter()
            .find(|(start, end)| end - start >= GAP || *end == self.db.len());
        match gap {
            Some((start, _)) => (*start, true),
            None if to == self.db.len() => (to, true),
            None => ((moment + UNHEARD_EDGE).min(to), false),
        }
    }

    /// Where a word ends and the next starts, between a moment inside each.
    fn edge_between(&self, from: usize, to: usize, letters: (f64, f64)) -> Edge {
        let to = to.max(from + 1).min(self.db.len());
        let quiets = self.quiets(from.min(to), to);
        let gaps = || quiets.iter().filter(|(start, end)| end - start >= GAP);
        if let (Some(first), Some(last)) = (gaps().next(), gaps().next_back()) {
            return Edge {
                end: first.0,
                start: last.1,
                is_quiet: true,
            };
        }
        let longest = quiets.iter().max_by_key(|(start, end)| end - start);
        if let Some((end, start)) = longest.filter(|(start, end)| end - start >= LEAST_GAP) {
            return Edge {
                end: *end,
                start: *start,
                is_quiet: true,
            };
        }
        if to - from > FAR_APART {
            return Edge {
                end: from + UNHEARD_EDGE,
                start: to - UNHEARD_EDGE,
                is_quiet: false,
            };
        }
        let edge = self.dip_between(from, to, letters);
        Edge {
            end: edge,
            start: edge,
            is_quiet: false,
        }
    }

    /// The quietest level near where the lengths of the two words put their edge.
    fn dip_between(&self, from: usize, to: usize, (before, after): (f64, f64)) -> usize {
        let (left, gone) = (LEFT_AFTER_MOMENT * before, GONE_BEFORE_MOMENT * after);
        let likely = from as f64 + (to - from) as f64 * left / (left + gone);
        let cost = |at: usize| {
            let around = &self.db[at.saturating_sub(1)..(at + 2).min(self.db.len())];
            let level = around.iter().sum::<f64>() / around.len() as f64;
            level / DIP_DB + (at as f64 - likely).abs() / DRIFT
        };
        (from..to)
            .min_by(|a, b| cost(*a).total_cmp(&cost(*b)))
            .unwrap_or(from)
    }
}

/// A second order Butterworth filter that takes away what is below a voice.
struct LowCut {
    forward: [f64; 3],
    back: [f64; 2],
    heard: [f64; 2],
    passed: [f64; 2],
}

impl LowCut {
    fn new() -> Self {
        let turn = (PI * LOWEST_PITCH / SAMPLE_RATE).tan();
        let scale = 1.0 / (1.0 + 2_f64.sqrt() * turn + turn * turn);
        Self {
            forward: [scale, -2.0 * scale, scale],
            back: [
                2.0 * (turn * turn - 1.0) * scale,
                (1.0 - 2_f64.sqrt() * turn + turn * turn) * scale,
            ],
            heard: [0.0; 2],
            passed: [0.0; 2],
        }
    }

    fn pass(&mut self, sample: f64) -> f64 {
        let [now, one, two] = self.forward;
        let passed = now * sample + one * self.heard[0] + two * self.heard[1]
            - self.back[0] * self.passed[0]
            - self.back[1] * self.passed[1];
        self.heard = [sample, self.heard[0]];
        self.passed = [passed, self.passed[0]];
        passed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hum of so many seconds each, at a share of the full loudness.
    fn sound(parts: &[(f64, f64)]) -> Vec<u8> {
        let mut samples = Vec::new();
        for (length, loudness) in parts {
            for _ in 0..(length * SAMPLE_RATE) as usize {
                let turn = samples.len() as f64 * 2.0 * PI * 200.0 / SAMPLE_RATE;
                samples.push((turn.sin() * loudness * 32_000.0) as i16);
            }
        }
        samples.into_iter().flat_map(i16::to_le_bytes).collect()
    }

    fn word(text: &str, moment: f64) -> Word {
        Word {
            text: text.to_owned(),
            start: 0.0,
            end: 0.0,
            sureness: 1.0,
            moments: Some((moment, moment)),
            quiet: Quiet::default(),
        }
    }

    #[test]
    fn words_lie_on_their_sound_and_meet_where_it_dips() {
        let samples = sound(&[
            (1.0, 0.0),
            (0.4, 0.5),
            (0.3, 0.0),
            (0.3, 0.5),
            (0.02, 0.1),
            (0.3, 0.5),
            (1.0, 0.0),
        ]);
        let mut words = [word("um,", 1.3), word("tie", 1.9), word("it", 2.2)];
        assert!(place(&mut words, &samples));
        let expected = [(1.0, 1.4), (1.7, 2.01), (2.01, 2.32)];
        for (word, (start, end)) in words.iter().zip(expected) {
            assert!((word.start - start).abs() < 0.02, "{word:?}");
            assert!((word.end - end).abs() < 0.02, "{word:?}");
        }
        let quiets = words.each_ref().map(|word| word.quiet.to_stored());
        assert_eq!(quiets, [3, 1, 2]);
        words[1].moments = None;
        assert!(!place(&mut words, &samples));
    }
}
