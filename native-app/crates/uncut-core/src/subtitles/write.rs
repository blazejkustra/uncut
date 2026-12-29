use std::sync::LazyLock;

use uncut_compat::number::round;
use uncut_compat::pattern::{self, Regex};
use uncut_compat::text::trim;
use uncut_model::{Frame, ItemType};

use super::{SubtitleFormat, is_subtitle_track};
use crate::captions::{Card, Cards, SPOKEN, on_one_line, shown_languages};
use crate::plan::Desk;

static BOLD: LazyLock<Regex> = LazyLock::new(|| compiled(r"\*\*([\s\S]+?)\*\*"));
static ACCENT: LazyLock<Regex> = LazyLock::new(|| compiled(r"\[\[([\s\S]+?)\]\]"));
static MONO: LazyLock<Regex> = LazyLock::new(|| compiled("`([^`]*)`"));

/// A text over the frames [from, to) of the timeline, with "\n" between its lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub from: Frame,
    pub to: Frame,
    pub text: String,
}

/// The cards of all captions and the texts of all subtitle tracks that show, in timeline order. Of
/// two languages in the picture the main one.
pub fn cues_of(desk: &Desk) -> Vec<Cue> {
    cues_in(desk, None)
}

/// The same in one language: [`SPOKEN`], or that of a translation, which subtitle tracks have none
/// of.
pub fn cues_in(desk: &Desk, language: Option<&str>) -> Vec<Cue> {
    let is_translation = language.is_some_and(|language| language != SPOKEN);
    let duration = desk.layout().duration;
    let mut cues = Vec::new();
    let mut add = |from: Frame, to: Frame, text: &str| {
        let (from, to) = (from.max(0.0), to.min(duration));
        let lines = text.split('\n').map(on_one_line);
        let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
        if to > from && !lines.is_empty() {
            let text = lines.join("\n");
            cues.push(Cue { from, to, text });
        }
    };
    for spot in desk.spots() {
        if spot.track.hidden == Some(true) {
            continue;
        }
        let text = spot.item.text.as_ref();
        match spot.item.item_type {
            ItemType::Captions => {
                let language = match language {
                    Some(SPOKEN) => None,
                    Some(language) => Some(language),
                    None => shown_languages(spot.item)[0],
                };
                let cards = Cards::in_language(desk.project(), spot.item, language);
                for card in cards.as_slice() {
                    add(card.from, card.to, &card.line_texts().join("\n"));
                }
            }
            ItemType::Text if !is_translation && is_subtitle_track(spot.track) => {
                if let Some(text) = text {
                    add(spot.start, spot.end(), &without_markup(text));
                }
            }
            _ => {}
        }
    }
    cues.sort_by(|a, b| a.from.total_cmp(&b.from));
    cues
}

impl Card {
    /// The text of each line.
    pub fn line_texts(&self) -> Vec<String> {
        let mut words = self.words.iter().map(|word| word.text.as_str());
        let lines = self.lines.iter();
        lines
            .map(|count| words.by_ref().take(*count).collect::<Vec<_>>().join(" "))
            .collect()
    }
}

fn compiled(pattern: &str) -> Regex {
    pattern::compile(pattern).expect("a fixed pattern compiles")
}

/// A text without the marks for bold, the accent color and mono.
fn without_markup(text: &str) -> String {
    let text = BOLD.replace_all(text, "$1");
    let text = ACCENT.replace_all(&text, "$1");
    let text = MONO.replace_all(&text, "$1");
    text.replace('\u{200B}', "")
}

/// The cues with those that overlap stacked into one, as a track in a video needs them.
pub fn without_overlaps(cues: &[Cue]) -> Vec<Cue> {
    let mut edges: Vec<_> = cues.iter().flat_map(|cue| [cue.from, cue.to]).collect();
    edges.sort_by(f64::total_cmp);
    edges.dedup();
    let mut flat: Vec<Cue> = Vec::new();
    // Those that start before the stretch at hand and haven't ended, in the order of the list.
    let mut showing: Vec<&Cue> = Vec::new();
    let mut waiting = cues.iter().peekable();
    let is_in_order = cues.is_sorted_by(|a, b| a.from <= b.from);
    for stretch in edges.windows(2) {
        let (from, to) = (stretch[0], stretch[1]);
        if is_in_order {
            showing.retain(|cue| cue.to > from);
            while let Some(cue) = waiting.next_if(|cue| cue.from <= from) {
                showing.push(cue);
            }
        } else {
            showing = cues.iter().collect();
        }
        let covering = showing
            .iter()
            .filter(|cue| cue.from <= from && cue.to >= to);
        let text: Vec<_> = covering.map(|cue| cue.text.as_str()).collect();
        let text = text.join("\n");
        if text.is_empty() {
            continue;
        }
        match flat.last_mut() {
            Some(last) if last.to == from && last.text == text => last.to = to,
            _ => flat.push(Cue { from, to, text }),
        }
    }
    flat
}

/// A frame as a file has it: `00:01:02,345`, with a full stop in WebVTT.
pub fn time_text(frame: Frame, fps: f64, format: SubtitleFormat) -> String {
    let milliseconds = round(frame * 1000.0 / fps).max(0.0) as u64;
    let seconds = milliseconds / 1000;
    let mark = match format {
        SubtitleFormat::Srt => ',',
        SubtitleFormat::Vtt => '.',
    };
    format!(
        "{:02}:{:02}:{:02}{mark}{:03}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        milliseconds % 1000
    )
}

/// The cues as the text of a file.
pub fn write_subtitles(cues: &[Cue], fps: f64, format: SubtitleFormat) -> String {
    let blocks = cues.iter().enumerate().map(|(index, cue)| {
        let from = time_text(cue.from, fps, format);
        let to = time_text(cue.to, fps, format);
        let text = file_text(&cue.text, format);
        match format {
            SubtitleFormat::Srt => format!("{}\n{from} --> {to}\n{text}", index + 1),
            SubtitleFormat::Vtt => format!("{from} --> {to}\n{text}\n\n"),
        }
    });
    let blocks: Vec<_> = blocks.collect();
    match format {
        SubtitleFormat::Srt if blocks.is_empty() => String::new(),
        SubtitleFormat::Srt => blocks.join("\n\n") + "\n",
        SubtitleFormat::Vtt => format!("WEBVTT\n\n{}", blocks.concat()),
    }
}

/// The text without what would end a cue or read as a time.
fn file_text(text: &str, format: SubtitleFormat) -> String {
    let lines = text.split('\n').map(|line| trim(line).replace("-->", "->"));
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    let text = lines.join("\n");
    match format {
        SubtitleFormat::Srt => text,
        SubtitleFormat::Vtt => text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;"),
    }
}
