//! The text Reverb reads, how long it takes, and the silence around what it says.

use std::sync::LazyLock;

use regex::Regex;

use crate::voice::{FRAMES_PER_SECOND, SAMPLE_RATE, Voice};

const LONGEST: usize = 30 * FRAMES_PER_SECOND;
/// A longer text is read in pieces of about this length.
const PIECE: usize = 15 * FRAMES_PER_SECOND;
/// Texts under this many frames get more time than their letters ask for.
const SHORT: f64 = 50.0;

/// The end of a take can hold a burst of noise.
const CUT_AT_THE_END: f64 = 0.2;
const WINDOWS_PER_SECOND: usize = 100;
const SILENCE: f64 = -50.0;
/// Silence of more windows than this divides two sounds.
const GAP: usize = 20;
/// A sound this short, alone at an edge, is noise of the codec.
const BURST: usize = 12;
const KEPT_SILENCE: usize = 10;

const USUAL_LEVEL: f64 = 0.1;
/// In windows.
const LONGEST_PAUSE: usize = 50;
const LEAD: usize = 10;
const TRAIL: usize = 20;

pub(crate) fn prompt(language: &str, transcript: &str, text: &str) -> String {
    format!(
        "<|denoise|><|lang_start|>{language}<|lang_end|><|instruct_start|>None<|instruct_end|>\
         <|text_start|>{transcript} {text}<|text_end|>"
    )
}

pub(crate) fn without_brackets(text: &str) -> String {
    let text = text.replace(['(', ')', '[', ']', '{', '}'], "");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct Kinds {
    space: Regex,
    mark: Regex,
    sign: Regex,
    number: Regex,
}

static KINDS: LazyLock<Kinds> = LazyLock::new(|| {
    let kind = |pattern| Regex::new(pattern).expect("the pattern is written here");
    Kinds {
        space: kind(r"^\p{Z}$"),
        mark: kind(r"^\p{M}$"),
        sign: kind(r"^[\p{P}\p{S}]$"),
        number: kind(r"^\p{N}$"),
    }
});

fn weight(text: &str) -> f64 {
    let mut buffer = [0; 4];
    let of = |letter: char| {
        let letter = &*letter.encode_utf8(&mut buffer);
        match () {
            () if KINDS.space.is_match(letter) => 0.2,
            () if KINDS.mark.is_match(letter) => 0.0,
            () if KINDS.sign.is_match(letter) => 0.5,
            () if KINDS.number.is_match(letter) => 3.5,
            () => 1.0,
        }
    };
    text.chars().map(of).sum()
}

/// How many frames a text takes, when the voice speaks its transcript in `frames`.
pub(crate) fn estimate(text: &str, transcript: &str, frames: usize) -> usize {
    let per_frame = weight(transcript).max(0.1) / frames as f64;
    let frames = weight(text) / per_frame;
    let frames = if frames < SHORT {
        SHORT * (frames / SHORT).cbrt()
    } else {
        frames
    };
    (frames as usize).max(1)
}

/// The text whole when it is short enough, else in pieces that end with a sentence.
pub(crate) fn split(text: &str, voice: &Voice) -> Vec<String> {
    let length = |text: &str| estimate(text, &voice.transcript, voice.frames);
    if length(text) <= LONGEST {
        return vec![text.to_owned()];
    }
    let mut pieces: Vec<String> = Vec::new();
    for sentence in sentences(text) {
        if let Some(last) = pieces.last_mut() {
            let joined = format!("{last} {sentence}");
            if length(&joined) <= PIECE {
                *last = joined;
                continue;
            }
        }
        pieces.push(sentence.to_owned());
    }
    pieces
}

fn sentences(text: &str) -> impl Iterator<Item = &str> {
    let ends = |pair: &(usize, char)| matches!(pair.1, '.' | '!' | '?');
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let mut ends = text.char_indices().filter(ends);
        let end = ends.find(|(at, _)| text[at + 1..].starts_with(char::is_whitespace));
        let Some((end, _)) = end else {
            rest = None;
            return Some(text);
        };
        rest = Some(text[end + 1..].trim_start());
        Some(&text[..=end])
    })
    .filter(|sentence| !sentence.is_empty())
}

const WINDOW: usize = SAMPLE_RATE as usize / WINDOWS_PER_SECOND;

fn level(sound: &[f32]) -> f64 {
    let sum: f64 = sound.iter().map(|value| f64::from(*value).powi(2)).sum();
    (sum / sound.len().max(1) as f64).sqrt()
}

/// The windows of 10 ms that aren't silent once the sound is `gain` times louder.
fn loud_windows(sound: &[f32], gain: f64) -> Vec<usize> {
    let windows = sound.as_chunks::<WINDOW>().0.iter().enumerate();
    let is_loud = |window: &[f32; WINDOW]| 20.0 * (level(window) * gain + 1e-10).log10() >= SILENCE;
    let loud = windows.filter(|(_, window)| is_loud(window));
    loud.map(|(at, _)| at).collect()
}

/// How many of a recording's frames are speech, with short pauses: they give the voice its pace.
pub(crate) fn speech_frames(sound: &[f32], frames: usize) -> usize {
    let count = sound.len() / WINDOW;
    let gain = USUAL_LEVEL / level(&sound[..count * WINDOW]).max(1e-8);
    let loud = loud_windows(sound, gain);
    let (Some(first), Some(last)) = (loud.first(), loud.last()) else {
        return frames;
    };
    let pauses = loud
        .windows(2)
        .map(|pair| (pair[1] - pair[0] - 1).min(LONGEST_PAUSE));
    let edges = first.min(&LEAD) + (count - 1 - last).min(TRAIL);
    let windows = loud.len() + pauses.sum::<usize>() + edges;
    let seconds = windows as f64 / WINDOWS_PER_SECOND as f64;
    let speech = (seconds * FRAMES_PER_SECOND as f64).round_ties_even() as usize;
    speech.clamp(1, frames)
}

/// What was said, with a little silence on each side and without noise of the codec at the edges.
pub(crate) fn without_silence(sound: &[f32]) -> &[f32] {
    let cut = (CUT_AT_THE_END * f64::from(SAMPLE_RATE)) as usize;
    let sound = &sound[..sound.len().saturating_sub(cut)];
    let loud = loud_windows(sound, 1.0);
    let mut sounds: Vec<&[usize]> = loud.chunk_by(|a, b| b - a <= GAP).collect();
    if sounds.len() > 1 && sounds[0].len() <= BURST {
        sounds.remove(0);
    }
    if sounds.len() > 1 && sounds.last().is_some_and(|last| last.len() <= BURST) {
        sounds.pop();
    }
    let (Some(first), Some(last)) = (
        sounds.first().and_then(|first| first.first()),
        sounds.last().and_then(|last| last.last()),
    ) else {
        return sound;
    };
    let start = first.saturating_sub(KEPT_SILENCE) * WINDOW;
    let end = (last + 1 + KEPT_SILENCE) * WINDOW;
    &sound[start..end.min(sound.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice() -> Voice {
        Voice {
            language: "en".into(),
            transcript: "Hello there, this is how I talk.".into(),
            frames: 100,
            speech_frames: None,
            codes: Vec::new(),
        }
    }

    #[test]
    fn a_long_text_is_read_in_whole_sentences() {
        let text = "This is one sentence of the text. Is this another one? Yes! ".repeat(20);
        let pieces = split(text.trim(), &voice());
        assert!(pieces.len() > 3, "{}", pieces.len());
        assert_eq!(pieces.join(" "), text.trim());
        assert!(pieces.iter().all(|piece| piece.ends_with(['.', '?', '!'])));
        assert_eq!(split("Short.", &voice()), ["Short."]);
    }

    #[test]
    fn silence_and_a_burst_at_the_end_are_cut_off() {
        let rate = SAMPLE_RATE as usize;
        let mut sound = vec![0.0; 3 * rate];
        sound[rate..2 * rate].fill(0.3);
        sound[2 * rate + rate / 2..2 * rate + rate / 2 + 1200].fill(0.3);
        assert_eq!(without_silence(&sound).len(), rate + rate / 5);
    }
}
