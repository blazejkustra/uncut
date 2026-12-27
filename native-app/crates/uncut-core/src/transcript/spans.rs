use std::collections::BTreeSet;

use serde_json::Value;
use uncut_compat::json::number;
use uncut_compat::text::{first_units, trim, utf16_len};
use uncut_model::{CaptionWord, Frame, GainKey, Item, JsonField, Op};

use super::edges::HeardSpeech;
use super::pauses::{Pause, PauseEdge, head_frames, soft_head_frames, tail_frames};
use crate::plan::fields::Fields;
use crate::sound::GainCurve;

/// No cut leaves a piece shorter than this between itself and an earlier one.
const LEAST_PIECE: Frame = 3.0;
/// How far a cut goes into the quiet around the words it takes.
const INTO_QUIET: Frame = 2.0;
/// Seconds between two edges that are the same one.
const SAME_SECOND: f64 = 0.05;
const FRAME_SLACK: f64 = 1e-6;
const LOCAL_SLACK: f64 = 1e-9;

/// The frames [from, to).
pub(super) type Range = (Frame, Frame);

/// A stretch of a media to cut, in frames of the project.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Span {
    pub from: Frame,
    pub to: Frame,
    pub words: Vec<usize>,
    pub pauses: usize,
    pub fillers: usize,
}

pub(super) fn floor(frames: f64) -> Frame {
    (frames + FRAME_SLACK).floor()
}

pub(super) fn ceil(frames: f64) -> Frame {
    (frames - FRAME_SLACK).ceil()
}

pub(super) fn quote(text: &str, most: usize) -> String {
    if utf16_len(text) > most {
        format!("\"{}…\"", first_units(text, most - 1))
    } else {
        format!("\"{text}\"")
    }
}

pub(super) fn text_of(words: &[CaptionWord], indices: &[usize]) -> String {
    let texts: Vec<_> = indices
        .iter()
        .map(|index| trim(&words[*index].text))
        .collect();
    texts.join(" ")
}

pub(super) fn count(number: usize, one: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {one}{plural}")
}

/// `w3–w7`.
pub(crate) fn word_ids(first: usize, last: usize) -> String {
    if first == last {
        format!("w{first}")
    } else {
        format!("w{first}–w{last}")
    }
}

/// Indices that follow each other, together.
pub(super) fn runs_of(indices: &BTreeSet<usize>) -> Vec<Vec<usize>> {
    let sorted: Vec<_> = indices.iter().copied().collect();
    let runs = sorted.chunk_by(|a, b| a + 1 == *b);
    runs.map(<[usize]>::to_vec).collect()
}

/// Ranges that touch, together. They come in the order of their starts.
pub(super) fn merged(mut ranges: Vec<Range>) -> Vec<Range> {
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<Range> = Vec::new();
    for (from, to) in ranges {
        match merged.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    merged
}

/// What is cut out of one clip.
pub(super) struct Cutting<'a> {
    pub heard: &'a HeardSpeech,
    pub removed: &'a BTreeSet<usize>,
    pub fillers: &'a BTreeSet<usize>,
    pub pauses: &'a [Pause],
    pub fps: f64,
    /// The frames of the media.
    pub length: Frame,
    pub played: Played,
    pub by_hand: bool,
}

/// The stretch of the media a clip plays.
#[derive(Clone, Copy, Debug)]
pub(super) struct Played {
    from: Frame,
    to: Frame,
    fps: f64,
}

impl Played {
    pub fn by(item: &Item, fps: f64) -> Self {
        let from = item.in_frame.unwrap_or(0.0);
        Self {
            from,
            to: from + item.source_span(),
            fps,
        }
    }

    /// Whether any frame of the word plays.
    pub fn touches(&self, word: &CaptionWord) -> bool {
        floor(word.start * self.fps) < self.to && ceil(word.end * self.fps) > self.from
    }

    /// Whether the middle of the word plays, which makes it heard here.
    pub fn plays(&self, word: &CaptionWord) -> bool {
        let middle = floor((word.start + word.end) / 2.0 * self.fps);
        self.from <= middle && middle < self.to
    }
}

/// What to cut out of a clip, and the words that can't be cut without the ones around them.
pub(super) struct Spans {
    pub spans: Vec<Span>,
    pub tight: Vec<usize>,
}

impl Cutting<'_> {
    pub fn spans(&self) -> Spans {
        let mut spans = Vec::new();
        let mut tight = Vec::new();
        // Words that went with a run of removed ones: no pause keeps a margin next to them.
        let mut absorbed = BTreeSet::new();
        for run in runs_of(self.removed) {
            let (first, last) = self.with_slivers(&run);
            let mut range = self.range_between(first, last);
            let is_picked = run.iter().any(|index| !self.fillers.contains(index));
            if range.1 - range.0 < 1.0 && self.by_hand && is_picked {
                range = (self.start_frame(first), self.end_frame(last));
            }
            let (from, to) = range;
            if to - from < 1.0 || (!is_picked && self.runs_into_words(first, last)) {
                tight.extend(run);
                continue;
            }
            absorbed.extend(first..=last);
            let fillers = run.iter().filter(|index| self.fillers.contains(index));
            spans.push(Span {
                from,
                to,
                fillers: fillers.count(),
                words: run,
                pauses: 0,
            });
        }
        let pauses = self.pauses.iter();
        spans.extend(pauses.filter_map(|pause| self.pause_span(pause, &absorbed)));
        spans.sort_by(|a, b| a.from.total_cmp(&b.from));
        Spans {
            spans: joined(spans),
            tight,
        }
    }

    fn words(&self) -> &[CaptionWord] {
        &self.heard.words
    }

    /// A word stays when it isn't removed and is heard in the clip.
    fn stays(&self, index: usize) -> bool {
        !self.removed.contains(&index) && self.played.plays(&self.words()[index])
    }

    fn touches(&self, index: usize) -> bool {
        self.played.touches(&self.words()[index])
    }

    /// What an earlier cut left of a word.
    fn is_sliver(&self, index: usize) -> bool {
        !self.stays(index) && self.touches(index)
    }

    fn is_gone(&self, index: usize) -> bool {
        !self.stays(index) && !self.touches(index)
    }

    fn word_after(&self, index: usize) -> Option<usize> {
        (index + 1 < self.words().len()).then_some(index + 1)
    }

    fn start_frame(&self, index: usize) -> Frame {
        floor(self.words()[index].start * self.fps)
    }

    fn end_frame(&self, index: usize) -> Frame {
        ceil(self.words()[index].end * self.fps)
    }

    /// The first and last word of a run, with the slivers next to it.
    fn with_slivers(&self, run: &[usize]) -> (usize, usize) {
        let (mut first, mut last) = (run[0], run[run.len() - 1]);
        while first > 0 && self.is_sliver(first - 1) {
            first -= 1;
        }
        while let Some(after) = self.word_after(last).filter(|after| self.is_sliver(*after)) {
            last = after;
        }
        (first, last)
    }

    /// Whether the sound goes on from a word that stays into these, or from these into one.
    fn runs_into_words(&self, first: usize, last: usize) -> bool {
        let before = first.checked_sub(1).filter(|before| self.stays(*before));
        let after = self.word_after(last).filter(|after| self.stays(*after));
        self.heard.is_placed
            && (before.is_some_and(|_| !self.heard.is_start_measured[first])
                || after.is_some_and(|_| !self.heard.is_end_measured[last]))
    }

    /// The frames of the words from `first` to `last`, less the margins of the words around them.
    fn range_between(&self, first: usize, last: usize) -> Range {
        let mut from = self.start_frame(first);
        let mut to = self.end_frame(last);
        let before = first.checked_sub(1);
        let after = self.word_after(last);
        if let Some(gone) = before.filter(|before| self.is_gone(*before)) {
            let gap_start = self.end_frame(gone);
            if from - gap_start < LEAST_PIECE {
                from = from.min(gap_start);
            }
        }
        if let Some(gone) = after.filter(|after| self.is_gone(*after)) {
            let gap_end = self.start_frame(gone);
            if gap_end - to < LEAST_PIECE {
                to = to.max(gap_end);
            }
        }
        if self.heard.is_placed {
            return self.in_the_quiet(from, to, before, after);
        }
        // Where the sound says a word ends, nothing of it is lost right after it.
        if let Some(kept) = before.filter(|before| self.stays(*before)) {
            let is_measured = self.heard.is_end_measured[kept];
            let margin = if is_measured {
                0.0
            } else {
                tail_frames(self.fps)
            };
            from = from.max(self.end_frame(kept) + margin);
        }
        if let Some(kept) = after.filter(|after| self.stays(*after)) {
            let is_measured = self.heard.is_start_measured[kept];
            let margin = if is_measured {
                0.0
            } else {
                head_frames(self.fps)
            };
            to = to.min(self.start_frame(kept) - margin);
        }
        (self.within(from), self.within(to))
    }

    /// A cut between words that lie on their sound. It goes a little into the quiet around it, and
    /// leaves a frame of that to the words that stay.
    fn in_the_quiet(
        &self,
        mut from: Frame,
        mut to: Frame,
        before: Option<usize>,
        after: Option<usize>,
    ) -> Range {
        if let Some(kept) = before.filter(|before| self.stays(*before)) {
            let end = self.end_frame(kept);
            from = (from - INTO_QUIET).max(from.min(end + 1.0)).max(end);
        }
        if let Some(kept) = after.filter(|after| self.stays(*after)) {
            let start = self.start_frame(kept);
            to = (to + INTO_QUIET).min(to.max(start - 1.0)).min(start);
        }
        (self.within(from), self.within(to))
    }

    fn within(&self, frame: Frame) -> Frame {
        frame.max(0.0).min(self.length)
    }

    fn pause_span(&self, pause: &Pause, absorbed: &BTreeSet<usize>) -> Option<Span> {
        let has_margin = |index: usize| {
            let went = self.removed.contains(&index) || absorbed.contains(&index);
            self.stays(index) || (!went && self.touches(index))
        };
        let next = pause.after.map_or(0, |after| after + 1);
        let words = self.words();
        let lies_beside = |edge: f64, at: f64| (edge - at).abs() < SAME_SECOND;
        // Beside a word, unless that goes too, and beside a sound that no word names.
        let has_tail = pause
            .after
            .is_some_and(|index| has_margin(index) || !lies_beside(words[index].end, pause.start));
        let has_head = words
            .get(next)
            .is_some_and(|word| has_margin(next) || !lies_beside(word.start, pause.end));
        let tail = if has_tail { tail_frames(self.fps) } else { 0.0 };
        let head = match has_head {
            true if self.heard.is_placed => soft_head_frames(self.fps),
            true => head_frames(self.fps),
            false => 0.0,
        };
        let from = match pause.edge {
            Some(PauseEdge::Start) => 0.0,
            _ => ceil(pause.start * self.fps) + tail,
        };
        let to = match pause.edge {
            Some(PauseEdge::End) => self.length,
            _ => floor(pause.end * self.fps) - head,
        };
        let (from, to) = (self.within(from), self.within(to));
        (to - from >= 1.0).then_some(Span {
            from,
            to,
            words: Vec::new(),
            pauses: 1,
            fillers: 0,
        })
    }
}

fn joined(spans: Vec<Span>) -> Vec<Span> {
    let mut joined: Vec<Span> = Vec::new();
    for span in spans {
        match joined.last_mut() {
            Some(last) if span.from <= last.to => {
                last.to = last.to.max(span.to);
                last.words.extend(span.words);
                last.pauses += span.pauses;
                last.fillers += span.fillers;
            }
            _ => joined.push(span),
        }
    }
    joined
}

/// The frames of an item that show the media's frames [from, to).
pub(super) fn local_range(item: &Item, from: Frame, to: Frame) -> Range {
    let first = item.in_frame.unwrap_or(0.0);
    let local = |frame: Frame| (item.local_frame(frame - first) - LOCAL_SLACK).ceil();
    (local(from).max(0.0), local(to).min(item.duration))
}

/// What stays of an item cut at `ranges`, in its own frames.
pub(super) fn kept_ranges(item: &Item, ranges: &[Range]) -> Vec<Range> {
    let mut kept = Vec::new();
    let mut at = 0.0;
    for (from, to) in ranges {
        if *from > at {
            kept.push((at, *from));
        }
        at = *to;
    }
    if at < item.duration {
        kept.push((at, item.duration));
    }
    kept
}

/// The id and first frame of each part that stays, where every cut inside the item makes a new one.
pub(super) fn kept_starts<'a>(
    item: &'a Item,
    ranges: &[Range],
    new_ids: &'a [String],
) -> Vec<(&'a str, Frame)> {
    let mut starts = Vec::new();
    let mut new_ids = new_ids.iter();
    let mut id = item.id.as_str();
    let mut at = 0.0;
    for (from, to) in ranges {
        if *from > at {
            starts.push((id, at));
        }
        if is_inside(item, (*from, *to))
            && let Some(new_id) = new_ids.next()
        {
            id = new_id;
        }
        at = *to;
    }
    if at < item.duration {
        starts.push((id, at));
    }
    starts
}

/// Whether something stays on both sides of a cut.
pub(super) fn is_inside(item: &Item, (from, to): Range) -> bool {
    from > 0.0 && to < item.duration
}

/// Shortens the fades, animations and keys of a piece that no longer fit it.
pub(super) fn fit(item: &Item) -> Option<Op> {
    let set = fitting_fades(item, Fields::new());
    let set = fitting_moves(item, set);
    let set = fitting_keys(item, set);
    let set = fitting_gain(item, set);
    (!set.is_empty()).then(|| set.update(&item.id))
}

fn fitting_fades(item: &Item, set: Fields) -> Fields {
    let fade_in = item.fade_in.unwrap_or(0.0);
    let fade_out = item.fade_out.unwrap_or(0.0);
    if fade_in + fade_out <= item.duration {
        return set;
    }
    let shorter_in = fade_in.min(item.duration);
    let shorter_out = fade_out.min(item.duration - shorter_in);
    set.when(shorter_in != fade_in, |set| {
        set.positive("fadeIn", shorter_in)
    })
    .when(shorter_out != fade_out, |set| {
        set.positive("fadeOut", shorter_out)
    })
}

fn fitting_moves(item: &Item, set: Fields) -> Fields {
    let Some(animation) = &item.animation else {
        return set;
    };
    let Some(moves) = animation.to_value().as_object().cloned() else {
        return set;
    };
    let is_long = |step: &Value| {
        let duration = step["duration"].as_f64();
        duration.is_some_and(|duration| duration > item.duration)
    };
    if !moves.values().any(is_long) {
        return set;
    }
    let mut fitted = Fields::new();
    for (name, step) in moves {
        let mut step = step;
        if is_long(&step) {
            step["duration"] = number(item.duration);
        }
        fitted = fitted.value(&name, step);
    }
    set.value("animation", fitted.into_value())
}

fn fitting_keys(item: &Item, set: Fields) -> Fields {
    let Some(keys) = &item.keys else {
        return set;
    };
    let kept: Vec<_> = keys
        .iter()
        .filter(|key| key.frame <= item.duration)
        .map(JsonField::to_value)
        .collect();
    if kept.len() == keys.len() {
        set
    } else if kept.is_empty() {
        set.null("keys")
    } else {
        set.value("keys", kept.into())
    }
}

/// The volume keeps its level at the new end.
fn fitting_gain(item: &Item, set: Fields) -> Fields {
    let end = item.duration;
    let Some(keys) = &item.gain_keys else {
        return set;
    };
    if keys.iter().all(|key| key.frame <= end) {
        return set;
    }
    let kept = keys.iter().filter(|key| key.frame <= end);
    let mut kept: Vec<_> = kept.cloned().collect();
    if !kept.iter().any(|key| key.frame == end) {
        kept.push(GainKey::new(end, GainCurve::new(Some(keys)).at(end)));
    }
    let kept: Vec<_> = kept.iter().map(JsonField::to_value).collect();
    set.value("gainKeys", kept.into())
}
