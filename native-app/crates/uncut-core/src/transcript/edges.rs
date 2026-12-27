use std::collections::HashMap;

use uncut_compat::number::round;
use uncut_model::CaptionWord;

use super::speech::{Quiet, Speech, SpeechSegment, Stretch};
use crate::Envelope;

/// The edge of a segment counts when it's at least this far from the word next to it.
const SEGMENT_EDGE_GAP: f64 = 0.1;
/// Speech ends after this much quiet. The stop inside a consonant is shorter.
const QUIET_HOLD: f64 = 0.1;
/// The sound moves the edge of a word at most this far past where the transcript puts it.
const MOST_EXTENSION: f64 = 0.35;
/// A word shorter than this is a moment without a length, often a filler.
const SHORT_WORD: f64 = 0.05;
/// How long such a word is taken to be, and how far from it its sound is looked for.
const SHORT_WORD_SPAN: f64 = 0.2;
const SHORT_WORD_MOST: f64 = 1.0;
/// Quiet this long isn't inside a word.
const LONG_QUIET: f64 = 0.4;

/// What else is known of a sound than its words.
#[derive(Clone, Copy, Debug, Default)]
pub struct SpeechSounds<'a> {
    pub segments: &'a [SpeechSegment],
    /// Of each word, when the words already lie on their sound.
    pub quiets: Option<&'a [Quiet]>,
    /// None when nobody has looked for silences.
    pub silences: Option<&'a [Stretch]>,
    /// The length of the file.
    pub seconds: Option<f64>,
    pub envelope: Option<&'a Envelope>,
}

/// Words where they are heard.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeardSpeech {
    pub words: Vec<CaptionWord>,
    /// Whether the analysis placed them by their sound.
    pub is_placed: bool,
    /// Whether the sound stops where each word ends. A cut there needs no margin.
    pub is_end_measured: Vec<bool>,
    pub is_start_measured: Vec<bool>,
}

impl<'a> SpeechSounds<'a> {
    /// The quiet around each of the words, when they already lie on their sound.
    pub(super) fn placed(&self, words: &[CaptionWord]) -> Option<&'a [Quiet]> {
        self.quiets.filter(|quiets| quiets.len() == words.len())
    }
}

impl Speech {
    pub fn sounds(&self) -> SpeechSounds<'_> {
        SpeechSounds {
            segments: &self.transcript.segments,
            quiets: self.transcript.quiets.as_deref(),
            silences: self.silences.as_deref(),
            seconds: self.transcript.seconds,
            envelope: self.envelope.as_deref(),
        }
    }

    pub fn heard(&self) -> HeardSpeech {
        speech_edges(&self.transcript.words, &self.sounds())
    }
}

impl HeardSpeech {
    /// No word lasts through a long quiet: it's where most of its sound is.
    fn leave_long_quiet(&mut self, voices: &[(f64, f64)]) {
        for (index, word) in self.words.iter_mut().enumerate() {
            if word.end - word.start < LONG_QUIET {
                continue;
            }
            let first = voices.partition_point(|voice| voice.1 <= word.start);
            let inside = voices[first..]
                .iter()
                .take_while(|voice| voice.0 < word.end);
            let mut parts: Vec<(f64, f64)> = Vec::new();
            for (from, to) in inside {
                let (from, to) = (from.max(word.start), to.min(word.end));
                match parts.last_mut() {
                    Some(last) if from - last.1 < LONG_QUIET => last.1 = to,
                    _ => parts.push((from, to)),
                }
            }
            let longest = parts
                .iter()
                .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
            let Some((start, end)) = longest else {
                continue;
            };
            if start - word.start >= LONG_QUIET {
                word.start = to_millisecond(*start);
                self.is_start_measured[index] = true;
            }
            if word.end - end >= LONG_QUIET {
                word.end = to_millisecond(*end);
                self.is_end_measured[index] = true;
            }
        }
    }
}

/// Where each word is heard, as best the transcript and the sound tell. The speech model ends the
/// last word of a sentence too early, and gives some words no length at all. Doing it again to its
/// own words changes nothing.
pub fn speech_edges(words: &[CaptionWord], sounds: &SpeechSounds) -> HeardSpeech {
    let mut heard = match sounds.placed(words) {
        Some(quiets) => HeardSpeech {
            words: words.to_vec(),
            is_placed: true,
            is_end_measured: quiets.iter().map(|quiet| quiet.after).collect(),
            is_start_measured: quiets.iter().map(|quiet| quiet.before).collect(),
        },
        None => guessed_edges(words, sounds),
    };
    if let Some(envelope) = sounds.envelope.filter(|envelope| envelope.tells_speech()) {
        heard.leave_long_quiet(envelope.voices());
    }
    heard
}

/// The edges of words that only have the times the speech model guessed.
fn guessed_edges(words: &[CaptionWord], sounds: &SpeechSounds) -> HeardSpeech {
    let mut edges = Edges::new(words, sounds);
    if !edges.words.is_empty() {
        edges.leave_silences();
        edges.follow_segments();
        edges.meet_silences();
        match sounds.envelope.filter(|envelope| envelope.tells_speech()) {
            Some(envelope) => edges.follow_sound(envelope),
            None => edges.lengthen_moments(),
        }
        edges.round();
    }
    HeardSpeech {
        words: edges.words,
        is_placed: false,
        is_end_measured: edges.is_end_measured,
        is_start_measured: edges.is_start_measured,
    }
}

/// The silence that overlaps a stretch the most.
pub fn silence_in(silences: &[Stretch], start: f64, end: f64) -> Option<Stretch> {
    let mut best = None;
    let mut most = 0.0;
    for silence in silences {
        let overlap = silence.end.min(end) - silence.start.max(start);
        if overlap > most {
            most = overlap;
            best = Some(*silence);
        }
    }
    best
}

/// Seconds to a thousandth.
pub(super) fn to_millisecond(seconds: f64) -> f64 {
    round(seconds * 1000.0) / 1000.0
}

struct Edges<'a> {
    words: Vec<CaptionWord>,
    segments: &'a [SpeechSegment],
    silences: &'a [Stretch],
    /// No word lasts longer than the file.
    limit: f64,
    is_end_measured: Vec<bool>,
    is_start_measured: Vec<bool>,
}

impl<'a> Edges<'a> {
    fn new(words: &[CaptionWord], sounds: &SpeechSounds<'a>) -> Self {
        Self {
            words: words.to_vec(),
            segments: sounds.segments,
            silences: sounds.silences.unwrap_or_default(),
            limit: sounds.seconds.unwrap_or(f64::INFINITY),
            is_end_measured: vec![false; words.len()],
            is_start_measured: vec![false; words.len()],
        }
    }

    fn end_before(&self, index: usize) -> f64 {
        index
            .checked_sub(1)
            .map_or(0.0, |before| self.words[before].end)
    }

    fn start_after(&self, index: usize) -> f64 {
        self.words
            .get(index + 1)
            .map_or(self.limit, |next| next.start)
    }

    /// A word that lies in a silence goes to its nearer edge, and pushes those after it.
    fn leave_silences(&mut self) {
        if self.silences.is_empty() {
            return;
        }
        let mut is_moved = vec![false; self.words.len()];
        for (word, is_moved) in self.words.iter_mut().zip(&mut is_moved) {
            let holds = |silence: &&Stretch| {
                silence.start <= word.start
                    && word.end <= silence.end
                    && silence.end > silence.start
            };
            let Some(silence) = self.silences.iter().find(holds) else {
                continue;
            };
            let is_on_edge = word.start == silence.start || word.start == silence.end;
            if word.start == word.end && is_on_edge {
                continue;
            }
            let middle = (word.start + word.end) / 2.0;
            let is_nearer_start = middle - silence.start < silence.end - middle;
            let at = if is_nearer_start {
                silence.start
            } else {
                silence.end
            };
            (word.start, word.end) = (at, at);
            *is_moved = true;
        }
        for index in 1..self.words.len() {
            let before = self.words[index - 1].end;
            let word = &mut self.words[index];
            if (is_moved[index] || is_moved[index - 1]) && word.start < before {
                word.start = before;
                word.end = word.end.max(before);
                is_moved[index] = true;
            }
        }
    }

    /// The last word of a segment ends no earlier than it, and the first starts no later.
    fn follow_segments(&mut self) {
        let mut ends: HashMap<usize, f64> = HashMap::new();
        let mut starts: HashMap<usize, f64> = HashMap::new();
        let count = self.words.len();
        for segment in self.segments {
            let (first, after) = segment.words;
            if after <= first || after > count {
                continue;
            }
            let end = ends.entry(after - 1).or_insert(f64::NEG_INFINITY);
            *end = end.max(segment.end);
            let start = starts.entry(first).or_insert(f64::INFINITY);
            *start = start.min(segment.start);
        }
        for index in 0..count {
            let (before, next) = (self.end_before(index), self.start_after(index));
            let end = ends.get(&index).map(|end| self.out_of_silence(*end, true));
            let start = starts
                .get(&index)
                .map(|start| self.out_of_silence(*start, false));
            let word = &mut self.words[index];
            if let Some(end) = end
                && end > word.end
                && next - end >= SEGMENT_EDGE_GAP
            {
                word.end = end;
            }
            if let Some(start) = start
                && start < word.start
                && start - before >= SEGMENT_EDGE_GAP
            {
                word.start = start;
            }
        }
    }

    /// A moment in a silence, moved to where the sound before it stops or the one after it starts.
    fn out_of_silence(&self, at: f64, is_end: bool) -> f64 {
        let mut silences = self.silences.iter();
        let silence = silences.find(|silence| silence.start < at && at < silence.end);
        silence.map_or(
            at,
            |silence| if is_end { silence.start } else { silence.end },
        )
    }

    /// A word before a silence lasts until it starts, and one after it starts when it ends.
    fn meet_silences(&mut self) {
        if self.silences.is_empty() {
            return;
        }
        for next in 0..=self.words.len() {
            let from = self.end_before(next);
            let to = self.words.get(next).map_or(self.limit, |word| word.start);
            if to < from || !to.is_finite() {
                continue;
            }
            // Clicks may split the quiet of a gap into several silences.
            let is_in_gap = |silence: &&Stretch| silence.end.min(to) > silence.start.max(from);
            let mut inside = self.silences.iter().filter(is_in_gap);
            let Some(first) = inside.next() else {
                continue;
            };
            let last = inside.next_back().unwrap_or(first);
            if let Some(before) = next.checked_sub(1) {
                let word = &mut self.words[before];
                if first.start > word.end {
                    word.end = first.start.min(to);
                }
                self.is_end_measured[before] = true;
            }
            let from = self.end_before(next);
            if let Some(word) = self.words.get_mut(next) {
                if last.end < word.start {
                    word.start = last.end.max(from);
                }
                self.is_start_measured[next] = true;
            }
        }
    }

    fn moments(&self) -> Vec<bool> {
        let is_moment = |word: &CaptionWord| word.end - word.start < SHORT_WORD - 1e-9;
        self.words.iter().map(is_moment).collect()
    }

    /// Without the sound, a word without a length gets the usual one, between its neighbours.
    fn lengthen_moments(&mut self) {
        let half = SHORT_WORD_SPAN / 2.0;
        for (index, is_moment) in self.moments().into_iter().enumerate() {
            if !is_moment {
                continue;
            }
            let word = &self.words[index];
            let middle = (word.start + word.end) / 2.0;
            let silences = self.silences.iter();
            let before = silences
                .clone()
                .filter(|silence| silence.start < middle && silence.end > middle - half)
                .map(|silence| silence.end.min(middle))
                .fold(self.end_before(index), f64::max);
            let after = silences
                .filter(|silence| silence.end > middle && silence.start < middle + half)
                .map(|silence| silence.start.max(middle))
                .fold(self.start_after(index), f64::min);
            let word = &mut self.words[index];
            word.start = word.start.min(before.max(middle - half));
            word.end = word.end.max(after.min(middle + half));
        }
    }

    /// The edges go with the sound until it's quiet, never past a neighbour or into a silence.
    fn follow_sound(&mut self, envelope: &Envelope) {
        let sound = Sound::new(envelope);
        let is_moment = self.moments();
        for index in 0..self.words.len() {
            if !self.is_end_measured[index] {
                self.follow_to_the_end(index, is_moment[index], &sound);
            }
        }
        for index in (0..self.words.len()).rev() {
            if !self.is_start_measured[index] {
                self.follow_to_the_start(index, is_moment[index], &sound);
            }
        }
    }

    fn follow_to_the_end(&mut self, index: usize, is_moment: bool, sound: &Sound) {
        let word_end = self.words[index].end;
        let next = if index + 1 < self.words.len() {
            self.words[index + 1].start
        } else {
            self.limit.min(sound.end)
        };
        let silences = self.silences.iter();
        let silence = silences
            .filter(|silence| silence.end > word_end + 1e-9)
            .map(|silence| silence.start.max(word_end))
            .fold(f64::INFINITY, f64::min);
        let cap = word_end + most_extension(is_moment);
        // The quiet after the sound may run past the cap. Sound past the cap may not.
        let bound = next
            .min(cap + sound.hold as f64 / sound.rate)
            .min(silence)
            .min(sound.end);
        let first = (word_end * sound.rate + 1e-6).floor() as i64;
        let search = sound.search(is_moment && !sound.is_loud(first - 1));
        let windows = (first..).take_while(|window| (*window as f64) < bound * sound.rate - 1e-6);
        let walk = sound.walk(windows, search, |window| {
            window as f64 >= cap * sound.rate - 1e-6
        });
        let word = &mut self.words[index];
        match walk {
            Walk::PastTheCap => {}
            Walk::Ended {
                last_loud,
                is_quiet,
            } if is_quiet || bound == silence || bound == sound.end => {
                if let Some(last) = last_loud {
                    let end = (last + 1) as f64 / sound.rate;
                    word.end = word.end.max(bound.min(end));
                }
                self.is_end_measured[index] = true;
            }
            Walk::Ended { .. } if bound == next => {
                // The sound runs into the next word: the gap is split at its quietest window.
                let gap = (first..).take_while(|at| (*at as f64) < next * sound.rate - 1e-6);
                if let Some(quietest) = sound.quietest(gap) {
                    word.end = word.end.max(next.min(quietest as f64 / sound.rate));
                }
            }
            Walk::Ended { .. } => {}
        }
    }

    fn follow_to_the_start(&mut self, index: usize, is_moment: bool, sound: &Sound) {
        let word_start = self.words[index].start;
        let previous = self.end_before(index);
        let silences = self.silences.iter();
        let silence = silences
            .filter(|silence| silence.start < word_start - 1e-9)
            .map(|silence| silence.end.min(word_start))
            .fold(f64::NEG_INFINITY, f64::max);
        let cap = word_start - most_extension(is_moment);
        let bound = previous
            .max(cap - sound.hold as f64 / sound.rate)
            .max(silence)
            .max(0.0);
        let first = (word_start * sound.rate - 1e-6).ceil() as i64 - 1;
        let search = sound.search(is_moment && !sound.is_loud(first + 1));
        let windows = (0..=first)
            .rev()
            .take_while(|window| *window as f64 >= bound * sound.rate - 1e-6);
        let walk = sound.walk(windows, search, |window| {
            (window as f64) < cap * sound.rate - 1e-6
        });
        let word = &mut self.words[index];
        let start_at = |loud: i64, least: f64| least.max(loud as f64 / sound.rate);
        match walk {
            Walk::PastTheCap => {}
            Walk::Ended {
                last_loud,
                is_quiet,
            } if is_quiet || bound == silence || bound == 0.0 => {
                if let Some(loud) = last_loud {
                    word.start = word.start.min(start_at(loud, bound));
                }
                self.is_start_measured[index] = true;
            }
            Walk::Ended { last_loud, .. } if bound == previous => {
                if let Some(loud) = last_loud {
                    word.start = word.start.min(start_at(loud, previous));
                }
            }
            Walk::Ended { .. } => {}
        }
    }

    fn round(&mut self) {
        for word in &mut self.words {
            word.start = to_millisecond(word.start);
            word.end = to_millisecond(word.end.max(word.start));
        }
    }
}

fn most_extension(is_moment: bool) -> f64 {
    if is_moment {
        SHORT_WORD_MOST
    } else {
        MOST_EXTENSION
    }
}

/// How a walk through the sound, away from a word, ended.
enum Walk {
    /// Still loud where the word can't go: music, or another voice.
    PastTheCap,
    Ended {
        /// The furthest loud window.
        last_loud: Option<i64>,
        is_quiet: bool,
    },
}

struct Sound<'a> {
    db: &'a [f32],
    rate: f64,
    threshold: f64,
    end: f64,
    /// So many quiet windows in a row end a word.
    hold: i64,
}

impl<'a> Sound<'a> {
    fn new(envelope: &'a Envelope) -> Self {
        Self {
            db: &envelope.db,
            rate: envelope.rate,
            threshold: envelope.speech_threshold(),
            end: envelope.db.len() as f64 / envelope.rate,
            hold: round(QUIET_HOLD * envelope.rate) as i64,
        }
    }

    fn level(&self, window: i64) -> Option<f32> {
        let window = usize::try_from(window).ok()?;
        self.db.get(window).copied()
    }

    fn is_loud(&self, window: i64) -> bool {
        let level = self.level(window);
        level.is_some_and(|db| f64::from(db) > self.threshold)
    }

    /// So many quiet windows before the first loud one end a word. The sound of one without a length
    /// may start a little away from it.
    fn search(&self, is_lost: bool) -> i64 {
        if is_lost {
            round(SHORT_WORD_SPAN * self.rate) as i64
        } else {
            self.hold
        }
    }

    fn walk(
        &self,
        windows: impl Iterator<Item = i64>,
        search: i64,
        is_past_cap: impl Fn(i64) -> bool,
    ) -> Walk {
        let mut last_loud = None;
        let mut quiet = 0;
        let mut patience = search;
        for window in windows {
            if quiet >= patience {
                break;
            }
            if !self.is_loud(window) {
                quiet += 1;
            } else if is_past_cap(window) {
                return Walk::PastTheCap;
            } else {
                last_loud = Some(window);
                quiet = 0;
                patience = self.hold;
            }
        }
        Walk::Ended {
            last_loud,
            is_quiet: quiet >= patience,
        }
    }

    fn quietest(&self, windows: impl Iterator<Item = i64>) -> Option<i64> {
        let mut best: Option<(i64, f32)> = None;
        for window in windows {
            let level = self.level(window).unwrap_or(f32::NAN);
            if best.is_none_or(|(_, quietest)| level < quietest) {
                best = Some((window, level));
            }
        }
        best.map(|(window, _)| window)
    }
}
