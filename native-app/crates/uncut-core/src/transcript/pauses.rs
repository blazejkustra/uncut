use uncut_model::{CaptionWord, Frame};

use super::edges::{SpeechSounds, silence_in, speech_edges, to_millisecond};
use super::speech::Stretch;
use crate::Envelope;

/// A gap between words this long, in seconds, is a pause.
pub const LEAST_PAUSE: f64 = 0.3;
/// Pauses this long are removed unless another length is picked.
pub const USUAL_PAUSE: f64 = 0.5;
/// Kept before a word at a cut. Words start sharply.
const HEAD_SECONDS: f64 = 0.06;
/// The same where the words lie on their sound. A soft f, h or s begins before it stands out from
/// noise or music.
const SOFT_HEAD_SECONDS: f64 = 0.1;
/// Kept after a word at a cut. Words fade out slowly.
const TAIL_SECONDS: f64 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseEdge {
    /// Before the first word.
    Start,
    /// After the last one.
    End,
}

/// A pause between two words, in seconds of the file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pause {
    pub start: f64,
    pub end: f64,
    /// The word before it.
    pub after: Option<usize>,
    pub edge: Option<PauseEdge>,
    /// Whether the sound is quiet there. None when nobody has looked.
    pub is_silent: Option<bool>,
}

struct Gap {
    start: f64,
    end: f64,
    after: Option<usize>,
    edge: Option<PauseEdge>,
    /// A silence may take the next word up to here.
    limit: f64,
}

/// The quiet stretches of at least `least` seconds outside the words, before the first and after
/// the last. The sound says where they are, when it's known: a word names the pause after it, and
/// what is loud without a word stays. Otherwise they are the gaps between the words, with the
/// edges of the silences in them.
pub fn pauses_of(words: &[CaptionWord], sounds: &SpeechSounds, least: f64) -> Vec<Pause> {
    let heard = speech_edges(words, sounds).words;
    let telling = sounds.envelope.filter(|envelope| envelope.tells_speech());
    let mut pauses = match telling {
        Some(envelope) => quiets_outside(&heard, envelope, sounds.seconds),
        None => gaps_outside(&heard, sounds),
    };
    pauses.retain(|pause| pause.end - pause.start >= least - 1e-9);
    for pause in &mut pauses {
        pause.start = to_millisecond(pause.start);
        pause.end = to_millisecond(pause.end);
    }
    pauses
}

fn quiets_outside(heard: &[CaptionWord], envelope: &Envelope, seconds: Option<f64>) -> Vec<Pause> {
    if heard.is_empty() {
        return Vec::new();
    }
    let end_of_file = seconds.unwrap_or(envelope.db.len() as f64 / envelope.rate);
    let mut taken: Vec<_> = heard.iter().map(|word| (word.start, word.end)).collect();
    taken.extend(envelope.voices());
    taken.sort_by(|a, b| a.0.total_cmp(&b.0));
    taken.push((end_of_file, end_of_file));
    let mut pauses = Vec::new();
    let mut from = 0.0;
    let mut named = 0;
    for (start, end) in taken {
        if start > from {
            while heard.get(named).is_some_and(|word| word.start < from) {
                named += 1;
            }
            let edge = match () {
                () if from == 0.0 => Some(PauseEdge::Start),
                () if start >= end_of_file => Some(PauseEdge::End),
                () => None,
            };
            pauses.push(Pause {
                start: from,
                end: start,
                after: named.checked_sub(1),
                edge,
                is_silent: Some(true),
            });
        }
        from = end.max(from);
    }
    pauses
}

fn gaps_outside(heard: &[CaptionWord], sounds: &SpeechSounds) -> Vec<Pause> {
    let gaps = gaps_between(heard, sounds.seconds).into_iter();
    let pauses = gaps.map(|gap| {
        let silence = sounds
            .silences
            .map(|silences| silence_in(silences, gap.start, gap.end));
        let (start, end) = match silence.flatten() {
            Some(silence) => within_silence(&gap, silence),
            None => (gap.start, gap.end),
        };
        Pause {
            start,
            end,
            after: gap.after,
            edge: gap.edge,
            is_silent: silence.map(|silence| silence.is_some()),
        }
    });
    pauses.collect()
}

fn within_silence(gap: &Gap, silence: Stretch) -> (f64, f64) {
    let start = silence.start.max(gap.start);
    (start, silence.end.min(gap.limit).max(start))
}

fn gaps_between(heard: &[CaptionWord], seconds: Option<f64>) -> Vec<Gap> {
    let (Some(first), Some(last)) = (heard.first(), heard.last()) else {
        return Vec::new();
    };
    let mut gaps = vec![Gap {
        start: 0.0,
        end: first.start,
        after: None,
        edge: Some(PauseEdge::Start),
        limit: first.end,
    }];
    let between = heard.windows(2).enumerate();
    gaps.extend(between.map(|(index, pair)| Gap {
        start: pair[0].end,
        end: pair[1].start,
        after: Some(index),
        edge: None,
        limit: pair[1].end,
    }));
    gaps.extend(seconds.map(|seconds| Gap {
        start: last.end,
        end: seconds.max(last.end),
        after: Some(heard.len() - 1),
        edge: Some(PauseEdge::End),
        limit: seconds,
    }));
    gaps
}

/// The frames kept before a word that stays, at a cut.
pub fn head_frames(fps: f64) -> Frame {
    (HEAD_SECONDS * fps - 1e-6).ceil().max(2.0)
}

/// The frames kept before a word that lies on its sound, where a pause is cut.
pub(super) fn soft_head_frames(fps: f64) -> Frame {
    (SOFT_HEAD_SECONDS * fps - 1e-6).ceil().max(2.0)
}

/// The frames kept after a word that stays, at a cut.
pub fn tail_frames(fps: f64) -> Frame {
    (TAIL_SECONDS * fps - 1e-6).ceil().max(3.0)
}
