//! What `transcript_read` and `media_analyze` say of the words.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};
use uncut_compat::json::to_text;
use uncut_compat::number::round;
use uncut_core::transcript::{
    Filler, FillerKind, LEAST_PAUSE, Pause, PauseEdge, Speech, SpeechSounds, fillers_of, pauses_of,
};
use uncut_model::CaptionWord;

use super::shape::{Fields, Frames, Range, Toward, list_in};
use crate::transcript::retakes_of;

const MOST_WORDS_AS_TEXT: usize = 1500;
const MOST_WORDS_ONE_BY_ONE: usize = 500;
const OPENING: usize = 30;
/// A word that is less likely may be another one.
const SURE: f64 = 0.5;

pub(super) const SUMMARY_NOTE: &str = "transcript: transcribed on this Mac (whisper.cpp). This is a summary; transcript_read gives the words with their frames, fillers and pauses.";

pub(super) const NOTE: &str = "Frames are project frames of the media (use them as in): a word runs from start (the frame it begins in) to end (the frame after it), a pause from start to end inside the gap. Text lines start with the index of their first word (w12) and its frames; {braces} mark fillers, (pause 1.2 s) a gap of at least 0.3 s. fillers: kind hesitation (um, uh, yyy, eee: safe to cut) or maybe (discourse words like no, znaczy, you know: judge in context). pauses: silent says whether the sound is below the silence threshold there (from the loudness analysis; absent when it hasn't run); edge start/end is before the first or after the last word. Times come from the speech model and are good to about 0.1 s; look at the frames before a tight cut.";

pub(super) const PHRASES_NOTE: &str = "This take was transcribed phrase by phrase (split at its silences, each phrase on its own, so a misheard stretch can't spread): each text line is one phrase, a retake is a line of its own. A line marked (said again at w37) opens like the later line starting at w37: the speaker started over, so for one take keep that later line and cut the marked one whole (read both first: similar sentences in a row can look alike). Pick the take to keep by its lines and cut whole phrases; caption timing follows the same words.";

pub(super) const OLD_TIMES_NOTE: &str = "An older Uncut made this transcript: its times can be half a second off, most of all at fillers. Before you cut by words, call transcript_read with again: true once, which reads the sound anew (the words may be numbered differently after that).";

const NO_SOUND: &str = "This media has no sound, so there's nothing to transcribe.";

/// Which words to list.
pub(super) struct Reading {
    pub range: Option<(Range, Value)>,
    pub from: usize,
    pub is_word_by_word: bool,
}

/// A cached transcript with what the loudness says of the same sound.
pub(super) struct Heard<'a> {
    result: &'a Value,
    speech: Speech,
}

impl<'a> Heard<'a> {
    /// None for a file without sound.
    pub fn of(result: &'a Value, loudness: Option<&Value>) -> Option<Self> {
        Some(Self {
            result,
            speech: Speech::from_analyses(result, loudness)?,
        })
    }

    fn words(&self) -> &[CaptionWord] {
        &self.speech.transcript.words
    }

    fn fillers(&self) -> Vec<Filler> {
        fillers_of(self.words(), self.speech.transcript.language.as_deref())
    }

    fn phrases(&self) -> Option<Vec<(usize, usize)>> {
        self.result.get("phrases")?;
        Some(spans(self.result, "phrases"))
    }

    /// The phrases that are said again, each with the first word of the last time.
    fn said_again(&self) -> BTreeMap<usize, String> {
        let phrases = self.phrases().unwrap_or_default();
        let words: Vec<_> = self.words().iter().map(|word| word.text.as_str()).collect();
        let retakes = retakes_of(&phrases, &words).into_iter();
        retakes
            .map(|(phrase, last)| (phrase, format!("w{}", phrases[last].0)))
            .collect()
    }

    fn facts(&self, is_cached: bool) -> Fields {
        let result = self.result;
        let named = |key: &str| {
            let name = result[key].as_str().filter(|name| !name.is_empty());
            name.map(str::to_owned)
        };
        Fields::done(is_cached)
            .with("hasAudio", true)
            .maybe("seconds", result.get("seconds").cloned())
            .maybe("language", named("language"))
            .maybe("model", named("model"))
            .with("words", self.words().len())
            .with("segments", list_in(result, "segments").len())
            .maybe("phrases", self.phrases().map(|phrases| phrases.len()))
    }

    fn text_of(&self, first: usize, count: usize) -> String {
        let words = self.words().iter().skip(first).take(count);
        let words: Vec<_> = words.map(|word| word.text.as_str()).collect();
        words.join(" ")
    }
}

/// The first word of each phrase or segment and the one after its last.
fn spans(result: &Value, key: &str) -> Vec<(usize, usize)> {
    let at = |span: &Value, place: usize| span["words"][place].as_u64().unwrap_or(0) as usize;
    let spans = list_in(result, key).iter();
    spans.map(|span| (at(span, 0), at(span, 1))).collect()
}

/// What `media_analyze` says.
pub(super) fn summary(result: &Value, is_cached: bool, loudness: Option<&Value>) -> Value {
    let Some(heard) = Heard::of(result, loudness) else {
        return no_sound(is_cached);
    };
    let fillers = heard.fillers();
    let count = |kind: FillerKind| fillers.iter().filter(|filler| filler.kind == kind).count();
    let pauses = pauses_of(heard.words(), &heard.speech.sounds(), LEAST_PAUSE);
    let paused = pauses
        .iter()
        .fold(0.0, |sum, pause| sum + pause.end - pause.start);
    let retakes = heard.phrases().map(|_| heard.said_again().len());
    let has_words = !heard.words().is_empty();
    heard
        .facts(is_cached)
        .maybe("retakes", retakes)
        .with(
            "fillers",
            json!({
                "hesitation": count(FillerKind::Hesitation),
                "maybe": count(FillerKind::Maybe),
            }),
        )
        .with("pauses", pauses.len())
        .with("pauseSeconds", round(paused * 10.0) / 10.0)
        .maybe("opening", has_words.then(|| heard.text_of(0, OPENING)))
        .into()
}

fn no_sound(is_cached: bool) -> Value {
    Fields::done(is_cached)
        .with("hasAudio", false)
        .with("note", NO_SOUND)
        .into()
}

/// What `transcript_read` says, without the notes on how to read it.
pub(super) fn read(
    result: &Value,
    is_cached: bool,
    loudness: Option<&Value>,
    frames: Frames,
    reading: &Reading,
) -> (Fields, Option<&'static str>) {
    let Some(heard) = Heard::of(result, loudness) else {
        let told = Fields::done(is_cached).with("hasAudio", false);
        return (told, Some(NO_SOUND));
    };
    if heard.words().is_empty() {
        let told = heard.facts(is_cached).with("text", "");
        return (told, Some("No speech was found in it."));
    }
    Page::of(&heard, frames, reading).told(is_cached, reading)
}

/// The words of one answer.
struct Page<'a> {
    heard: &'a Heard<'a>,
    frames: Frames,
    /// The words where they are heard.
    words: Vec<CaptionWord>,
    shown: Vec<usize>,
    /// The first word that is left for the next page.
    next: Option<usize>,
    fillers: Vec<Filler>,
    /// Those next to a shown word.
    pauses: Vec<Pause>,
    again: BTreeMap<usize, String>,
}

impl<'a> Page<'a> {
    fn of(heard: &'a Heard<'a>, frames: Frames, reading: &Reading) -> Self {
        let words = heard.speech.heard().words;
        let sounds = SpeechSounds {
            segments: &[],
            ..heard.speech.sounds()
        };
        let pauses = pauses_of(&words, &sounds, LEAST_PAUSE);
        let range = reading.range.as_ref().map(|(range, _)| *range);
        let most = match reading.is_word_by_word {
            true => MOST_WORDS_ONE_BY_ONE,
            false => MOST_WORDS_AS_TEXT,
        };
        let is_in = |word: &CaptionWord| frames.overlap(word.start, word.end, range);
        let mut shown: Vec<_> = (reading.from..words.len())
            .filter(|index| is_in(&words[*index]))
            .take(most + 1)
            .collect();
        let next = (shown.len() > most).then(|| shown.pop()).flatten();
        let mut page = Self {
            heard,
            frames,
            words,
            shown,
            next,
            fillers: heard.fillers(),
            pauses: Vec::new(),
            again: heard.said_again(),
        };
        let is_beside = |pause: &Pause| page.is_shown(pause.after.unwrap_or(0));
        page.pauses = pauses.into_iter().filter(is_beside).collect();
        page
    }

    fn is_shown(&self, word: usize) -> bool {
        self.shown.binary_search(&word).is_ok()
    }

    fn start(&self, word: usize) -> f64 {
        self.frames.at(self.words[word].start, Toward::Earlier)
    }

    fn end(&self, word: usize) -> f64 {
        let end = self.frames.at(self.words[word].end, Toward::Later);
        end.max(self.start(word) + 1.0)
    }

    fn told(&self, is_cached: bool, reading: &Reading) -> (Fields, Option<&'static str>) {
        let shown = match (self.shown.first(), self.shown.last()) {
            (Some(first), Some(last)) => json!({ "from": first, "to": last }),
            _ => Value::Null,
        };
        let range = reading.range.as_ref().map(|(_, asked)| asked.clone());
        let told = self
            .heard
            .facts(is_cached)
            .maybe("range", range)
            .with("shown", shown);
        let told = match reading.is_word_by_word {
            true => told
                .with("list", self.one_by_one())
                .maybe("phrases", self.told_phrases()),
            false => told.with("text", self.lines().join("\n")),
        };
        let next = self.next.map(|from| {
            let note = format!(
                "More words follow: call transcript_read again with from {from} (and the same range)."
            );
            json!({ "from": from, "note": note })
        });
        let told = told
            .with("fillers", self.told_fillers())
            .with("pauses", self.told_pauses())
            .maybe("next", next);
        let note = match (&reading.range, self.shown.is_empty()) {
            (_, false) => None,
            (Some(_), true) => Some("No words in that range."),
            (None, true) => Some("No words from there."),
        };
        (told, note)
    }

    /// The filler that each word belongs to.
    fn filler_at(&self) -> HashMap<usize, Filler> {
        let of = |filler: &Filler| {
            let filler = *filler;
            (filler.index..filler.index + filler.words).map(move |word| (word, filler))
        };
        self.fillers.iter().flat_map(of).collect()
    }

    fn one_by_one(&self) -> Value {
        let fillers = self.filler_at();
        let stored = list_in(self.heard.result, "words");
        let told = self.shown.iter().map(|&index| {
            let is_unsure = stored[index]["p"].as_f64().is_some_and(|p| p < SURE);
            let filler = fillers.get(&index).map(|filler| name_of(filler.kind));
            let told = Fields::new()
                .with("i", index)
                .with("text", self.words[index].text.as_str())
                .with("start", self.start(index))
                .with("end", self.end(index))
                .maybe("unsure", is_unsure.then_some(true))
                .maybe("filler", filler);
            Value::from(told)
        });
        told.collect()
    }

    fn shown_in(&self, (first, end): (usize, usize)) -> Vec<usize> {
        let shown = self.shown.iter().copied();
        shown.filter(|word| (first..end).contains(word)).collect()
    }

    fn told_phrases(&self) -> Option<Value> {
        let phrases = self.heard.phrases()?.into_iter().enumerate();
        let shown = phrases.filter(|(_, phrase)| !self.shown_in(*phrase).is_empty());
        let told = shown.map(|(place, (first, end))| {
            let told = Fields::new()
                .with("from", format!("w{first}"))
                .with("to", format!("w{}", end - 1))
                .with("start", self.start(first))
                .with("end", self.end(end - 1))
                .maybe("saidAgainAt", self.again.get(&place).cloned());
            Value::from(told)
        });
        Some(told.collect())
    }

    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let is_first = |pause: &&Pause| pause.edge == Some(PauseEdge::Start);
        if let Some(pause) = self.pauses.iter().find(is_first) {
            lines.push(format!("({} before the first word)", length_of(pause)));
        }
        let fillers = self.filler_at();
        let segments = || spans(self.heard.result, "segments");
        let spans = self.heard.phrases().unwrap_or_else(segments);
        for (place, span) in spans.into_iter().enumerate() {
            let words = self.shown_in(span);
            let (Some(first), Some(last)) = (words.first(), words.last()) else {
                continue;
            };
            let said: Vec<_> = words
                .iter()
                .map(|word| self.said(*word, fillers.get(word)))
                .collect();
            let again = self.again.get(&place);
            let mark = again.map_or(String::new(), |at| format!("(said again at {at}) "));
            lines.push(format!(
                "w{first} [{}–{}] {mark}{}",
                self.start(*first),
                self.end(*last),
                said.join(" ")
            ));
        }
        lines
    }

    fn said(&self, word: usize, filler: Option<&Filler>) -> String {
        let mut text = self.words[word].text.clone();
        if filler.is_some_and(|filler| filler.index == word) {
            text = format!("{{{text}");
        }
        if filler.is_some_and(|filler| filler.index + filler.words == word + 1) {
            text.push('}');
        }
        let pauses = self.pauses.iter();
        for pause in pauses.filter(|pause| pause.after == Some(word)) {
            text = format!("{text} ({})", length_of(pause));
        }
        text
    }

    fn told_fillers(&self) -> Value {
        let fillers = self.fillers.iter();
        fillers
            .filter(|filler| self.is_shown(filler.index))
            .map(|filler| {
                json!({
                    "i": filler.index,
                    "n": filler.words,
                    "text": self.heard.text_of(filler.index, filler.words),
                    "start": self.start(filler.index),
                    "end": self.end(filler.index + filler.words - 1),
                    "kind": name_of(filler.kind),
                })
            })
            .collect()
    }

    fn told_pauses(&self) -> Value {
        let told = self.pauses.iter().map(|pause| {
            let after = pause.after.map_or(json!(-1), |after| json!(after));
            let edge = pause.edge.map(|edge| match edge {
                PauseEdge::Start => "start",
                PauseEdge::End => "end",
            });
            let told = Fields::new()
                .with("start", self.frames.at(pause.start, Toward::Later))
                .with("end", self.frames.at(pause.end, Toward::Earlier))
                .with("startSeconds", pause.start)
                .with("endSeconds", pause.end)
                .with("after", after)
                .maybe("edge", edge)
                .maybe("silent", pause.is_silent);
            Value::from(told)
        });
        told.collect()
    }
}

fn name_of(kind: FillerKind) -> &'static str {
    match kind {
        FillerKind::Hesitation => "hesitation",
        FillerKind::Maybe => "maybe",
    }
}

fn length_of(pause: &Pause) -> String {
    let seconds = round((pause.end - pause.start) * 10.0) / 10.0;
    format!("pause {} s", to_text(&json!(seconds)))
}
