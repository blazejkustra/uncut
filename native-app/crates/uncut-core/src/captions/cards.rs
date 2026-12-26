use std::collections::{HashMap, HashSet};

use uncut_compat::number::round;
use uncut_compat::text::{is_white_space, trim, utf16_len};
use uncut_model::timeline::{gap_of, main_starts, resolve_starts};
use uncut_model::{Frame, Item, ItemType, Project};

use super::settings::CaptionSettings;
use crate::transcript::{HeardWord, Transcripts, words_in, words_on_main};

/// How long a card stays after its last word, in seconds.
const HOLD_SECONDS: f64 = 0.3;
/// Cards closer than this follow each other without a gap, so that they don't flicker.
const BRIDGE_SECONDS: f64 = 0.5;
/// A card stays at least this long while the next one leaves it room.
const LEAST_SECONDS: f64 = 0.7;
const SECONDS_SLACK: f64 = 1e-9;
const FRAME_SLACK: f64 = 1e-9;

const SENTENCE_ENDS: [char; 4] = ['.', '?', '!', '…'];
const CLOSERS: [char; 6] = ['"', '\'', '”', '’', ')', ']'];
/// Words with a full stop that end no sentence.
const ABBREVIATIONS: [&str; 16] = [
    "mr.", "mrs.", "ms.", "dr.", "prof.", "st.", "vs.", "e.g.", "i.e.", "etc.", "jr.", "sr.",
    "inc.", "approx.", "no.", "fig.",
];

/// The words that show together, over the frames [from, to).
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub from: Frame,
    pub to: Frame,
    /// The clip its words are heard in.
    pub clip: String,
    pub words: Vec<CardWord>,
    /// How many of the words each line has.
    pub lines: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardWord {
    /// Its place in the captions' words.
    pub index: usize,
    pub text: String,
    /// Where it's heard.
    pub from: Frame,
    pub to: Frame,
}

/// The cards of a captions item, in timeline order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cards(Vec<Card>);

impl Cards {
    pub fn new(project: &Project, item: &Item) -> Self {
        let heard = heard_words(project, item);
        if heard.is_empty() {
            return Self::default();
        }
        let settings = CaptionSettings::new(item, &project.canvas, project.theme.as_ref());
        let texts = Texts::new(item);
        let cards: Vec<_> = heard
            .chunk_by(|a, b| a.clip == b.clip)
            .flat_map(|words| Grouping::new(&settings, project.canvas.fps, &texts).cards_of(words))
            .collect();
        Self(timed(cards, project, item))
    }

    pub fn as_slice(&self) -> &[Card] {
        &self.0
    }

    /// The card at a frame. Cards of tracks that sound together may overlap: which one shows is then
    /// a matter of this search's steps, and those are the TypeScript app's.
    pub fn at(&self, frame: Frame) -> Option<&Card> {
        let frame = whole(frame);
        let mut cards = self.as_slice();
        while !cards.is_empty() {
            let middle = (cards.len() - 1) / 2;
            let card = &cards[middle];
            if frame < card.from {
                cards = &cards[..middle];
            } else if frame >= card.to {
                cards = &cards[middle + 1..];
            } else {
                return Some(card);
            }
        }
        None
    }
}

impl Card {
    /// The word being said: from its start until the next word's.
    pub fn word_at(&self, frame: Frame) -> usize {
        let frame = whole(frame);
        let started = self.words.iter().rposition(|word| word.from <= frame);
        started.unwrap_or(0)
    }
}

fn whole(frame: Frame) -> Frame {
    (frame + FRAME_SLACK).floor()
}

/// The words of the captions' source that the timeline plays.
fn heard_words<'a>(project: &'a Project, item: &'a Item) -> Vec<HeardWord<'a>> {
    let words = item.words.as_deref().unwrap_or_default();
    let source = item.source.as_deref().filter(|source| !source.is_empty());
    let Some(source) = source.filter(|_| !words.is_empty()) else {
        return Vec::new();
    };
    let transcripts = Transcripts::from([(source, words)]);
    if item.any_track == Some(true) {
        words_in(project, &transcripts, &followed(project, source))
    } else {
        words_on_main(project, &transcripts)
    }
}

/// What captions that follow every track follow: all that sounds of their source.
fn followed<'a>(project: &'a Project, source: &str) -> HashSet<&'a str> {
    let items = project.tracks.iter().flat_map(|track| &track.items);
    items
        .filter(|item| matches!(item.item_type, ItemType::Clip | ItemType::Audio))
        .filter(|item| item.media.as_deref() == Some(source) && item.mute != Some(true))
        .map(|item| item.id.as_str())
        .collect()
}

/// The words as they show.
struct Texts<'a> {
    item: &'a Item,
    /// The last correction of each word.
    corrections: HashMap<usize, &'a str>,
}

impl<'a> Texts<'a> {
    fn new(item: &'a Item) -> Self {
        let corrections = item.edits.iter().flatten();
        Self {
            item,
            corrections: corrections
                .map(|edit| (edit.word as usize, edit.text.as_str()))
                .collect(),
        }
    }

    /// None for a word that doesn't show.
    fn of(&self, index: usize) -> Option<String> {
        let word = self.item.words.as_ref()?.get(index)?;
        let correction = self.corrections.get(&index).copied();
        let hides_fillers = self.item.hide_fillers == Some(true);
        if hides_fillers && word.filler == Some(true) && correction.is_none() {
            return None;
        }
        let text = without_marks(trim(correction.unwrap_or(&word.text)));
        (!text.is_empty()).then_some(text)
    }
}

/// The text without anything that would be read as markup, on one line.
fn without_marks(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut before = None;
    for character in text.chars() {
        let character = if is_white_space(character) {
            ' '
        } else {
            character
        };
        let is_repeated = before == Some(character) && matches!(character, ' ' | '*' | '[' | ']');
        if !is_repeated {
            plain.push(if character == '`' { '\'' } else { character });
        }
        before = Some(character);
    }
    plain
}

/// A card before it has its frames.
struct Draft<'a> {
    clip: &'a str,
    words: Vec<CardWord>,
    lines: Vec<Line>,
}

struct Line {
    length: usize,
    words: usize,
}

impl Line {
    fn starting_with(word: &CardWord) -> Self {
        Self {
            length: utf16_len(&word.text),
            words: 1,
        }
    }
}

/// Puts the words of a clip into cards, one after another.
struct Grouping<'a> {
    settings: &'a CaptionSettings,
    fps: f64,
    texts: &'a Texts<'a>,
    breaks: HashSet<usize>,
}

impl<'a> Grouping<'a> {
    fn new(settings: &'a CaptionSettings, fps: f64, texts: &'a Texts<'a>) -> Self {
        let breaks = texts.item.breaks.iter().flatten();
        Self {
            settings,
            fps,
            texts,
            breaks: breaks.map(|index| *index as usize).collect(),
        }
    }

    fn cards_of(&self, words: &[HeardWord<'a>]) -> Vec<Draft<'a>> {
        let mut cards: Vec<Draft> = Vec::new();
        let mut heard_until = f64::NEG_INFINITY;
        for heard in words {
            let silence = (heard.from - heard_until) / self.fps;
            heard_until = heard_until.max(heard.to);
            let Some(text) = self.texts.of(heard.index) else {
                continue;
            };
            let word = CardWord {
                index: heard.index,
                text,
                from: heard.from,
                to: heard.to,
            };
            let is_paused = silence >= self.settings.pause - SECONDS_SLACK;
            let open = cards
                .last_mut()
                .filter(|card| !is_paused && self.goes_on(card, &word));
            let left_over = match open {
                Some(card) => self.add(card, word),
                None => Some(word),
            };
            if let Some(word) = left_over {
                cards.push(Draft {
                    clip: heard.clip,
                    lines: vec![Line::starting_with(&word)],
                    words: vec![word],
                });
            }
        }
        cards
    }

    fn goes_on(&self, card: &Draft, word: &CardWord) -> bool {
        let is_sentence_over = card
            .words
            .last()
            .is_some_and(|word| ends_sentence(&word.text));
        let seconds = (word.to - card.words[0].from) / self.fps;
        !is_sentence_over
            && !self.breaks.contains(&word.index)
            && seconds <= self.settings.seconds + SECONDS_SLACK
    }

    /// Adds the word to the card's last line or a new one, or gives it back when the card is full.
    fn add(&self, card: &mut Draft, word: CardWord) -> Option<CardWord> {
        let next = Line::starting_with(&word);
        let is_last_line = card.lines.len() >= self.settings.lines;
        let line = card.lines.last_mut()?;
        let length = line.length + 1 + next.length;
        let most_words = self.settings.words.unwrap_or(usize::MAX);
        if length <= self.settings.line_length && line.words < most_words {
            line.length = length;
            line.words += 1;
        } else if is_last_line {
            return Some(word);
        } else {
            card.lines.push(next);
        }
        card.words.push(word);
        None
    }
}

fn ends_sentence(word: &str) -> bool {
    let closed = word.trim_end_matches(CLOSERS);
    let lower = word.to_lowercase();
    closed.ends_with(SENTENCE_ENDS) && !ABBREVIATIONS.contains(&lower.trim_end_matches(CLOSERS))
}

/// Gives the cards their frames, inside the captions' own.
fn timed(drafts: Vec<Draft>, project: &Project, item: &Item) -> Vec<Card> {
    let fps = project.canvas.fps;
    let hold = round(HOLD_SECONDS * fps);
    let least = round(LEAST_SECONDS * fps);
    let limits = limits(project, item);
    let window = if item.covers_main == Some(true) {
        f64::NEG_INFINITY..f64::INFINITY
    } else {
        let start = item.start.unwrap_or(0.0);
        start..start + item.duration
    };
    let next_starts: Vec<_> = drafts
        .iter()
        .skip(1)
        .map(|card| card.words[0].from)
        .collect();
    let mut cards = Vec::with_capacity(drafts.len());
    for (index, draft) in drafts.into_iter().enumerate() {
        let from = draft.words[0].from;
        let heard_until = draft.words.iter().map(|word| word.to).fold(from, f64::max);
        let mut to = (from + 1.0).max(heard_until + hold).max(from + least);
        if let Some(next) = next_starts.get(index).copied()
            && next - to < BRIDGE_SECONDS * fps
        {
            to = next.max(from + 1.0);
        }
        if let Some(limit) = limits.get(draft.clip) {
            to = to.min(*limit).max(from + 1.0);
        }
        let (from, to) = (from.max(window.start), to.min(window.end));
        if from < to {
            cards.push(Card {
                from,
                to,
                clip: draft.clip.to_owned(),
                words: draft.words,
                lines: draft.lines.iter().map(|line| line.words).collect(),
            });
        }
    }
    cards
}

/// Where the cards of a clip end at the latest. No limit where the same source plays on.
fn limits<'a>(project: &'a Project, item: &Item) -> HashMap<&'a str, Frame> {
    let source = item.source.as_deref().unwrap_or_default();
    if item.any_track == Some(true) {
        limits_of_followed(project, source)
    } else {
        limits_on_main(project, source)
    }
}

fn limits_of_followed<'a>(project: &'a Project, source: &str) -> HashMap<&'a str, Frame> {
    let followed = followed(project, source);
    let starts = resolve_starts(&project.tracks);
    let items = project.tracks.iter().flat_map(|track| &track.items);
    let playing: Vec<_> = items
        .filter(|item| followed.contains(item.id.as_str()))
        .map(|item| {
            let start = starts.get(item.id.as_str()).copied().unwrap_or(0.0);
            (item.id.as_str(), start, start + item.duration)
        })
        .collect();
    let plays_on = |id: &str, end: Frame| {
        let mut others = playing.iter().filter(|(other, _, _)| *other != id);
        others.any(|(_, start, _)| *start == end)
    };
    playing
        .iter()
        .filter(|(id, _, end)| !plays_on(id, *end))
        .map(|(id, _, end)| (*id, *end))
        .collect()
}

fn limits_on_main<'a>(project: &'a Project, source: &str) -> HashMap<&'a str, Frame> {
    let Some(main) = project.main_track() else {
        return HashMap::new();
    };
    let plays_on = |index: usize| {
        main.items.get(index + 1).is_some_and(|next| {
            next.item_type == ItemType::Clip
                && next.media.as_deref() == Some(source)
                && gap_of(next) == 0.0
        })
    };
    let starts = main_starts(&main.items);
    let ends = main.items.iter().zip(starts).enumerate();
    ends.filter(|(index, _)| !plays_on(*index))
        .map(|(_, (item, start))| (item.id.as_str(), start + item.duration))
        .collect()
}
