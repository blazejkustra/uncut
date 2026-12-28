//! The cards of a translation: its texts over the time in which their words are heard.

use std::collections::{BTreeMap, HashSet};

use uncut_compat::number::round;
use uncut_model::{CaptionLanguage, CaptionTranslation, Frame, Item, Project};

use super::cards::{Texts, ends_sentence, heard_words, is_wide, letters_in, timed};
use super::settings::CaptionSettings;
use super::{CardWord, Cards, on_one_line, without_marks};
use crate::transcript::HeardWord;

/// In place of a language: the words as they are spoken.
pub const SPOKEN: &str = "spoken";
/// Letters a second that can be read.
pub(super) const READING_SPEED: f64 = 17.0;
/// The longest a translated card stays.
const LONGEST_SECONDS: f64 = 6.0;
/// A silence this long ends a card.
const PAUSE_SECONDS: f64 = 1.0;
/// A sentence this long has its own cards.
const SENTENCE_SECONDS: f64 = 1.0;

/// The cards of one language in the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownCards {
    /// None for the spoken one.
    pub language: Option<String>,
    pub cards: Cards,
}

/// The languages in the picture, the main one first. None is the spoken one.
pub fn shown_languages(item: &Item) -> Vec<Option<&str>> {
    let shown = item.shown.iter().flatten().filter_map(|language| {
        if language == SPOKEN {
            return Some(None);
        }
        let known = translation_of(item, language)?;
        Some(Some(known.language.as_str()))
    });
    let mut shown: Vec<_> = shown.take(2).collect();
    shown.dedup();
    if shown.is_empty() {
        shown.push(None);
    }
    shown
}

pub fn translation_of<'a>(item: &'a Item, language: &str) -> Option<&'a CaptionLanguage> {
    let mut translations = item.translations.iter().flatten();
    translations.find(|translation| translation.language == language)
}

impl Cards {
    /// The cards in a language, None for the spoken one. There are none in a language that the
    /// captions don't have.
    pub fn in_language(project: &Project, item: &Item, language: Option<&str>) -> Self {
        match language {
            None => Self::new(project, item),
            Some(language) => translation_of(item, language)
                .map(|translation| Self::translated(project, item, &translation.cards))
                .unwrap_or_default(),
        }
    }

    /// The cards of every language in the picture, the main one first.
    pub fn shown(project: &Project, item: &Item) -> Vec<ShownCards> {
        let languages = shown_languages(item).into_iter();
        languages
            .map(|language| ShownCards {
                language: language.map(str::to_owned),
                cards: Self::in_language(project, item, language),
            })
            .collect()
    }

    fn translated(project: &Project, item: &Item, cards: &[CaptionTranslation]) -> Self {
        let mut heard = heard_words(project, item);
        let texts = Texts::new(item, &heard);
        heard.retain(|word| texts.of(word.index).is_some());
        heard.sort_by(|a, b| a.from.total_cmp(&b.from));
        let settings = CaptionSettings::new(item, &project.canvas, project.theme.as_ref());
        let settings = CaptionSettings {
            seconds: settings.seconds.max(LONGEST_SECONDS),
            ..settings
        };
        let mut drafts = Vec::new();
        for (card, words) in by_card(cards, heard) {
            for play in plays(words) {
                let spoken = Spoken::new(&play, project.canvas.fps);
                for (last, phrase) in spoken.phrases(&card.text, &settings) {
                    let settings = settings_for(&settings, &card.text);
                    drafts.extend(settings.cards_in(project.canvas.fps, last, phrase));
                }
            }
        }
        drafts.sort_by(|one, other| one.words[0].from.total_cmp(&other.words[0].from));
        Self(timed(drafts, project, item, Some(READING_SPEED)))
    }
}

/// A line holds half as many wide letters.
fn settings_for(settings: &CaptionSettings, text: &str) -> CaptionSettings {
    let is_wide = text.chars().any(is_wide);
    CaptionSettings {
        line_length: settings.line_length / if is_wide { 2 } else { 1 },
        ..*settings
    }
}

/// The heard words of each card, in timeline order.
fn by_card<'a, 'b>(
    cards: &'b [CaptionTranslation],
    heard: Vec<HeardWord<'a>>,
) -> Vec<(&'b CaptionTranslation, Vec<HeardWord<'a>>)> {
    let starts: BTreeMap<usize, &CaptionTranslation> = cards
        .iter()
        .map(|card| (card.from as usize, card))
        .collect();
    let mut words: BTreeMap<usize, Vec<HeardWord>> = BTreeMap::new();
    for word in heard {
        let card = starts.range(..=word.index).next_back();
        if let Some((start, card)) = card
            && word.index <= card.to as usize
        {
            words.entry(*start).or_default().push(word);
        }
    }
    let words = words.into_iter();
    words
        .map(|(start, words)| (starts[&start], words))
        .collect()
}

/// The times a card is played: the words that go on in their order. Of parts that were moved apart
/// only the longest shows the card, and words that are played again show it again.
fn plays(words: Vec<HeardWord>) -> Vec<Vec<HeardWord>> {
    let mut plays: Vec<Vec<HeardWord>> = Vec::new();
    for word in words {
        match plays.last_mut() {
            Some(play) if play.last().is_some_and(|last| last.index < word.index) => {
                play.push(word);
            }
            _ => plays.push(vec![word]),
        }
    }
    plays.sort_by_key(|play| std::cmp::Reverse(play.len()));
    let most = plays.first().map_or(0, Vec::len);
    let mut shown: HashSet<usize> = HashSet::new();
    plays.retain(|play| {
        let is_again = play.iter().any(|word| shown.contains(&word.index));
        let shows = shown.is_empty() || (is_again && play.len() * 2 >= most);
        if shows {
            shown.extend(play.iter().map(|word| word.index));
        }
        shows
    });
    plays
}

/// A stretch of speech without a pause.
struct Stretch<'a> {
    from: Frame,
    to: Frame,
    last: HeardWord<'a>,
}

/// The time in which a card is spoken.
struct Spoken<'a, 'b> {
    words: &'b [HeardWord<'a>],
    stretches: Vec<Stretch<'a>>,
    fps: f64,
}

impl<'a, 'b> Spoken<'a, 'b> {
    fn new(words: &'b [HeardWord<'a>], fps: f64) -> Self {
        let mut stretches: Vec<Stretch> = Vec::new();
        for word in words {
            match stretches.last_mut() {
                Some(stretch) if word.from - stretch.to < PAUSE_SECONDS * fps => {
                    stretch.to = stretch.to.max(word.to);
                    stretch.last = word.clone();
                }
                _ => stretches.push(Stretch {
                    from: word.from,
                    to: word.to.max(word.from + 1.0),
                    last: word.clone(),
                }),
            }
        }
        Self {
            words,
            stretches,
            fps,
        }
    }

    /// The words of a text at the time they'd be said: as far on in the speech as they are in the
    /// text. A phrase ends at a pause and at the end of a sentence, and has the last word heard in it.
    fn phrases(
        &self,
        text: &str,
        settings: &CaptionSettings,
    ) -> Vec<(&HeardWord<'a>, Vec<CardWord>)> {
        let texts = words_of(text, settings.line_length);
        let letters: usize = texts.iter().map(|text| letters_in(text)).sum();
        let length: Frame = self.stretches.iter().map(|part| part.to - part.from).sum();
        let mut before = 0;
        let mut phrases: Vec<(usize, Vec<CardWord>)> = Vec::new();
        for text in texts {
            let own = letters_in(&text);
            let at = |letter: usize| letter as f64 / letters as f64 * length;
            let (stretch, from, to) = self.place(at(before), at(before + own));
            before += own;
            let word = CardWord {
                index: self.heard_at(from),
                text,
                from,
                to,
            };
            match phrases.last_mut() {
                Some((last, phrase)) if *last == stretch => phrase.push(word),
                _ => phrases.push((stretch, vec![word])),
            }
        }
        let phrases = phrases.into_iter().flat_map(|(stretch, phrase)| {
            let last = &self.stretches[stretch].last;
            let sentences = self.sentences(phrase).into_iter();
            sentences.map(move |sentence| (last, sentence))
        });
        phrases.collect()
    }

    /// The stretch that holds the middle of a part of the speech, and the part's frames in it.
    fn place(&self, from: Frame, to: Frame) -> (usize, Frame, Frame) {
        let middle = f64::midpoint(from, to);
        let mut before = 0.0;
        let last = self.stretches.len() - 1;
        for (index, stretch) in self.stretches.iter().enumerate() {
            let length = stretch.to - stretch.from;
            if middle < before + length || index == last {
                let frame = |at: Frame| stretch.from + round((at - before).clamp(0.0, length));
                return (index, frame(from), frame(to));
            }
            before += length;
        }
        unreachable!("a card has words, so it has a stretch")
    }

    fn heard_at(&self, frame: Frame) -> usize {
        let started = self.words.iter().rfind(|word| word.from <= frame);
        started.unwrap_or(&self.words[0]).index
    }

    /// The sentences of a phrase that last long enough for cards of their own.
    fn sentences(&self, words: Vec<CardWord>) -> Vec<Vec<CardWord>> {
        let end = words.last().map_or(0.0, |word| word.to);
        let mut sentences: Vec<Vec<CardWord>> = vec![Vec::new()];
        for word in words {
            let is_long = |from: Frame, to: Frame| to - from >= SENTENCE_SECONDS * self.fps;
            let sentence = sentences
                .last()
                .and_then(|words| words.first().zip(words.last()));
            let is_over = sentence.is_some_and(|(first, last)| {
                ends_sentence(&last.text) && is_long(first.from, last.to) && is_long(word.from, end)
            });
            if is_over {
                sentences.push(Vec::new());
            }
            sentences
                .last_mut()
                .expect("there is always one")
                .push(word);
        }
        sentences
    }
}

/// The words of a text. Scripts without spaces are cut at their marks, or where a line is full.
fn words_of(text: &str, line_length: usize) -> Vec<String> {
    let text = on_one_line(&without_marks(text));
    let most = (line_length / 2).max(2);
    let words = text.split(' ').filter(|word| !word.is_empty());
    words
        .flat_map(|word| match word.chars().any(is_wide) {
            true => wide_parts(word, most),
            false => vec![word.to_owned()],
        })
        .collect()
}

fn wide_parts(word: &str, most: usize) -> Vec<String> {
    const MARKS: [char; 6] = ['、', '。', '，', '！', '？', '；'];
    let mut parts = vec![String::new()];
    for letter in word.chars() {
        let last = parts.last_mut().expect("there is always one");
        let length = last.chars().count();
        let is_full = length >= most || (last.ends_with(MARKS) && length * 2 > most);
        if is_full && !MARKS.contains(&letter) {
            parts.push(letter.to_string());
        } else {
            last.push(letter);
        }
    }
    parts
}
