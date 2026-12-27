//! The words of the card at the playhead, to be fixed where they stand, and the list of all cards.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, Role, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, UniformListScrollHandle,
    Window, div, px, uniform_list,
};
use gpui_kit::component::input::{Enter, Escape, InputEvent, InputState};
use uncut_core::captions::{CaptionsEdit, Card, CardBreak, Cards, WordFix};
use uncut_model::{Id, Item, Project};

use crate::desk::Models;
use crate::number::clock;
use crate::parts::{Button, Look as _, Tip, go_home, ring, words};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::edit_captions;
use crate::values::{Keep, apply};

const ROW: f32 = 26.0;
const MOST_ROWS: f32 = 8.0;
const WORD: f32 = 24.0;

pub struct CaptionCards {
    models: Models,
    item: Option<Id>,
    /// The project the cards were made of.
    made_of: Option<Arc<Project>>,
    cards: Arc<Cards>,
    /// The card at the playhead.
    now: Option<usize>,
    /// The word that was picked last, by its place in the transcript.
    chosen: Option<usize>,
    typing: Option<Typing>,
    clock: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

struct Typing {
    index: usize,
    input: Entity<InputState>,
    before: String,
    original: String,
    _events: Subscription,
}

fn original_of(item: &Item, index: usize) -> String {
    let word = item.words.as_ref().and_then(|words| words.get(index));
    word.map_or_else(String::new, |word| word.text.trim().to_string())
}

/// What a fix made of a word. Empty hides it.
fn fix_of(item: &Item, index: usize) -> Option<&str> {
    let mut edits = item.edits.iter().flatten();
    let edit = edits.find(|edit| edit.word as usize == index)?;
    Some(edit.text.trim())
}

fn has_break(item: &Item, index: usize) -> bool {
    let mut breaks = item.breaks.iter().flatten();
    breaks.any(|it| *it as usize == index)
}

fn words_of(card: &Card) -> Range<usize> {
    let first = card.words.first().map_or(0, |word| word.index);
    let last = card.words.last().map_or(0, |word| word.index);
    first..last + 1
}

fn text_of(card: &Card) -> String {
    let words: Vec<&str> = card.words.iter().map(|word| word.text.as_str()).collect();
    words.join(" ")
}

fn fixing(index: usize, text: Option<String>) -> CaptionsEdit {
    CaptionsEdit {
        words: vec![WordFix {
            index: index as f64,
            text,
        }],
        ..CaptionsEdit::default()
    }
}

fn breaking(index: usize, on: bool) -> CaptionsEdit {
    CaptionsEdit {
        breaks: vec![CardBreak {
            index: index as f64,
            on,
        }],
        ..CaptionsEdit::default()
    }
}

fn small(text: impl Into<SharedString>) -> gpui::Div {
    words(text, theme::SMALL, theme::TEXT_3).whitespace_normal()
}

impl CaptionCards {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |this, _, cx| this.refresh(cx))
            .detach();
        cx.observe(&models.transport, |this, _, cx| this.follow(cx))
            .detach();
        Self {
            models,
            item: None,
            made_of: None,
            cards: Arc::default(),
            now: None,
            chosen: None,
            typing: None,
            clock: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn show(&mut self, item: Option<Id>, cx: &mut Context<Self>) {
        if self.item != item {
            self.item = item;
            self.made_of = None;
            self.chosen = None;
            self.typing = None;
            self.refresh(cx);
        }
    }

    fn board(&self, cx: &App) -> Option<Arc<Board>> {
        self.models.session.read(cx).kept_board()
    }

    fn item<'a>(&self, board: &'a Board) -> Option<&'a Item> {
        let clip = board.clip(self.item.as_deref()?)?;
        Some(&clip.item)
    }

    /// Makes the cards again when the project has changed.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(board) = self.board(cx).filter(|_| self.item.is_some()) else {
            self.clock = None;
            return;
        };
        let known = self.made_of.as_ref();
        if known.is_some_and(|known| Arc::ptr_eq(known, &board.project)) {
            return;
        }
        let cards = self
            .item(&board)
            .map(|item| Cards::new(&board.project, item));
        self.cards = Arc::new(cards.unwrap_or_default());
        self.made_of = Some(board.project.clone());
        self.follow(cx);
        cx.notify();
    }

    /// Finds the card at the playhead, and wakes again when that changes. A word that is being
    /// typed keeps its card.
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.clock = None;
        if self.item.is_none() || self.typing.is_some() {
            return;
        }
        let transport = self.models.transport.read(cx);
        let position = transport.position();
        let frame = position.frame.floor();
        let all = self.cards.as_slice();
        let card = self.cards.at(frame);
        let next = match card {
            Some(card) => Some(card.to),
            None => all
                .get(all.partition_point(|card| card.from <= frame))
                .map(|card| card.from),
        };
        let now = card.and_then(|card| all.iter().position(|it| std::ptr::eq(it, card)));
        if let Some(next) = next.filter(|_| position.rate > 0.0) {
            let seconds = (next - position.frame) / transport.fps() / position.rate;
            let wait = Duration::from_secs_f64(seconds.max(0.004));
            self.clock = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, Self::follow).ok();
            }));
        }
        if now != self.now {
            self.now = now;
            if let Some(now) = now {
                self.scroll.scroll_to_item(now, ScrollStrategy::Nearest);
            }
            cx.notify();
        }
    }

    fn edit(&self, edit: &CaptionsEdit, window: &mut Window, cx: &mut App) {
        let Some(item) = self.item.clone() else {
            return;
        };
        let planned = |board: &Board, _| edit_captions(board, &item, edit);
        apply(&self.models, Keep::Edit, planned, window, cx);
    }

    fn start_typing(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_typing(window, cx);
        let Some(board) = self.board(cx) else { return };
        let Some(item) = self.item(&board) else {
            return;
        };
        let original = original_of(item, index);
        let before = fix_of(item, index).unwrap_or(&original).to_string();
        let shown = before.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(shown));
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Blur => this.finish_typing(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.chosen = Some(index);
        self.typing = Some(Typing {
            index,
            input,
            before,
            original,
            _events: events,
        });
        cx.notify();
    }

    /// Keeps what was typed when it's new. The words of the transcript need no fix.
    fn finish_typing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typing) = self.typing.take() else {
            return;
        };
        let value = typing.input.read(cx).value();
        let words: Vec<&str> = value.split_whitespace().collect();
        let text = words.join(" ");
        if text != typing.before {
            let fix = (text != typing.original).then_some(text);
            self.edit(&fixing(typing.index, fix), window, cx);
        }
        self.follow(cx);
        cx.notify();
    }

    fn give_up_typing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.typing = None;
        go_home(window, cx);
        self.follow(cx);
        cx.notify();
    }

    fn field(&self, typing: &Typing, cx: &mut Context<Self>) -> AnyElement {
        let letters = typing.input.read(cx).value().chars().count();
        let width = (letters as f32 * 7.6 + 18.0).clamp(44.0, 220.0);
        div()
            .id("caption-word")
            .h(px(WORD))
            .w(px(width))
            .px(px(6.0))
            .flex()
            .items_center()
            .rounded(theme::RADIUS_CLIP)
            .bg(theme::RAISED)
            .border_1()
            .border_color(theme::ACCENT)
            .type_size(theme::BODY)
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.give_up_typing(window, cx);
            }))
            .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                cx.stop_propagation();
                this.finish_typing(window, cx);
                go_home(window, cx);
            }))
            .child(crate::parts::bare_input(
                format!("Word: {}", typing.before).into(),
                &typing.input,
                theme::BODY,
            ))
            .into_any_element()
    }

    /// A word that shows, or one that a fix hides.
    fn word(&self, item: &Item, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let original = original_of(item, index);
        let fix = fix_of(item, index);
        let is_hidden = fix == Some("");
        let is_chosen = self.chosen == Some(index);
        let shown: SharedString = match fix {
            Some(fix) if !is_hidden => fix.to_string().into(),
            _ => original.clone().into(),
        };
        let says: SharedString = match fix {
            _ if is_hidden => format!("{original}, hidden. Show it again").into(),
            Some(_) => format!("{shown}, the transcript says {original}").into(),
            None => format!("Fix {shown}").into(),
        };
        let tip = (is_hidden || fix.is_some()).then(|| says.clone());
        let press =
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| match is_hidden {
                true => this.edit(&fixing(index, None), window, cx),
                false => this.start_typing(index, window, cx),
            };
        let typed = press;
        div()
            .id(("caption-word", index))
            .role(Role::Button)
            .aria_label(says)
            .tab_index(0)
            .h(px(WORD))
            .px(px(6.0))
            .flex()
            .items_center()
            .rounded(theme::RADIUS_CLIP)
            .border_1()
            .border_color(if is_chosen {
                theme::BORDER_STRONG
            } else {
                theme::CLEAR
            })
            .bg(theme::RAISED)
            .type_size(theme::BODY)
            .text_color(if is_hidden {
                theme::TEXT_3
            } else {
                theme::TEXT
            })
            .when(is_hidden, |it| it.line_through())
            .when(fix.is_some() && !is_hidden, |it| {
                it.underline().text_decoration_color(theme::ACCENT)
            })
            .cursor_pointer()
            .hover(|style| style.bg(theme::ACTIVE))
            .focus_visible(ring)
            .when_some(tip, |it, tip| {
                it.tooltip(Tip::view(tip, SharedString::default(), None))
                    .tooltip_show_delay(theme::TOOLTIP_AFTER)
            })
            .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" {
                    cx.stop_propagation();
                    typed(this, window, cx);
                }
            }))
            .child(shown)
            .into_any_element()
    }

    fn row_of_words(
        &self,
        item: &Item,
        indices: impl Iterator<Item = usize>,
        name: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words: Vec<AnyElement> = indices
            .map(|index| match &self.typing {
                Some(typing) if typing.index == index => self.field(typing, cx),
                _ => self.word(item, index, cx),
            })
            .collect();
        let name = name.into();
        div()
            .id(name.clone())
            .role(Role::Group)
            .aria_label(name)
            .flex()
            .flex_wrap()
            .gap(px(4.0))
            .py(px(4.0))
            .children(words)
            .into_any_element()
    }

    /// What can be done with the word that was picked.
    fn actions(&self, item: &Item, card: &Card, cx: &mut Context<Self>) -> Option<AnyElement> {
        let index = self.chosen.filter(|index| words_of(card).contains(index))?;
        let is_first = words_of(card).start == index;
        let action = |id: &'static str, label: &'static str, edit: CaptionsEdit| {
            Button::quiet(id, label)
                .size(theme::SMALL)
                .height(theme::DENSE)
                .padding(6.0)
                .on_press(cx.listener(move |this, _, window, cx| {
                    this.finish_typing(window, cx);
                    this.edit(&edit, window, cx);
                }))
        };
        let around = match (is_first, has_break(item, index)) {
            (false, _) => Some(("split-card", "Start a card here", breaking(index, true))),
            (true, true) => Some((
                "join-card",
                "Join to the card before",
                breaking(index, false),
            )),
            (true, false) => None,
        };
        let is_fixed = fix_of(item, index).is_some();
        let hide = action("hide-word", "Hide", fixing(index, Some(String::new())));
        let back = is_fixed.then(|| action("restore-word", "Undo the fix", fixing(index, None)));
        Some(
            div()
                .flex()
                .flex_wrap()
                .ml(px(-6.0))
                .children(around.map(|(id, label, edit)| action(id, label, edit)))
                .child(hide)
                .children(back)
                .into_any_element(),
        )
    }

    fn card(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let Some(card) = self.now.and_then(|now| self.cards.as_slice().get(now)) else {
            let text = match self.cards.as_slice().is_empty() {
                true => "Nothing is said on the main track here.",
                false => "No caption at the playhead. Pick a card below to fix its words.",
            };
            return small(text).py(px(4.0)).into_any_element();
        };
        let indices = words_of(card);
        let shows = |index: usize| card.words.iter().any(|word| word.index == index);
        let is_there = |index: &usize| shows(*index) || fix_of(item, *index) == Some("");
        div()
            .child(self.row_of_words(item, indices.filter(is_there), "Card at the playhead", cx))
            .children(self.actions(item, card, cx))
            .into_any_element()
    }

    /// Words that a fix hides, also those of cards that are hidden as a whole.
    fn hidden(&self, item: &Item, cx: &mut Context<Self>) -> Option<AnyElement> {
        let edits = item.edits.iter().flatten();
        let hidden = edits.filter(|edit| edit.text.trim().is_empty());
        let hidden: Vec<usize> = hidden.map(|edit| edit.word as usize).collect();
        (!hidden.is_empty()).then(|| {
            div()
                .pt(px(8.0))
                .child(small("Hidden words, press one to show it again"))
                .child(self.row_of_words(item, hidden.into_iter(), "Hidden words", cx))
                .into_any_element()
        })
    }

    fn line(&self, index: usize, fps: f64, cx: &mut Context<Self>) -> AnyElement {
        let card = &self.cards.as_slice()[index];
        let is_now = self.now == Some(index);
        let (from, text) = (card.from, text_of(card));
        let time = clock(from / fps);
        div()
            .id(index)
            .role(Role::ListItem)
            .aria_label(format!("{time}, {text}"))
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
                words(text, theme::SMALL, theme::TEXT)
                    .truncate()
                    .flex_1()
                    .min_w_0(),
            )
            .into_any_element()
    }

    fn list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let count = self.cards.as_slice().len();
        if count == 0 {
            return None;
        }
        let fps = self.models.transport.read(cx).fps();
        let rows = uniform_list(
            "caption-cards",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .map(|index| this.line(index, fps, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let title = match count {
            1 => "1 card".to_string(),
            _ => format!("{count} cards"),
        };
        Some(
            div()
                .pt(px(8.0))
                .child(small(title).pb(px(4.0)))
                .child(
                    div()
                        .id("all-cards")
                        .role(Role::List)
                        .aria_label("All cards")
                        .h(px(ROW * (count as f32).min(MOST_ROWS)))
                        .mx(px(-6.0))
                        .child(rows),
                )
                .into_any_element(),
        )
    }
}

impl Render for CaptionCards {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board = self.board(cx);
        let item = board.as_deref().and_then(|board| self.item(board));
        let parts = item.map(|item| {
            let card = self.card(item, cx);
            let hidden = self.hidden(item, cx);
            (card, hidden)
        });
        let (card, hidden) = parts.unzip();
        div()
            .w_full()
            .children(card)
            .children(hidden.flatten())
            .children(self.list(cx))
    }
}
