//! Captions of several media: whose words they hold, and where each media's begin.

use std::collections::HashSet;
use std::ops::Range;

use uncut_model::{CaptionEdit, CaptionLanguage, CaptionTranslation, CaptionWord, Id, Item, Op};

use super::make::to_list;
use crate::plan::fields::Fields;

/// The words of one media in captions, with its own fixes. Places count from its first word.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Section {
    pub source: Id,
    pub words: Vec<CaptionWord>,
    pub edits: Vec<CaptionEdit>,
    pub breaks: Vec<f64>,
    pub translations: Vec<CaptionLanguage>,
}

impl Section {
    pub fn new(source: Id, words: Vec<CaptionWord>) -> Self {
        Self {
            source,
            words,
            ..Self::default()
        }
    }

    pub fn fixes(&self) -> usize {
        self.edits.len() + self.breaks.len()
    }

    /// Adds the fixes of another half where this one has none.
    fn take_fixes(&mut self, other: Self) {
        for edit in other.edits {
            if self.edits.iter().all(|own| own.word != edit.word) {
                self.edits.push(edit);
            }
        }
        self.breaks.extend(other.breaks);
        self.breaks.sort_by(f64::total_cmp);
        self.breaks.dedup();
        for other in other.translations {
            self.take_translation(other);
        }
    }

    fn take_translation(&mut self, other: CaptionLanguage) {
        let mut own = self.translations.iter_mut();
        let Some(own) = own.find(|own| own.language == other.language) else {
            return self.translations.push(other);
        };
        let is_free = |card: &CaptionTranslation, own: &CaptionLanguage| {
            let mut cards = own.cards.iter();
            cards.all(|known| known.to < card.from || card.to < known.from)
        };
        for card in other.cards {
            if is_free(&card, own) {
                own.cards.push(card);
            }
        }
        own.cards.sort_by(|a, b| a.from.total_cmp(&b.from));
    }

    /// The translations of older words, over the new words that are said at the same time. What was
    /// translated stays with them, so that a card whose words are others now counts as changed.
    pub fn with_translations_of(mut self, old: &Self) -> Self {
        let middle = |word: &CaptionWord| f64::midpoint(word.start, word.end);
        let moved = |card: &CaptionTranslation| {
            let first = old.words.get(card.from as usize)?;
            let last = old.words.get(card.to as usize)?;
            let is_in = |word: &CaptionWord| (first.start..=last.end).contains(&middle(word));
            let from = self.words.iter().position(is_in)?;
            let to = self.words.iter().rposition(is_in)?;
            Some(CaptionTranslation {
                from: from as f64,
                to: to as f64,
                without: None,
                ..card.clone()
            })
        };
        let translations = old.translations.iter().map(|translation| {
            let mut cards: Vec<_> = translation.cards.iter().filter_map(moved).collect();
            cards.dedup_by(|next, card| next.from <= card.to);
            CaptionLanguage::new(translation.language.clone(), cards)
        });
        self.translations = translations.collect();
        self
    }

    pub fn says_the_same(&self, other: &Self) -> bool {
        let texts = |section: &Self| -> Vec<String> {
            let words = section.words.iter();
            words.map(|word| word.text.clone()).collect()
        };
        texts(self) == texts(other)
    }
}

/// The media of the words, each with the places of its words.
pub(super) fn sources_in(item: &Item) -> Vec<(&str, Range<usize>)> {
    let Some(own) = item.source.as_deref().filter(|source| !source.is_empty()) else {
        return Vec::new();
    };
    let source_of = |word: &CaptionWord| word.source.clone().unwrap_or_else(|| own.to_owned());
    let words = item.words.as_deref().unwrap_or_default();
    let mut from = 0;
    let runs = words.chunk_by(|a, b| source_of(a) == source_of(b));
    let mut seen = HashSet::new();
    runs.map(|run| {
        let range = from..from + run.len();
        from = range.end;
        (run[0].source.as_deref().unwrap_or(own), range)
    })
    .filter(|(source, _)| seen.insert(*source))
    .collect()
}

pub(super) fn sections_of(item: &Item) -> Vec<Section> {
    let words = item.words.as_deref().unwrap_or_default();
    let sources = sources_in(item);
    let last = sources.len().saturating_sub(1);
    let sections = sources.into_iter().enumerate();
    sections
        .map(|(index, (source, range))| {
            let first = range.start as f64;
            let end = if index == last {
                f64::INFINITY
            } else {
                range.end as f64
            };
            let is_in = |place: f64| place >= first && place < end;
            let edits = item.edits.iter().flatten();
            let breaks = item.breaks.iter().flatten();
            Section {
                source: source.to_owned(),
                words: words[range].to_vec(),
                edits: edits
                    .filter(|edit| is_in(edit.word))
                    .map(|edit| CaptionEdit {
                        word: edit.word - first,
                        ..edit.clone()
                    })
                    .collect(),
                breaks: breaks
                    .filter(|place| is_in(**place))
                    .map(|place| place - first)
                    .collect(),
                translations: item
                    .translations
                    .iter()
                    .flatten()
                    .map(|translation| {
                        let cards = translation.cards.iter();
                        let cards = cards.filter(|card| is_in(card.from) && is_in(card.to));
                        let cards = cards.map(|card| moved_by(card, -first));
                        CaptionLanguage::new(translation.language.clone(), cards.collect())
                    })
                    .collect(),
            }
        })
        .collect()
}

fn moved_by(card: &CaptionTranslation, words: f64) -> CaptionTranslation {
    let without = card.without.as_ref();
    CaptionTranslation {
        from: card.from + words,
        to: card.to + words,
        without: without.map(|places| places.iter().map(|place| place + words).collect()),
        ..card.clone()
    }
}

/// The sections as one list of words, in the fields of captions.
pub(super) fn joined_words(sections: &[Section]) -> Vec<CaptionWord> {
    let words = sections.iter().enumerate().flat_map(|(index, section)| {
        let source = (index > 0).then(|| section.source.clone());
        section.words.iter().map(move |word| CaptionWord {
            source: source.clone(),
            ..word.clone()
        })
    });
    words.collect()
}

/// Each media once, with the fixes of all the captions it had, as those split in two have.
pub(super) fn joined_halves(sections: impl Iterator<Item = Section>) -> Vec<Section> {
    let mut joined: Vec<Section> = Vec::new();
    for section in sections {
        match joined
            .iter_mut()
            .find(|known| known.source == section.source)
        {
            Some(known) if known.says_the_same(&section) => known.take_fixes(section),
            Some(_) => {}
            None => joined.push(section),
        }
    }
    joined
}

/// The words of captions that get these sections.
pub(super) fn words_set(item: &Item, sections: &[Section]) -> Fields {
    let source = sections.first().map(|section| &section.source);
    let set = Fields::new().value("words", to_list(&joined_words(sections)));
    match source.filter(|source| item.source.as_ref() != Some(source)) {
        Some(source) => set.text("source", source),
        None => set,
    }
}

/// The fixes of captions that get these sections, as far as they change.
pub(super) fn with_fixes(set: Fields, item: &Item, sections: &[Section]) -> Fields {
    let mut edits = Vec::new();
    let mut breaks = Vec::new();
    let mut translated = Section::default();
    let mut first = 0.0;
    for section in sections {
        edits.extend(section.edits.iter().map(|edit| CaptionEdit {
            word: edit.word + first,
            ..edit.clone()
        }));
        breaks.extend(section.breaks.iter().map(|place| place + first));
        for translation in &section.translations {
            let cards = translation.cards.iter().map(|card| moved_by(card, first));
            let language = translation.language.clone();
            translated.take_translation(CaptionLanguage::new(language, cards.collect()));
        }
        first += section.words.len() as f64;
    }
    set.when(edits != item.edits.clone().unwrap_or_default(), |set| {
        set.list_or_null("edits", to_list(&edits))
    })
    .when(breaks != item.breaks.clone().unwrap_or_default(), |set| {
        set.list_or_null("breaks", to_list(&breaks))
    })
    .when(
        translated.translations != item.translations.clone().unwrap_or_default(),
        |set| set.list_or_null("translations", to_list(&translated.translations)),
    )
}

/// Takes the words of a media out of captions. None when they hold no others.
pub(crate) fn without_media(item: &Item, media: &str) -> Option<Op> {
    let mut sections = sections_of(item);
    let is_among = sections.iter().any(|section| section.source == media);
    sections.retain(|section| section.source != media);
    (is_among && !sections.is_empty()).then(|| {
        let set = words_set(item, &sections);
        with_fixes(set, item, &sections).update(&item.id)
    })
}
