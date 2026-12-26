use uncut_model::{CaptionWord, Frame};

use super::edges::{SpeechSounds, silence_in, speech_edges, to_millisecond};
use super::speech::Stretch;

/// A gap between words this long, in seconds, is a pause.
pub const LEAST_PAUSE: f64 = 0.3;
/// Pauses this long are removed unless another length is picked.
pub const USUAL_PAUSE: f64 = 0.5;
/// Kept before a word at a cut. Words start sharply.
const HEAD_SECONDS: f64 = 0.06;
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

/// The gaps of at least `least` seconds between where words are heard, before the first and after
/// the last. With silences, a pause has their edges.
pub fn pauses_of(words: &[CaptionWord], sounds: &SpeechSounds, least: f64) -> Vec<Pause> {
    let heard = speech_edges(words, sounds).words;
    let gaps = gaps_between(&heard, sounds.seconds);
    let mut pauses = Vec::new();
    for gap in gaps {
        let silence = sounds
            .silences
            .map(|silences| silence_in(silences, gap.start, gap.end));
        let (start, end) = match silence.flatten() {
            Some(silence) => within_silence(&gap, silence),
            None => (gap.start, gap.end),
        };
        if end - start < least - 1e-9 {
            continue;
        }
        pauses.push(Pause {
            start: to_millisecond(start),
            end: to_millisecond(end),
            after: gap.after,
            edge: gap.edge,
            is_silent: silence.map(|silence| silence.is_some()),
        });
    }
    pauses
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

/// The frames kept after a word that stays, at a cut.
pub fn tail_frames(fps: f64) -> Frame {
    (TAIL_SECONDS * fps - 1e-6).ceil().max(3.0)
}
