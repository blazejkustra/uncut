//! Captions in another language: what the agent is asked to translate.

use std::sync::Arc;

use gpui::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_core::captions::{LanguagePlace, language_name};
use uncut_core::subtitles::{LANGUAGES, SubtitleLanguage};
use uncut_model::{Id, Item, Project};

use crate::desk::Models;
use crate::menus::{Ask, ask_panel};
use crate::parts::{Button, Look as _, Popups, Select, words};
use crate::session::Session;
use crate::shell::chat::place_of;
use crate::theme;
use crate::timeline::board::Board;

const WIDTH: f32 = 300.0;
const NO_AGENT: &str = "No agent is ready yet. Set one up in the chat.";
const HOW: &str =
    "Your agent translates, in parts. Stop it whenever you like: what it has done stays.";
const PLACES: [(LanguagePlace, &str); 3] = [
    (LanguagePlace::Alone, "In the picture"),
    (LanguagePlace::Below, "Below the spoken words"),
    (LanguagePlace::Hidden, "In files only"),
];

/// The language that captions are spoken in: they know it once they are translated, before that the
/// transcript does.
pub fn spoken_language(item: &Item, models: &Models, cx: &App) -> Option<String> {
    let heard = || {
        let transcribed = models.analyses.read(cx).transcribed();
        let speech = transcribed.get(item.source.as_ref()?)?;
        speech.transcript.language.clone()
    };
    item.language.clone().or_else(heard)
}

/// "Polish", or "Spoken" when nobody knows which one it is.
pub fn spoken_name(language: Option<&str>) -> String {
    language.map_or("Spoken", language_name).to_string()
}

/// Gives the agent a message about the captions.
pub fn ask_to_translate(text: &str, models: &Models, window: &mut Window, cx: &mut App) {
    let place = place_of(models, cx);
    let talk = &models.talk;
    let is_sent = talk.update(cx, |talk, cx| talk.send_with(text, Vec::new(), place, cx));
    ask_panel(Ask::WriteMessage, models, cx);
    if !is_sent {
        let session = models.session.clone();
        session.update(cx, |_, cx| Session::say(NO_AGENT, window, cx));
    }
}

fn message(language: &str, place: LanguagePlace, item: Option<&str>) -> String {
    let name = language_name(language);
    let of = item.map_or_else(String::new, |item| format!(" of {item}"));
    match place {
        LanguagePlace::Alone => format!(
            "Translate the captions{of} to {name} and show them instead of the spoken words."
        ),
        LanguagePlace::Below => {
            format!("Translate the captions{of} to {name} and show them below the spoken words.")
        }
        LanguagePlace::Hidden => {
            format!("Translate the captions{of} to {name} for subtitle files only.")
        }
    }
}

/// Asks for the language and for its place.
pub struct TranslateCaptions {
    models: Models,
    /// These captions. None for all of the film.
    item: Option<Id>,
    language: Option<&'static str>,
    place: LanguagePlace,
    counted: Option<Counted>,
}

/// The cards of a language that are open, and all of them.
struct Counted {
    project: Arc<Project>,
    language: &'static str,
    cards: (usize, usize),
}

impl TranslateCaptions {
    pub fn new(models: Models, item: Option<Id>, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            item,
            language: None,
            place: LanguagePlace::Alone,
            counted: None,
        }
    }

    fn board(&self, cx: &App) -> Option<Arc<Board>> {
        self.models.session.read(cx).kept_board()
    }

    fn items(&self, board: &Board) -> Vec<Id> {
        match &self.item {
            Some(item) => vec![item.clone()],
            None => board.desk().captions_to_translate(),
        }
    }

    /// Without the one that is spoken.
    fn offered(&self, cx: &App) -> Vec<&'static SubtitleLanguage> {
        let board = self.board(cx);
        let items = board.as_ref().map(|board| self.items(board));
        let first = items.and_then(|items| items.into_iter().next());
        let clip = board.as_ref().zip(first);
        let clip = clip.and_then(|(board, item)| board.clip(&item));
        let spoken = clip.and_then(|clip| spoken_language(&clip.item, &self.models, cx));
        let languages = LANGUAGES.iter();
        languages
            .filter(|language| Some(language.code) != spoken.as_deref())
            .collect()
    }

    /// How much there is to translate.
    fn count(&mut self, language: &'static str, cx: &App) -> (usize, usize) {
        let Some(board) = self.board(cx) else {
            return (0, 0);
        };
        let is_current = |known: &&Counted| {
            known.language == language && Arc::ptr_eq(&known.project, &board.project)
        };
        if let Some(known) = self.counted.as_ref().filter(is_current) {
            return known.cards;
        }
        let desk = board.desk();
        let items = self.items(&board).into_iter();
        let cards = items.filter_map(|item| desk.translation_cards(&item, language).ok());
        let cards: Vec<_> = cards.flatten().collect();
        let open = cards.iter().filter(|card| card.is_open()).count();
        let cards = (open, cards.len());
        self.counted = Some(Counted {
            project: board.project.clone(),
            language,
            cards,
        });
        cards
    }
}

fn state_words(open: usize, all: usize) -> String {
    match (open, all) {
        (_, 0) => "Nothing is said under these captions.".to_string(),
        (0, _) => "Every card is translated.".to_string(),
        (1, 1) => format!("1 card to translate. {HOW}"),
        (open, all) if open == all => format!("{all} cards to translate. {HOW}"),
        (open, all) => format!("{open} of {all} cards to translate. {HOW}"),
    }
}

fn row(name: &'static str, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(32.0))
        .child(words(name, theme::BODY, theme::TEXT_2))
        .child(control)
}

impl Render for TranslateCaptions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let offered = self.offered(cx);
        let codes: Vec<_> = offered.iter().map(|language| language.code).collect();
        let language = self.language.unwrap_or(codes[0]);
        let (open, all) = self.count(language, cx);
        let names: Vec<_> = offered.iter().map(|language| language.name).collect();
        let chosen = codes.iter().position(|code| *code == language);
        let this = cx.entity();
        let languages = Select::new(
            "translate-to",
            "Language to translate to",
            names,
            chosen,
            move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.language = Some(codes[index]);
                    cx.notify();
                });
            },
        );
        let this = cx.entity();
        let places = Select::new(
            "translated-place",
            "Where the translation shows",
            PLACES.map(|(_, name)| name),
            PLACES.iter().position(|(place, _)| *place == self.place),
            move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.place = PLACES[index].0;
                    cx.notify();
                });
            },
        );
        let says = state_words(open, all);
        let text = message(language, self.place, self.item.as_deref());
        let models = self.models.clone();
        let translate = Button::primary("translate-now", "Translate")
            .disabled((open == 0).then(|| says.clone()))
            .on_press(move |_, window, cx| {
                Popups::close_panel_of(window, cx);
                ask_to_translate(&text, &models, window, cx);
            });
        div()
            .id("translate-panel")
            .role(Role::Dialog)
            .aria_label("Translate the captions")
            .popover()
            .rounded(theme::RADIUS_BLOCK)
            .w(px(WIDTH))
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                words("Translate the captions", theme::BODY, theme::TEXT)
                    .font_weight(theme::SEMIBOLD),
            )
            .child(row("Into", languages))
            .child(row("Shows", places))
            .child(
                words(says.clone(), theme::SMALL, theme::TEXT_3)
                    .id("translate-says")
                    .role(Role::Label)
                    .aria_label(says)
                    .whitespace_normal()
                    .py(px(6.0)),
            )
            .child(div().flex().justify_end().child(translate))
    }
}
