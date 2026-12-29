use std::collections::{HashMap, HashSet};
use std::ops::Range;

use uncut_compat::number::round;
use uncut_compat::text::utf16_len;
use uncut_model::timeline::{gap_of, main_starts, resolve_starts};
use uncut_model::{Frame, Item, ItemType, Project};

use super::cover::covers_film;
use super::on_one_line;
use super::settings::CaptionSettings;
use super::sources::sources_in;
use crate::transcript::{HeardWord, Transcripts, begins_after_fillers, words_in, words_on_main};

/// How long a card stays after its last word, in seconds.
const HOLD_SECONDS: f64 = 0.3;
/// Cards closer than this follow each other without a gap, so that they don't flicker.
const BRIDGE_SECONDS: f64 = 0.5;
/// A card stays at least this long while the next one leaves it room.
const LEAST_SECONDS: f64 = 0.7;
/// A pause this many times as long as one that starts a card does so also for a single word.
const SHORT_PAUSE: f64 = 3.0;
const SECONDS_SLACK: f64 = 1e-9;
const FRAME_SLACK: f64 = 1e-9;

const SENTENCE_ENDS: [char; 4] = ['.', '?', '!', '…'];
const CLAUSE_ENDS: [char; 5] = [',', ';', ':', '–', '—'];
/// How much a card that ends with a clause is worth, as a part of the square of a full one.
const CLAUSE_WORTH: f64 = 0.08;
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
pub struct Cards(pub(super) Vec<Card>);

impl Cards {
    pub fn new(project: &Project, item: &Item) -> Self {
        let heard = heard_words(project, item);
        if heard.is_empty() {
            return Self::default();
        }
        let settings = CaptionSettings::new(item, &project.canvas, project.theme.as_ref());
        let texts = Texts::new(item, &heard);
        let heard = by_clip(heard);
        let mut cards: Vec<_> = heard
            .chunk_by(|a, b| a.clip == b.clip)
            .flat_map(|words| Grouping::new(&settings, project.canvas.fps, &texts).cards_of(words))
            .collect();
        cards.sort_by(|one, other| one.words[0].from.total_cmp(&other.words[0].from));
        Self(timed(cards, project, item, None))
    }

    pub fn as_slice(&self) -> &[Card] {
        &self.0
    }

    /// The card at a frame.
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
pub(super) fn heard_words<'a>(project: &'a Project, item: &'a Item) -> Vec<HeardWord<'a>> {
    let words = item.words.as_deref().unwrap_or_default();
    let sources = sources_in(item);
    if sources.is_empty() {
        return Vec::new();
    }
    let transcripts = sources.iter();
    let transcripts: Transcripts = transcripts
        .map(|(source, places)| (*source, &words[places.clone()]))
        .collect();
    let mut heard = if item.any_track == Some(true) {
        let followed = sources
            .iter()
            .flat_map(|(source, _)| followed(project, source));
        words_in(project, &transcripts, &followed.collect())
    } else {
        words_on_main(project, &transcripts)
    };
    let firsts: HashMap<_, _> = sources
        .iter()
        .map(|(source, places)| (*source, places.start))
        .collect();
    for word in &mut heard {
        word.index += firsts[word.media];
    }
    heard
}

/// The words of each clip one after another: two that speak at once have theirs in turns.
fn by_clip(mut heard: Vec<HeardWord>) -> Vec<HeardWord> {
    let mut places = HashMap::new();
    for word in &heard {
        let next = places.len();
        places.entry(word.clip).or_insert(next);
    }
    heard.sort_by_key(|word| places[word.clip]);
    heard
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
pub(super) struct Texts<'a> {
    item: &'a Item,
    /// The last correction of each word.
    corrections: HashMap<usize, &'a str>,
    heard: HashSet<usize>,
}

impl<'a> Texts<'a> {
    pub fn new(item: &'a Item, heard: &[HeardWord]) -> Self {
        let corrections = item.edits.iter().flatten();
        let heard = heard.iter().map(|word| word.index);
        Self {
            item,
            corrections: corrections
                .map(|edit| (edit.word as usize, edit.text.as_str()))
                .collect(),
            heard: heard.collect(),
        }
    }

    /// None for a word that doesn't show.
    pub fn of(&self, index: usize) -> Option<String> {
        let word = self.item.words.as_ref()?.get(index)?;
        let correction = self.corrections.get(&index).copied();
        let hides_fillers = self.item.hide_fillers == Some(true);
        if hides_fillers && word.filler == Some(true) && correction.is_none() {
            return None;
        }
        let text = on_one_line(&without_marks(correction.unwrap_or(&word.text)));
        let gone = |place: usize| self.gone_filler(place);
        let capital = begins_after_fillers(&text, index, gone).filter(|_| correction.is_none());
        let text = capital.unwrap_or(text);
        (!text.is_empty()).then_some(text)
    }

    /// The text of a filler that doesn't show any more.
    fn gone_filler(&self, place: usize) -> Option<&'a str> {
        let word = self.item.words.as_ref()?.get(place)?;
        let is_gone = self.item.hide_fillers == Some(true) || !self.heard.contains(&place);
        let is_gone = is_gone && !self.corrections.contains_key(&place);
        (word.filler == Some(true) && is_gone).then_some(&*word.text)
    }
}

/// The text without anything that would be read as markup.
pub(crate) fn without_marks(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut before = None;
    for character in text.chars() {
        let is_repeated = before == Some(character) && matches!(character, '*' | '[' | ']');
        if !is_repeated {
            plain.push(if character == '`' { '\'' } else { character });
        }
        before = Some(character);
    }
    plain
}

/// A card before it has its frames.
pub(super) struct Draft<'a> {
    clip: &'a str,
    source: &'a str,
    pub words: Vec<CardWord>,
    /// How many of the words each line has.
    lines: Vec<usize>,
}

/// Words without a pause between them.
struct Phrase {
    words: Vec<CardWord>,
    /// Only a short pause is before it, so that a word isn't left alone for it.
    may_join: bool,
}

impl Phrase {
    fn is_lone(&self) -> bool {
        self.words.len() == 1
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
        let mut whole: Vec<Phrase> = Vec::new();
        for phrase in self.phrases(words) {
            match whole.last_mut() {
                Some(last) if phrase.may_join && (last.is_lone() || phrase.is_lone()) => {
                    last.words.extend(phrase.words);
                }
                _ => whole.push(phrase),
            }
        }
        let cards = whole.into_iter();
        cards
            .flat_map(|phrase| self.settings.cards_in(self.fps, &words[0], phrase.words))
            .collect()
    }

    /// The words between two places where a card must end: a pause, the end of a sentence, or a
    /// break that was set.
    fn phrases(&self, words: &[HeardWord<'a>]) -> Vec<Phrase> {
        let mut phrases: Vec<Phrase> = Vec::new();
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
            let last = phrases.last().and_then(|phrase| phrase.words.last());
            let is_over = last.is_none_or(|last| ends_sentence(&last.text));
            let goes_on = !is_over && !self.breaks.contains(&word.index);
            match phrases.last_mut() {
                Some(phrase) if goes_on && !is_paused => phrase.words.push(word),
                _ => phrases.push(Phrase {
                    may_join: goes_on && silence < self.settings.pause * SHORT_PAUSE,
                    words: vec![word],
                }),
            }
        }
        phrases
    }
}

impl CaptionSettings {
    /// As few cards as hold the words, each about as long as the others.
    pub(super) fn cards_in<'a>(
        &self,
        fps: f64,
        heard: &HeardWord<'a>,
        words: Vec<CardWord>,
    ) -> Vec<Draft<'a>> {
        let text = PhraseText::new(&words);
        let cards = evenly(words.len(), |from, to| {
            let seconds = (words[to - 1].to - words[from].from) / fps;
            let is_short = seconds <= self.seconds + SECONDS_SLACK;
            let has_room = text.lines_from(from, to, self) <= self.lines;
            let fits = to - from == 1 || (is_short && has_room);
            let most = self.line_length * self.lines;
            fits.then(|| text.unevenness(from, to, most))
        });
        let mut words = words.into_iter();
        let cards = cards.into_iter().map(|card| Draft {
            clip: heard.clip,
            source: heard.media,
            lines: self.lines_in(&text, &card),
            words: words.by_ref().take(card.len()).collect(),
        });
        cards.collect()
    }

    fn lines_in(&self, text: &PhraseText, card: &Range<usize>) -> Vec<usize> {
        let lines = evenly(card.len(), |from, to| {
            let (from, to) = (card.start + from, card.start + to);
            let fits = to - from == 1 || text.is_line(from, to, self);
            fits.then(|| text.unevenness(from, to, self.line_length))
        });
        lines.iter().map(Range::len).collect()
    }
}

/// How long the words of a phrase are.
struct PhraseText {
    /// The length of the words before each one, with a space after every word.
    before: Vec<usize>,
    ends_clause: Vec<bool>,
}

impl PhraseText {
    fn new(words: &[CardWord]) -> Self {
        let mut before = vec![0];
        for word in words {
            before.push(before[before.len() - 1] + utf16_len(&word.text) + 1);
        }
        let ends_clause = |word: &CardWord| ends_clause(&word.text) || ends_sentence(&word.text);
        Self {
            before,
            ends_clause: words.iter().map(ends_clause).collect(),
        }
    }

    fn length(&self, from: usize, to: usize) -> usize {
        self.before[to] - self.before[from] - 1
    }

    fn is_line(&self, from: usize, to: usize, settings: &CaptionSettings) -> bool {
        let most_words = settings.words.unwrap_or(usize::MAX);
        self.length(from, to) <= settings.line_length && to - from <= most_words
    }

    /// How many lines the words need.
    fn lines_from(&self, from: usize, to: usize, settings: &CaptionSettings) -> usize {
        let mut lines = 1;
        let mut start = from;
        for at in from + 1..to {
            if !self.is_line(start, at + 1, settings) {
                lines += 1;
                start = at;
            }
        }
        lines
    }

    /// Least in sum when all parts are of one length. A part that ends with a clause may be a
    /// little longer or shorter for it.
    fn unevenness(&self, from: usize, to: usize, most: usize) -> f64 {
        let length = self.length(from, to) as f64;
        let bonus = if self.ends_clause[to - 1] {
            (most as f64).powi(2) * CLAUSE_WORTH
        } else {
            0.0
        };
        length * length - bonus
    }
}

/// Splits `count` things into as few parts as possible, and of those ways takes the one with the
/// least cost. `cost` is None for a part that is too big, and so is every bigger one.
pub(super) fn evenly(
    count: usize,
    cost: impl Fn(usize, usize) -> Option<f64>,
) -> Vec<Range<usize>> {
    // From each thing on: how many parts, what they cost, and where the first of them ends.
    let mut best = vec![(0, 0.0, count); count + 1];
    for from in (0..count).rev() {
        let ways = (from + 1..=count).map_while(|to| {
            let (parts, rest, _) = best[to];
            cost(from, to).map(|own| (parts + 1, own + rest, to))
        });
        let least = ways.min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        best[from] = least.unwrap_or((best[from + 1].0 + 1, 0.0, from + 1));
    }
    let mut parts = Vec::new();
    let mut from = 0;
    while from < count {
        let to = best[from].2;
        parts.push(from..to);
        from = to;
    }
    parts
}

pub(super) fn ends_clause(word: &str) -> bool {
    word.trim_end_matches(CLOSERS).ends_with(CLAUSE_ENDS)
}

pub(super) fn ends_sentence(word: &str) -> bool {
    let closed = word.trim_end_matches(CLOSERS);
    let lower = word.to_lowercase();
    closed.ends_with(SENTENCE_ENDS) && !ABBREVIATIONS.contains(&lower.trim_end_matches(CLOSERS))
}

/// Gives the cards their frames, inside the captions' own. With a reading speed, in letters a second,
/// they stay as long as reading takes where the next one leaves them the time.
pub(super) fn timed(
    drafts: Vec<Draft>,
    project: &Project,
    item: &Item,
    reading_speed: Option<f64>,
) -> Vec<Card> {
    let fps = project.canvas.fps;
    let hold = round(HOLD_SECONDS * fps);
    let least = round(LEAST_SECONDS * fps);
    let limits = limits(project, item);
    let window = window_of(project, item);
    let next_starts: Vec<_> = drafts
        .iter()
        .skip(1)
        .map(|card| card.words[0].from)
        .collect();
    let mut cards = Vec::with_capacity(drafts.len());
    for (index, draft) in drafts.into_iter().enumerate() {
        let from = draft.words[0].from;
        let heard_until = draft.words.iter().map(|word| word.to).fold(from, f64::max);
        let reading = reading_speed.map_or(0.0, |speed| {
            let letters: usize = draft.words.iter().map(|word| letters_in(&word.text)).sum();
            (letters as f64 / speed * fps).ceil()
        });
        let least = least.max(reading);
        let mut to = (from + 1.0).max(heard_until + hold).max(from + least);
        if let Some(next) = next_starts.get(index).copied()
            && next - to < BRIDGE_SECONDS * fps
        {
            to = next.max(from + 1.0);
        }
        if let Some(limit) = limits.get(&(draft.source, draft.clip)) {
            to = to.min(*limit).max(from + 1.0);
        }
        let (words, lines) = heard_in(&window, draft.words, &draft.lines);
        let (from, to) = (from.max(window.start), to.min(window.end));
        if from < to && !words.is_empty() {
            cards.push(Card {
                from,
                to,
                clip: draft.clip.to_owned(),
                words,
                lines,
            });
        }
    }
    cards
}

/// The frames that captions show in.
pub(super) fn window_of(project: &Project, item: &Item) -> Range<Frame> {
    if covers_film(project, item) {
        return f64::NEG_INFINITY..f64::INFINITY;
    }
    let start = item.start.unwrap_or(0.0);
    start..start + item.duration
}

/// How long a word and the space after it take to read. A letter of Chinese or Japanese is worth
/// two.
pub(super) fn letters_in(word: &str) -> usize {
    let letters = word
        .chars()
        .map(|letter| if is_wide(letter) { 2 } else { 1 });
    letters.sum::<usize>() + 1
}

/// Letters of the scripts that are written without spaces.
pub(super) fn is_wide(letter: char) -> bool {
    matches!(letter, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}')
}

/// The words of a card that are heard in these frames, and how many of them each line has.
fn heard_in(
    window: &Range<Frame>,
    words: Vec<CardWord>,
    lines: &[usize],
) -> (Vec<CardWord>, Vec<usize>) {
    let mut words = words.into_iter();
    let mut kept = Vec::new();
    let mut kept_lines = Vec::new();
    for count in lines {
        let line = words.by_ref().take(*count);
        let line = line.filter(|word| window.contains(&f64::midpoint(word.from, word.to)));
        let before = kept.len();
        kept.extend(line);
        kept_lines.push(kept.len() - before);
    }
    kept_lines.retain(|count| *count > 0);
    (kept, kept_lines)
}

/// Where the cards of a clip end at the latest. No limit where the same source plays on.
fn limits<'a>(project: &'a Project, item: &'a Item) -> HashMap<(&'a str, &'a str), Frame> {
    let mut all = HashMap::new();
    for source in item.captioned_media() {
        let limits = if item.any_track == Some(true) {
            limits_of_followed(project, source)
        } else {
            limits_on_main(project, source)
        };
        let limits = limits.into_iter();
        all.extend(limits.map(|(clip, end)| ((source, clip), end)));
    }
    all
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
