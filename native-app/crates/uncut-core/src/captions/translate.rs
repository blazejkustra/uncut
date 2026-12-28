//! Translating captions: what there is to translate, and the texts put in.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use uncut_model::{CaptionLanguage, CaptionTranslation, Frame, Id, Item, ItemType, Op, Project};

use super::cards::{ends_clause, ends_sentence, evenly, heard_words, letters_in, window_of};
use super::make::to_list;
use super::translated::{READING_SPEED, SPOKEN, shown_languages, translation_of};
use super::{on_captions, on_one_line};
use crate::nesting::flatten_sequences;
use crate::plan::fields::Fields;
use crate::plan::{Desk, Plan, Planned, Spot};
use crate::subtitles::{SubtitleLanguage, language_named};
use crate::transcript::HeardWord;

/// A silence this long, in seconds, ends a card without a sentence's end.
const PAUSE: f64 = 0.8;
const MOST_LETTERS: usize = 160;
const MOST_SECONDS: f64 = 12.0;
/// How much a card that ends with a clause is worth, as a part of the square of a full one.
const CLAUSE_WORTH: f64 = 0.2;
/// A sentence below both of these goes with the one before or after it.
const SHORT_LETTERS: usize = 20;
const SHORT_SECONDS: f64 = 1.2;
/// How far a card may stay in the silence after its words.
const SECONDS_AFTER: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslationState {
    Missing,
    /// The words are others than those that were translated.
    Changed,
    Done,
}

/// A card to translate, or a translated one.
#[derive(Clone, Debug, PartialEq)]
pub struct TranslationCard {
    /// Its first word: `w12`.
    pub id: String,
    pub from: Frame,
    pub to: Frame,
    /// What the words say.
    pub original: String,
    /// Empty when it isn't translated.
    pub text: String,
    /// How many letters can be read while it shows.
    pub room: usize,
    pub state: TranslationState,
    stored: CaptionTranslation,
}

impl TranslationCard {
    pub fn is_open(&self) -> bool {
        self.state != TranslationState::Done
    }

    pub fn letters(&self) -> usize {
        reading_letters(&self.text)
    }
}

/// Where a language shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguagePlace {
    /// The only one in the picture.
    Alone,
    /// Smaller, below the words that are spoken.
    Below,
    /// Only in files.
    Hidden,
}

/// Letters as reading speed counts them.
pub fn reading_letters(text: &str) -> usize {
    let words = text.split_whitespace().map(letters_in);
    words.sum::<usize>().saturating_sub(1)
}

pub fn language_name(code: &str) -> &str {
    language_named(code).map_or(code, |language| language.name)
}

impl Desk {
    /// The cards of captions in a language, those that aren't translated yet among them, in timeline
    /// order. Only words that are heard under the captions count.
    pub fn translation_cards(&self, item: &str, language: &str) -> Planned<Vec<TranslationCard>> {
        let item = on_captions(self, item)?;
        let film = flatten_sequences(self.project()).unwrap_or_else(|_| self.project().clone());
        let lane = SpokenLane::new(&film, item, &self.pieces_like(item));
        Ok(lane.cards(translation_of(item, language)))
    }

    /// Puts in the texts of some cards, by their ids. They are kept in every piece of the captions.
    pub fn translate_captions(
        &self,
        item: &str,
        language: &str,
        spoken: Option<&str>,
        texts: &[(String, String)],
    ) -> Planned {
        let cards = self.translation_cards(item, language)?;
        let item = on_captions(self, item)?;
        let language = checked_language(language)?;
        if item.language.as_deref().or(spoken) == Some(language.code) {
            return Err(format!(
                "The captions are spoken in {}: choose another language.",
                language.name
            ));
        }
        let mut new = Vec::new();
        for (id, text) in texts {
            let card = cards.iter().find(|card| card.id == *id);
            let card = card.ok_or_else(|| format!("There's no card {id} in these captions."))?;
            let text = on_one_line(text);
            if text.is_empty() {
                return Err(format!("Card {id} has no text."));
            }
            new.push(CaptionTranslation {
                text,
                ..card.stored.clone()
            });
        }
        let known = translation_of(item, language.code);
        let known = known.map_or(&[][..], |translation| &translation.cards);
        let kept = known.iter().filter(|old| {
            let is_replaced = |new: &CaptionTranslation| new.from <= old.to && old.from <= new.to;
            !new.iter().any(is_replaced)
        });
        let mut all: Vec<_> = kept.cloned().chain(new.iter().cloned()).collect();
        if all == known {
            return Ok(Plan::default());
        }
        all.sort_by(|a, b| a.from.total_cmp(&b.from));
        let translation = CaptionLanguage::new(language.code.to_owned(), all);
        let set = |piece: &Item| {
            let mut translations = piece.translations.clone().unwrap_or_default();
            let own = translations
                .iter()
                .position(|own| own.language == language.code);
            match own {
                Some(index) => translations[index] = translation.clone(),
                None => translations.push(translation.clone()),
            }
            let spoken = spoken.filter(|_| piece.language.is_none());
            let set = Fields::new().value("translations", to_list(&translations));
            spoken.map_or(set.clone(), |spoken| set.text("language", spoken))
        };
        let summary = match &*new {
            [one] if known.iter().any(|old| old.from == one.from) => {
                format!("Change the {} text of a caption", language.name)
            }
            [_] => format!("Translate a caption to {}", language.name),
            _ => format!("Translate {} captions to {}", new.len(), language.name),
        };
        Ok(Plan::new(self.in_pieces(item, set)?, summary))
    }

    /// Which languages are in the picture: up to two, None for the spoken one.
    pub fn show_captions(&self, item: &str, languages: &[Option<&str>]) -> Planned {
        let item = on_captions(self, item)?;
        for language in languages.iter().flatten() {
            if translation_of(item, language).is_none() {
                let name = language_name(language);
                return Err(format!("The captions have no translation to {name}."));
            }
        }
        if languages == shown_languages(item) {
            return Ok(Plan::default());
        }
        let shown = match languages {
            [None] | [] => Vec::new(),
            languages => {
                let names = languages.iter();
                names
                    .map(|language| language.unwrap_or(SPOKEN).to_owned())
                    .collect()
            }
        };
        let names = languages.iter().map(|language| match language {
            Some(language) => language_name(language),
            None => item.language.as_deref().map_or("spoken", language_name),
        });
        let names: Vec<_> = names.collect();
        let summary = format!("Show {} captions", names.join(" and "));
        let shown = to_list(&shown);
        let set = |_: &Item| Fields::new().list_or_null("shown", shown.clone());
        Ok(Plan::new(self.in_pieces(item, set)?, summary))
    }

    /// Puts a language where it's wanted, whatever shows now.
    pub fn place_language(&self, item: &str, language: &str, place: LanguagePlace) -> Planned {
        let own = on_captions(self, item)?;
        match place {
            LanguagePlace::Alone => self.show_captions(item, &[Some(language)]),
            LanguagePlace::Below => self.show_captions(item, &[None, Some(language)]),
            LanguagePlace::Hidden => {
                let mut left = shown_languages(own);
                left.retain(|shown| *shown != Some(language));
                self.show_captions(item, if left.is_empty() { &[None] } else { &left })
            }
        }
    }

    pub fn remove_translation(&self, item: &str, language: &str) -> Planned {
        let item = on_captions(self, item)?;
        let set = |piece: &Item| {
            let translations = piece.translations.iter().flatten();
            let left = translations.filter(|translation| translation.language != language);
            let left: Vec<_> = left.cloned().collect();
            let shown = piece.shown.clone().unwrap_or_default();
            let mut still = shown.clone();
            still.retain(|shown| shown != language);
            Fields::new()
                .list_or_null("translations", to_list(&left))
                .when(shown != still, |set| {
                    set.list_or_null("shown", to_list(&still))
                })
        };
        let summary = format!("Remove {} captions", language_name(language));
        Ok(Plan::new(self.in_pieces(item, set)?, summary))
    }

    /// The captions that hold the same words: those that were split are one to translate.
    fn pieces_like<'a>(&'a self, item: &'a Item) -> Vec<Spot<'a>> {
        let is_like = |spot: &Spot| {
            spot.item.item_type == ItemType::Captions
                && spot.item.source == item.source
                && spot.item.words == item.words
        };
        self.spots().filter(is_like).collect()
    }

    fn in_pieces(&self, item: &Item, set: impl Fn(&Item) -> Fields) -> Planned<Vec<Op>> {
        let pieces = self.pieces_like(item);
        if let Some(locked) = pieces.iter().find(|piece| piece.is_locked()) {
            return Err(format!(
                "The captions \"{}\" are locked: unlock them first.",
                locked.item.id
            ));
        }
        let ops = pieces
            .iter()
            .map(|piece| set(piece.item).update(&piece.item.id));
        Ok(ops.collect())
    }

    /// The captions to translate, one item for each lane of them.
    pub fn captions_to_translate(&self) -> Vec<Id> {
        let mut found: Vec<Spot> = Vec::new();
        for spot in self.spots() {
            let is_captions = spot.item.item_type == ItemType::Captions
                && spot
                    .item
                    .words
                    .as_ref()
                    .is_some_and(|words| !words.is_empty());
            let is_known = |known: &Spot| known.item.words == spot.item.words;
            if is_captions && !found.iter().any(is_known) {
                found.push(spot);
            }
        }
        found.iter().map(|spot| spot.item.id.clone()).collect()
    }
}

/// The code of a language that captions can be translated to, by its code or its name.
pub fn checked_language(language: &str) -> Planned<&'static SubtitleLanguage> {
    language_named(language).ok_or_else(|| {
        let known = crate::subtitles::LANGUAGES.map(|language| language.code);
        format!(
            "Uncut has no language \"{language}\". It has {}.",
            known.join(", ")
        )
    })
}

/// The words of captions with what is heard of them.
struct SpokenLane<'a> {
    item: &'a Item,
    corrections: HashMap<usize, &'a str>,
    /// Where each word is heard first and last.
    heard: BTreeMap<usize, Range<Frame>>,
    fps: f64,
}

impl<'a> SpokenLane<'a> {
    fn new(film: &'a Project, item: &'a Item, pieces: &[Spot]) -> Self {
        let windows: Vec<_> = pieces
            .iter()
            .map(|piece| window_of(film, piece.item))
            .collect();
        let shows = |word: &HeardWord| {
            let middle = f64::midpoint(word.from, word.to);
            windows.iter().any(|window| window.contains(&middle))
        };
        let words = heard_words(film, item);
        let mut heard: BTreeMap<usize, Range<Frame>> = BTreeMap::new();
        for word in words.iter().filter(|word| shows(word)) {
            let is_earlier = heard
                .get(&word.index)
                .is_none_or(|known| word.from < known.start);
            if is_earlier {
                heard.insert(word.index, word.from..word.to);
            }
        }
        let corrections = item.edits.iter().flatten();
        let corrections = corrections.map(|edit| (edit.word as usize, edit.text.as_str()));
        Self {
            item,
            corrections: corrections.collect(),
            heard,
            fps: film.canvas.fps,
        }
    }

    fn cards(&self, translation: Option<&CaptionLanguage>) -> Vec<TranslationCard> {
        let known = translation.map_or(&[][..], |translation| &translation.cards);
        let old = known.iter().filter_map(|card| self.translated(card));
        let new = self.untranslated(known).into_iter();
        let new = new.filter_map(|words| self.missing(&words));
        let mut cards: Vec<_> = old.chain(new).collect();
        cards.sort_by(|a, b| a.from.total_cmp(&b.from));
        let next: Vec<_> = cards.iter().skip(1).map(|card| card.from).collect();
        for (index, card) in cards.iter_mut().enumerate() {
            let end = card.to + SECONDS_AFTER * self.fps;
            let end = next
                .get(index)
                .map_or(end, |next| end.min(*next))
                .max(card.to);
            card.room = ((end - card.from) / self.fps * READING_SPEED).floor() as usize;
        }
        cards
    }

    /// None when none of its words are heard any more.
    fn translated(&self, card: &CaptionTranslation) -> Option<TranslationCard> {
        let (from, to) = (card.from as usize, card.to as usize);
        let time = self.time_of(from..=to)?;
        let without = card.without.as_deref().unwrap_or_default();
        let without: HashSet<_> = without.iter().map(|word| *word as usize).collect();
        let is_back = without
            .iter()
            .any(|word| self.heard.contains_key(word) && self.says(*word).is_some());
        let is_same = self.original(from..=to, &without) == card.original;
        let state = match is_same && !is_back {
            true => TranslationState::Done,
            false => TranslationState::Changed,
        };
        let now = self.stored(from, to);
        Some(TranslationCard {
            id: format!("w{from}"),
            from: time.start,
            to: time.end,
            original: now.original.clone(),
            text: card.text.clone(),
            room: 0,
            state,
            stored: if is_same && !is_back {
                card.clone()
            } else {
                now
            },
        })
    }

    fn missing(&self, words: &[usize]) -> Option<TranslationCard> {
        let (from, to) = (*words.first()?, *words.last()?);
        let time = self.time_of(from..=to)?;
        let stored = self.stored(from, to);
        Some(TranslationCard {
            id: format!("w{from}"),
            from: time.start,
            to: time.end,
            original: stored.original.clone(),
            text: String::new(),
            room: 0,
            state: TranslationState::Missing,
            stored,
        })
    }

    /// A card of these words as they are heard now, without a text.
    fn stored(&self, from: usize, to: usize) -> CaptionTranslation {
        let without =
            (from..=to).filter(|word| !self.heard.contains_key(word) && self.says(*word).is_some());
        let without: Vec<_> = without.collect();
        let left_out = without.iter().copied().collect();
        let without: Vec<_> = without.into_iter().map(|word| word as f64).collect();
        let original = self.original(from..=to, &left_out);
        CaptionTranslation {
            without: (!without.is_empty()).then_some(without),
            ..CaptionTranslation::new(from as f64, to as f64, String::new(), original)
        }
    }

    /// The text of a word, None for a hesitation and for a word that was hidden.
    fn says(&self, word: usize) -> Option<String> {
        let correction = self.corrections.get(&word).copied();
        let word = self.item.words.as_ref()?.get(word)?;
        if word.filler == Some(true) && correction.is_none() {
            return None;
        }
        let text = on_one_line(correction.unwrap_or(&word.text));
        (!text.is_empty()).then_some(text)
    }

    fn original(&self, words: RangeInclusive<usize>, without: &HashSet<usize>) -> String {
        let words = words.filter(|word| !without.contains(word));
        let words = words.filter_map(|word| self.says(word));
        words.collect::<Vec<_>>().join(" ")
    }

    fn time_of(&self, words: RangeInclusive<usize>) -> Option<Range<Frame>> {
        let heard: Vec<_> = self
            .heard
            .range(words)
            .filter(|(word, _)| self.says(**word).is_some())
            .map(|(_, time)| time)
            .collect();
        let from = heard.iter().map(|time| time.start).reduce(f64::min)?;
        let to = heard.iter().map(|time| time.end).reduce(f64::max)?;
        Some(from..to)
    }

    /// The heard words without a card, in sentences.
    fn untranslated(&self, known: &[CaptionTranslation]) -> Vec<Vec<usize>> {
        let has_card = |word: usize| {
            let mut cards = known.iter();
            cards.any(|card| card.from as usize <= word && word <= card.to as usize)
        };
        let covered: HashSet<usize> = self
            .heard
            .keys()
            .copied()
            .filter(|word| has_card(*word))
            .collect();
        let starts: HashSet<usize> = known.iter().map(|card| card.from as usize).collect();
        let is_apart = |a: usize, b: usize| (a + 1..b).any(|word| starts.contains(&word));
        let open = self.heard.keys().copied();
        let open = open.filter(|word| !covered.contains(word) && self.says(*word).is_some());
        let mut sentences: Vec<Vec<usize>> = Vec::new();
        for word in open {
            match sentences.last_mut() {
                Some(sentence) if self.goes_on(sentence, word, &is_apart) => sentence.push(word),
                _ => sentences.push(vec![word]),
            }
        }
        let parts = sentences.iter().flat_map(|sentence| self.split(sentence));
        self.with_short_ones_joined(parts.collect(), &is_apart)
    }

    fn goes_on(
        &self,
        sentence: &[usize],
        word: usize,
        is_apart: &impl Fn(usize, usize) -> bool,
    ) -> bool {
        let last = *sentence.last().expect("a sentence has words");
        let mut between = (last..word).filter_map(|word| self.says(word));
        !between.any(|text| ends_sentence(&text))
            && !is_apart(last, word)
            && self.is_one_source(last, word)
            && self.pause(last, word) < PAUSE
    }

    fn is_one_source(&self, one: usize, other: usize) -> bool {
        let words = self.item.words.as_deref().unwrap_or_default();
        let own = self.item.source.as_deref();
        let source = |word: usize| words[word].source.as_deref().or(own);
        source(one) == source(other)
    }

    /// The seconds between two words in their media, 0 when others were cut out between them.
    fn pause(&self, one: usize, other: usize) -> f64 {
        let words = self.item.words.as_deref().unwrap_or_default();
        match (one + 1..other).any(|word| self.says(word).is_some()) {
            true => 0.0,
            false => words[other].start - words[one].end,
        }
    }

    fn letters(&self, words: &[usize]) -> usize {
        let texts = words.iter().filter_map(|word| self.says(*word));
        texts.map(|text| letters_in(&text)).sum()
    }

    fn seconds(&self, words: &[usize]) -> f64 {
        let heard = words.iter().filter_map(|word| self.heard.get(word));
        heard.map(|time| time.end - time.start).sum::<f64>() / self.fps
    }

    fn split(&self, sentence: &[usize]) -> Vec<Vec<usize>> {
        let is_clause = |word: usize| self.says(word).is_some_and(|text| ends_clause(&text));
        let parts = evenly(sentence.len(), |from, to| {
            let words = &sentence[from..to];
            let letters = self.letters(words);
            let fits = letters <= MOST_LETTERS && self.seconds(words) <= MOST_SECONDS;
            let bonus = match is_clause(sentence[to - 1]) {
                true => (MOST_LETTERS as f64).powi(2) * CLAUSE_WORTH,
                false => 0.0,
            };
            (words.len() == 1 || fits).then(|| (letters as f64).powi(2) - bonus)
        });
        let parts = parts.into_iter();
        parts.map(|part| sentence[part].to_vec()).collect()
    }

    fn with_short_ones_joined(
        &self,
        sentences: Vec<Vec<usize>>,
        is_apart: &impl Fn(usize, usize) -> bool,
    ) -> Vec<Vec<usize>> {
        let is_short = |words: &[usize]| {
            self.letters(words) <= SHORT_LETTERS && self.seconds(words) < SHORT_SECONDS
        };
        let mut joined: Vec<Vec<usize>> = Vec::new();
        for sentence in sentences {
            let first = sentence[0];
            match joined.last_mut() {
                Some(before)
                    if (is_short(before) || is_short(&sentence))
                        && !is_apart(before[before.len() - 1], first)
                        && self.is_one_source(before[before.len() - 1], first)
                        && self.pause(before[before.len() - 1], first) < PAUSE
                        && self.letters(before) + self.letters(&sentence) <= MOST_LETTERS =>
                {
                    before.extend(sentence);
                }
                _ => joined.push(sentence),
            }
        }
        joined
    }
}

/// The captions as they'd be with these languages in the picture, for an export.
pub fn with_languages(project: &mut Project, shown: &[String]) {
    let tracks = project.tracks.iter_mut();
    for item in tracks.flat_map(|track| &mut Arc::make_mut(track).items) {
        if item.item_type == ItemType::Captions {
            Arc::make_mut(item).shown = Some(shown.to_vec());
        }
    }
}
