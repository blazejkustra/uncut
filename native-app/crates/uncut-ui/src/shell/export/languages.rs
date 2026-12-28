//! Captions in several languages: which of them is in the picture, and which are written as files
//! and tracks.

use std::collections::BTreeMap;

use gpui::{App, Context};
use uncut_core::captions::{SPOKEN, shown_languages};
use uncut_model::{Item, ItemType};

use super::ExportSheet;
use super::choices::{Captions, Choices, Film};
use crate::desk::Models;
use crate::parts::{Button, Entry, Item as MenuItem, Popups, Select};
use crate::shell::translate::{spoken_language, spoken_name};
use crate::theme;
use crate::timeline::board::Board;

/// A language that the captions of the film have.
#[derive(Clone, Debug, PartialEq)]
pub struct FilmLanguage {
    /// `SPOKEN`, or the one of a translation.
    pub key: String,
    pub name: String,
    /// In the name of a file. None where nobody knows what is spoken.
    pub code: Option<String>,
    /// Cards without a translation, or with one of other words.
    pub open: usize,
}

/// The spoken one first. Empty when nothing is translated.
pub fn languages_of(board: &Board, models: &Models, cx: &App) -> Vec<FilmLanguage> {
    let mut open = BTreeMap::new();
    let mut spoken = None;
    for item in captions(board) {
        spoken = spoken.or_else(|| spoken_language(item, models, cx));
        for translation in item.translations.iter().flatten() {
            let cards = board
                .desk()
                .translation_cards(&item.id, &translation.language);
            let cards = cards.unwrap_or_default();
            *open.entry(translation.language.clone()).or_insert(0) +=
                cards.iter().filter(|card| card.is_open()).count();
        }
    }
    if open.is_empty() {
        return Vec::new();
    }
    let first = FilmLanguage {
        key: SPOKEN.to_string(),
        name: spoken_name(spoken.as_deref()),
        code: spoken,
        open: 0,
    };
    let translated = open.into_iter().map(|(code, open)| FilmLanguage {
        name: spoken_name(Some(&code)),
        code: Some(code.clone()),
        key: code,
        open,
    });
    std::iter::once(first).chain(translated).collect()
}

/// Those that are in the picture, the main one first.
pub fn shown_in(board: &Board) -> Vec<String> {
    let shown = captions(board).next().map(shown_languages);
    let shown = shown.unwrap_or_else(|| vec![None]).into_iter();
    shown.map(|key| key.unwrap_or(SPOKEN).to_string()).collect()
}

fn captions(board: &Board) -> impl Iterator<Item = &Item> {
    let shown = board
        .clips()
        .filter(|(lane, _)| lane.track.hidden != Some(true));
    let items = shown.map(|(_, clip)| &*clip.item);
    items.filter(|item| item.item_type == ItemType::Captions)
}

impl Film {
    pub fn is_translated(&self) -> bool {
        !self.languages.is_empty()
    }

    fn name_of(&self, key: &str) -> &str {
        let named = self.languages.iter().find(|language| language.key == key);
        named.map_or("", |language| language.name.as_str())
    }
}

impl Choices {
    /// In the picture. None is what the film shows.
    pub fn burned_language<'a>(&'a self, film: &Film) -> Option<&'a str> {
        let is_there = |key: &&str| film.languages.iter().any(|language| language.key == *key);
        self.burned.as_deref().filter(is_there)
    }

    fn is_written(&self, key: &str) -> bool {
        !self.left_out.iter().any(|language| language == key)
    }

    /// For files and tracks. All of them when every one was left out.
    pub fn written_languages<'a>(&self, film: &'a Film) -> Vec<&'a FilmLanguage> {
        let all = || film.languages.iter();
        let written: Vec<_> = all().filter(|it| self.is_written(&it.key)).collect();
        match written.is_empty() {
            true => all().collect(),
            false => written,
        }
    }

    pub fn language_notes(&self, film: &Film) -> Vec<String> {
        let is_burned = self.captions == Captions::BurnedIn;
        let burned = match self.burned_language(film) {
            Some(key) => vec![key.to_string()],
            None => film.shown.clone(),
        };
        let has_files = self.captions == Captions::Track || self.subtitles.is_some();
        let written = self.written_languages(film);
        let is_used = |key: &String| {
            (is_burned && burned.contains(key))
                || (has_files && written.iter().any(|language| language.key == *key))
        };
        let languages = film.languages.iter();
        let open = languages.filter(|language| language.open > 0 && is_used(&language.key));
        open.map(|language| match language.open {
            1 => format!(
                "One card of the {} captions isn't up to date.",
                language.name
            ),
            count => format!(
                "{count} cards of the {} captions aren't up to date.",
                language.name
            ),
        })
        .collect()
    }
}

impl ExportSheet {
    pub(super) fn burned_language(&self, cx: &Context<Self>) -> Select {
        let film = &self.film;
        let mut keys: Vec<Option<String>> = Vec::new();
        let mut names = Vec::new();
        if film.shown.len() > 1 {
            keys.push(None);
            let shown: Vec<_> = film.shown.iter().map(|key| film.name_of(key)).collect();
            names.push(shown.join(" and "));
        }
        for language in &film.languages {
            keys.push(Some(language.key.clone()));
            names.push(language.name.clone());
        }
        let now = self.choices.burned_language(film);
        let now = match film.shown.as_slice() {
            [only] => Some(now.unwrap_or(only)),
            _ => now,
        };
        let chosen = keys.iter().position(|key| key.as_deref() == now);
        self.select(
            "burned-language",
            "Language in the picture",
            names,
            chosen.unwrap_or(0),
            cx,
            move |index, it| it.burned = keys[index].clone(),
        )
    }

    pub(super) fn written_languages(&self, id: &'static str, cx: &Context<Self>) -> Button {
        let written = self.choices.written_languages(&self.film);
        let shown = match written.as_slice() {
            [only] => only.name.clone(),
            some => format!("{} languages", some.len()),
        };
        let names: Vec<_> = written.iter().map(|it| it.name.as_str()).collect();
        let named = format!("Languages of the subtitles, {}", names.join(", "));
        let languages = self.film.languages.clone();
        let written: Vec<_> = written.iter().map(|it| it.key.clone()).collect();
        let this = cx.entity();
        Button::quiet(id, shown)
            .named(named)
            .height(theme::DENSE)
            .colour(theme::TEXT_2)
            .narrows()
            .chevron()
            .on_press(move |press, window, cx| {
                let entries = languages.iter().map(|language| {
                    let is_on = written.contains(&language.key);
                    let is_only = is_on && written.len() == 1;
                    let left_out = languages.iter().map(|it| it.key.clone());
                    let left_out: Vec<_> = left_out
                        .filter(|key| match *key == language.key {
                            true => is_on,
                            false => !written.contains(key),
                        })
                        .collect();
                    let this = this.clone();
                    let item = MenuItem::new(language.name.clone(), move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.change(|choices| choices.left_out = left_out.clone(), cx);
                        });
                    });
                    let item = item.checked(is_on);
                    Entry::from(item.disabled(is_only.then_some("One language has to stay")))
                });
                Popups::menu_under_right(press, entries.collect(), window, cx);
            })
    }
}
