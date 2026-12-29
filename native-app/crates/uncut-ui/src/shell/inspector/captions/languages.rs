//! Which languages of the captions are in the picture.

use gpui::{AnyElement, App, AppContext as _, IntoElement as _};
use uncut_core::captions::{SPOKEN, language_name, shown_languages};
use uncut_model::{CaptionMode, Item};

use super::super::rows::{Items, note, row};
use super::super::section::Section;
use super::mode_of;
use crate::parts::{Button, Popups, Select};
use crate::shell::translate::{TranslateCaptions, spoken_language, spoken_name};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{for_all, show_captions};
use crate::values::{Keep, apply};

const WHOLE_CARDS: &str = "A translation has no times of its own words, so its cards show whole.";

/// The spoken one and the translations.
fn codes_of(item: &Item) -> Vec<String> {
    let translations = item.translations.iter().flatten();
    let translated = translations.map(|translation| translation.language.clone());
    std::iter::once(SPOKEN.to_string())
        .chain(translated)
        .collect()
}

fn as_shown(code: &str) -> Option<&str> {
    (code != SPOKEN).then_some(code)
}

impl Items<'_> {
    pub fn languages(&self, cx: &App) -> Section {
        let item = self.item();
        let codes = codes_of(item);
        let mut rows = Vec::new();
        if codes.len() > 1 {
            rows.extend(self.shown_languages(&codes, cx));
        }
        let (models, id) = (self.models.clone(), item.id.clone());
        let translate = Button::secondary("translate-these", "Translate…")
            .named("Translate these captions")
            .height(theme::DENSE)
            .size(theme::SMALL)
            .disabled(self.locked.clone())
            .on_press(move |press, window, cx| {
                let item = Some(id.clone());
                let panel = cx.new(|cx| TranslateCaptions::new(models.clone(), item, cx));
                Popups::panel_under(press, panel.into(), window, cx);
            });
        rows.push(row("Another language", translate));
        Section::new("Languages", rows)
    }

    fn shown_languages(&self, codes: &[String], cx: &App) -> Vec<AnyElement> {
        let item = self.item();
        let shown = shown_languages(item);
        let shown: Vec<_> = shown.iter().map(|code| code.unwrap_or(SPOKEN)).collect();
        let spoken = spoken_language(item, self.models, cx);
        let name = |code: &String| match as_shown(code) {
            Some(code) => language_name(code).to_string(),
            None => format!("{} (spoken)", spoken_name(spoken.as_deref()))
                .replace("Spoken (spoken)", "Spoken"),
        };
        let main = shown[0].to_string();
        let second = shown.get(1).map(ToString::to_string);
        let others: Vec<_> = codes
            .iter()
            .filter(|code| **code != main)
            .cloned()
            .collect();
        let first = self.language_choice(
            "In the picture",
            codes.iter().map(name).collect(),
            codes.iter().position(|code| *code == main),
            {
                let (codes, second) = (codes.to_vec(), second.clone());
                move |index| {
                    let chosen = codes[index].clone();
                    let second = second.clone().filter(|second| *second != chosen);
                    std::iter::once(chosen).chain(second).collect()
                }
            },
        );
        let names = others.iter().map(name);
        let names = std::iter::once("Nothing".to_string())
            .chain(names)
            .collect();
        let at = second.and_then(|second| others.iter().position(|code| *code == second));
        let below = self.language_choice(
            "Below it, smaller",
            names,
            Some(at.map_or(0, |at| at + 1)),
            move |index| {
                let second = index.checked_sub(1).map(|index| others[index].clone());
                std::iter::once(main.clone()).chain(second).collect()
            },
        );
        let has_translation = shown.iter().any(|code| *code != SPOKEN);
        let whole = has_translation && mode_of(item) != CaptionMode::Line;
        let mut rows = vec![first, below];
        rows.extend(whole.then(|| note(WHOLE_CARDS)));
        rows
    }

    fn language_choice(
        &self,
        name: &'static str,
        names: Vec<String>,
        chosen: Option<usize>,
        shown: impl Fn(usize) -> Vec<String> + 'static,
    ) -> AnyElement {
        let (models, ids) = (self.models.clone(), self.ids.clone());
        let select = Select::new(name, name, names, chosen, move |index, window, cx| {
            let languages = shown(index);
            let languages: Vec<_> = languages.iter().map(|code| as_shown(code)).collect();
            let planned = |board: &Board, _| {
                for_all(board, &ids, |board, id| {
                    show_captions(board, id, &languages)
                })
            };
            apply(&models, Keep::Edit, planned, window, cx);
        });
        row(name, select.disabled(self.locked.clone())).into_any_element()
    }
}
