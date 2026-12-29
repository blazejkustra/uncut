//! The cards of a translation: the one at the playhead, to be changed where it stands, and all of
//! them, with those whose words are others now.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, UniformListScrollHandle,
    Window, div, px, uniform_list,
};
use gpui_kit::component::input::{Enter, Escape, InputEvent, TextareaState};
use uncut_core::captions::{TranslationCard, TranslationState, language_name, shown_languages};
use uncut_model::{Id, Project};

use crate::desk::Models;
use crate::number::clock;
use crate::parts::{Button, Look as _, Select, bare_textarea, go_home, ring, words};
use crate::shell::translate::ask_to_translate;
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{remove_translation, translate_card};
use crate::values::{Keep, apply};

const ROW: f32 = 26.0;
const MOST_ROWS: f32 = 8.0;
const MOST_NAMED: usize = 20;

pub struct Translations {
    models: Models,
    item: Option<Id>,
    /// The languages there are.
    languages: Vec<String>,
    language: Option<String>,
    made_of: Option<(Arc<Project>, Option<String>)>,
    cards: Arc<Vec<TranslationCard>>,
    /// The card at the playhead, or the last one before it.
    now: Option<usize>,
    typing: Option<Typing>,
    /// The card at the playhead gets the keyboard when it is drawn.
    writes: bool,
    clock: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

struct Typing {
    card: String,
    input: Entity<TextareaState>,
    before: String,
    _events: Subscription,
}

fn small(text: impl Into<SharedString>) -> gpui::Div {
    words(text, theme::SMALL, theme::TEXT_3).whitespace_normal()
}

fn mark(state: TranslationState) -> Option<&'static str> {
    match state {
        TranslationState::Missing => Some("Not translated"),
        TranslationState::Changed => Some("Original changed"),
        TranslationState::Done => None,
    }
}

/// "2 originals changed, 1 card isn't translated".
fn open_words(cards: &[TranslationCard]) -> Option<String> {
    let count = |state| cards.iter().filter(|card| card.state == state).count();
    let changed = match count(TranslationState::Changed) {
        0 => None,
        1 => Some("1 original changed".to_string()),
        count => Some(format!("{count} originals changed")),
    };
    let missing = match count(TranslationState::Missing) {
        0 => None,
        1 => Some("1 card has no translation".to_string()),
        count => Some(format!("{count} cards have no translation")),
    };
    let parts: Vec<_> = [changed, missing].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

impl Translations {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |this, _, cx| this.refresh(cx))
            .detach();
        cx.observe(&models.transport, |this, _, cx| this.follow(cx))
            .detach();
        Self {
            models,
            item: None,
            languages: Vec::new(),
            language: None,
            made_of: None,
            cards: Arc::default(),
            now: None,
            typing: None,
            writes: false,
            clock: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn show(&mut self, item: Option<Id>, cx: &mut Context<Self>) {
        if self.item != item {
            self.item = item;
            self.typing = None;
            self.made_of = None;
        }
        self.refresh(cx);
    }

    fn board(&self, cx: &App) -> Option<Arc<Board>> {
        self.models.session.read(cx).kept_board()
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some((board, id)) = self.board(cx).zip(self.item.clone()) else {
            self.clock = None;
            return;
        };
        let is_same = |(project, language): &(Arc<Project>, _)| {
            Arc::ptr_eq(project, &board.project) && *language == self.language
        };
        if self.made_of.as_ref().is_some_and(is_same) {
            return;
        }
        let clip = board.clip(&id);
        let translations = clip
            .iter()
            .flat_map(|clip| clip.item.translations.iter().flatten());
        self.languages = translations.map(|it| it.language.clone()).collect();
        let is_there = |language: &String| self.languages.contains(language);
        let language = self.language.take().filter(is_there);
        self.language = language.or_else(|| self.languages.first().cloned());
        let cards = self.language.as_ref().and_then(|language| {
            let cards = board.desk().translation_cards(&id, language);
            cards.ok()
        });
        self.cards = Arc::new(cards.unwrap_or_default());
        self.made_of = Some((board.project.clone(), self.language.clone()));
        self.now = None;
        self.follow(cx);
        cx.notify();
    }

    /// Finds the card at the playhead, and wakes again when the next one begins. A text that is
    /// being typed keeps its card.
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.clock = None;
        if self.cards.is_empty() || self.typing.is_some() {
            return;
        }
        let transport = self.models.transport.read(cx);
        let position = transport.position();
        let frame = position.frame.floor();
        let after = self.cards.partition_point(|card| card.from <= frame);
        let next = self.cards.get(after).map(|card| card.from);
        if let Some(next) = next.filter(|_| position.rate > 0.0) {
            let seconds = (next - position.frame) / transport.fps() / position.rate;
            let wait = Duration::from_secs_f64(seconds.max(0.004));
            self.clock = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, Self::follow).ok();
            }));
        }
        let now = Some(after.saturating_sub(1));
        if now != self.now {
            self.now = now;
            self.scroll
                .scroll_to_item(after.saturating_sub(1), ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// In the first language of the picture.
    pub fn write_at_playhead(&mut self, cx: &mut Context<Self>) {
        self.writes = true;
        cx.notify();
    }

    fn write_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_typing(window, cx);
        let board = self.board(cx);
        let clip = board.as_ref().zip(self.item.as_ref());
        let clip = clip.and_then(|(board, id)| board.clip(id));
        let shown = clip.and_then(|clip| shown_languages(&clip.item)[0].map(str::to_string));
        if shown.is_some() {
            self.language = shown;
            self.refresh(cx);
        }
        self.start_typing(window, cx);
    }

    fn start_typing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.now.and_then(|now| self.cards.get(now)) else {
            return;
        };
        let (card, before) = (card.id.clone(), card.text.clone());
        let shown = before.clone();
        let input = cx.new(|cx| {
            let input = TextareaState::new(window, cx).auto_grow(1, 6);
            input.default_value(shown)
        });
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Blur) {
                this.finish_typing(window, cx);
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.typing = Some(Typing {
            card,
            input,
            before,
            _events: events,
        });
        cx.notify();
    }

    fn finish_typing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typing) = self.typing.take() else {
            return;
        };
        let value = typing.input.read(cx).value();
        let text = value.split_whitespace().collect::<Vec<_>>().join(" ");
        if text != typing.before && !text.is_empty() {
            self.put_in(&typing.card, &text, window, cx);
        }
        self.follow(cx);
        cx.notify();
    }

    fn put_in(&self, card: &str, text: &str, window: &mut Window, cx: &mut App) {
        let Some((item, language)) = self.item.clone().zip(self.language.clone()) else {
            return;
        };
        let planned = |board: &Board, _| translate_card(board, &item, &language, card, text);
        apply(&self.models, Keep::Edit, planned, window, cx);
    }

    /// Has the agent translate these cards, or all that are open.
    fn ask(&self, card: Option<&TranslationCard>, window: &mut Window, cx: &mut App) {
        let Some((item, language)) = self.item.as_ref().zip(self.language.as_ref()) else {
            return;
        };
        let name = language_name(language);
        let text = match card {
            Some(card) => format!(
                "Translate card {} of the captions {item} to {name} again: \"{}\"",
                card.id, card.original
            ),
            None => {
                let open = self.cards.iter().filter(|card| card.is_open());
                let open: Vec<_> = open.map(|card| card.id.as_str()).collect();
                match open.len() <= MOST_NAMED {
                    true => format!(
                        "Translate the cards of the captions {item} that are new or changed to {name}: {}.",
                        open.join(", ")
                    ),
                    false => format!(
                        "Translate the {} cards of the captions {item} that are new or changed to {name}.",
                        open.len()
                    ),
                }
            }
        };
        ask_to_translate(&text, &self.models, window, cx);
    }

    fn field(typing: &Typing, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("translated-card")
            .rounded(theme::RADIUS_CLIP)
            .bg(theme::RAISED)
            .border_1()
            .border_color(theme::ACCENT)
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.typing = None;
                go_home(window, cx);
                cx.notify();
            }))
            .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                cx.stop_propagation();
                this.finish_typing(window, cx);
                go_home(window, cx);
            }))
            .child(bare_textarea("Translation", &typing.input, theme::BODY))
            .into_any_element()
    }

    fn text(card: &TranslationCard, cx: &mut Context<Self>) -> AnyElement {
        let is_empty = card.text.is_empty();
        let shown: SharedString = match is_empty {
            true => "Write a translation".into(),
            false => card.text.clone().into(),
        };
        div()
            .id("translated-card")
            .role(Role::Button)
            .aria_label(format!("Change the translation: {shown}"))
            .tab_index(0)
            .p(px(6.0))
            .rounded(theme::RADIUS_CLIP)
            .border_1()
            .border_color(theme::CLEAR)
            .bg(theme::RAISED)
            .cursor_pointer()
            .hover(|style| style.bg(theme::ACTIVE))
            .focus_visible(ring)
            .on_click(cx.listener(|this, _, window, cx| this.start_typing(window, cx)))
            .child(
                words(
                    shown,
                    theme::BODY,
                    if is_empty { theme::TEXT_3 } else { theme::TEXT },
                )
                .whitespace_normal(),
            )
            .into_any_element()
    }

    fn card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = self.now.and_then(|now| self.cards.get(now))?;
        let text = match &self.typing {
            Some(typing) if typing.card == card.id => Self::field(typing, cx),
            _ => Self::text(card, cx),
        };
        let is_long = card.letters() > card.room;
        let state = mark(card.state).map(str::to_string);
        let state = state.or_else(|| is_long.then(|| "Too long to read in its time".to_string()));
        let asked = card.clone();
        let again = Button::quiet("translate-again", "Translate again")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .padding(6.0)
            .on_press(cx.listener(move |this, _, window, cx| {
                this.ask(Some(&asked), window, cx);
            }));
        let state = state.map(|state| {
            let state = SharedString::from(state);
            words(state.clone(), theme::SMALL, theme::WARNING)
                .id("translation-state")
                .role(Role::Status)
                .aria_label(state)
                .truncate()
        });
        let actions = div()
            .flex()
            .items_center()
            .justify_between()
            .mr(px(-6.0))
            .child(div().min_w_0().children(state))
            .child(again);
        let whole = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .py(px(4.0))
            .child(small(card.original.clone()))
            .child(text)
            .child(actions);
        Some(whole.into_any_element())
    }

    fn line(&self, index: usize, fps: f64, cx: &mut Context<Self>) -> AnyElement {
        let card = &self.cards[index];
        let is_now = self.now == Some(index);
        let (from, time) = (card.from, clock(card.from / fps));
        let mark = mark(card.state);
        let text = match card.text.is_empty() {
            true => card.original.clone(),
            false => card.text.clone(),
        };
        let says = match mark {
            Some(mark) => format!("{time}, {text}, {mark}"),
            None => format!("{time}, {text}"),
        };
        let colour = match card.text.is_empty() {
            true => theme::TEXT_3,
            false => theme::TEXT,
        };
        div()
            .id(index)
            .role(Role::ListItem)
            .aria_label(says)
            .aria_selected(is_now)
            .tab_index(0)
            .h(px(ROW))
            .w_full()
            .px(px(6.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(theme::RADIUS_CLIP)
            .cursor_pointer()
            .focus_visible(ring)
            .when(is_now, |it| it.bg(theme::ACTIVE))
            .when(!is_now, |it| it.hover(|style| style.bg(theme::HOVER)))
            .on_click(cx.listener(move |this, _, _, cx| {
                let transport = this.models.transport.clone();
                transport.update(cx, |transport, cx| transport.seek(from, cx));
            }))
            .child(
                words(time, theme::SMALL, theme::TEXT_3)
                    .figures()
                    .flex_none()
                    .w(px(36.0)),
            )
            .child(
                words(text, theme::SMALL, colour)
                    .truncate()
                    .flex_1()
                    .min_w_0(),
            )
            .children(mark.map(|mark| words(mark, theme::SMALL, theme::WARNING).flex_none()))
            .into_any_element()
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.cards.len();
        let fps = self.models.transport.read(cx).fps();
        let rows = uniform_list(
            "translated-cards",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .map(|index| this.line(index, fps, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        div()
            .id("all-translated-cards")
            .role(Role::List)
            .aria_label("Translated cards")
            .h(px(ROW * (count as f32).min(MOST_ROWS)))
            .mx(px(-6.0))
            .child(rows)
            .into_any_element()
    }

    /// Which language, when there are several, and what becomes of it.
    fn head(&self, language: &str, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let codes = self.languages.clone();
        let names = codes.iter().map(|code| language_name(code).to_string());
        let select = Select::new(
            "edited-language",
            "Translation to change",
            names.collect::<Vec<_>>(),
            codes.iter().position(|code| code == language),
            move |index, window, cx| {
                this.update(cx, |this, cx| {
                    this.finish_typing(window, cx);
                    this.language = Some(codes[index].clone());
                    this.refresh(cx);
                });
            },
        );
        let name = language_name(language);
        let removed = language.to_string();
        let remove = Button::quiet("remove-translation", "Remove")
            .named(format!("Remove the {name} captions"))
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(cx.listener(move |this, _, window, cx| {
                let Some(item) = this.item.clone() else {
                    return;
                };
                let planned = |board: &Board, _| remove_translation(board, &item, &removed);
                apply(&this.models, Keep::Edit, planned, window, cx);
            }));
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(32.0))
            .child(select)
            .child(remove)
            .into_any_element()
    }

    fn open_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let says = SharedString::from(open_words(&self.cards)?);
        let translate = Button::secondary("translate-open", "Translate")
            .named("Translate the open cards")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(cx.listener(|this, _, window, cx| this.ask(None, window, cx)));
        let says = small(says.clone())
            .id("open-translations")
            .role(Role::Status)
            .aria_label(says);
        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .py(px(4.0))
            .child(says.min_w_0())
            .child(translate);
        Some(row.into_any_element())
    }
}

impl Render for Translations {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.writes) {
            self.write_shown(window, cx);
        }
        let language = self.language.clone();
        let parts = language.map(|language| {
            let head = self.head(&language, cx);
            let (open, card) = (self.open_row(cx), self.card(cx));
            let list = self.list(cx);
            [Some(head), card, open, Some(list)]
        });
        div()
            .w_full()
            .children(parts.into_iter().flatten().flatten())
    }
}
