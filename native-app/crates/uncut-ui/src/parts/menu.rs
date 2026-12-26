use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::{Look as _, Run, Tip, icon, words};
use crate::assets::Icon;
use crate::theme;

pub enum Entry {
    Item(Item),
    Line,
    /// Small words that do nothing.
    Note(SharedString),
}

pub struct Item {
    label: SharedString,
    key: SharedString,
    icon: Option<Icon>,
    checked: Option<bool>,
    disabled: Option<SharedString>,
    danger: bool,
    run: Run,
}

impl Item {
    pub fn new(
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            key: SharedString::default(),
            icon: None,
            checked: None,
            disabled: None,
            danger: false,
            run: std::rc::Rc::new(run),
        }
    }

    pub fn key(mut self, key: impl Into<SharedString>) -> Self {
        self.key = key.into();
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// The reason it can't run, if it can't. It keeps its place in the menu.
    pub fn disabled(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.disabled = reason.map(Into::into);
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

impl From<Item> for Entry {
    fn from(item: Item) -> Self {
        Self::Item(item)
    }
}

pub struct Closed;

pub struct Menu {
    entries: Vec<Entry>,
    lit: Option<usize>,
    focus: FocusHandle,
    width: f32,
}

impl EventEmitter<Closed> for Menu {}

impl Focusable for Menu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Menu {
    pub(super) fn new(entries: Vec<Entry>, by_keyboard: bool, cx: &mut Context<Self>) -> Self {
        let mut menu = Self {
            entries,
            lit: None,
            focus: cx.focus_handle(),
            width: 180.0,
        };
        let checked = menu.position(|item| item.checked == Some(true));
        menu.lit = checked.or_else(|| {
            let first = menu.position(|item| item.disabled.is_none());
            first.filter(|_| by_keyboard)
        });
        menu
    }

    fn position(&self, wanted: impl Fn(&Item) -> bool) -> Option<usize> {
        self.entries.iter().position(|entry| match entry {
            Entry::Item(item) => wanted(item),
            Entry::Line | Entry::Note(_) => false,
        })
    }

    fn can_run(&self, index: usize) -> bool {
        matches!(&self.entries[index], Entry::Item(item) if item.disabled.is_none())
    }

    fn step(&mut self, forwards: bool) {
        let count = self.entries.len();
        let from = self.lit.unwrap_or(if forwards { count - 1 } else { 0 });
        let mut next = from;
        for _ in 0..count {
            next = match forwards {
                true => (next + 1) % count,
                false => (next + count - 1) % count,
            };
            if self.can_run(next) {
                self.lit = Some(next);
                return;
            }
        }
    }

    fn run(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Entry::Item(item) = &self.entries[index] else {
            return;
        };
        if item.disabled.is_some() {
            return;
        }
        let run = item.run.clone();
        cx.emit(Closed);
        window.defer(cx, move |window, cx| run(window, cx));
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        match event.keystroke.key.as_str() {
            "down" => self.step(true),
            "up" => self.step(false),
            "home" => {
                self.lit = None;
                self.step(true);
            }
            "end" => {
                self.lit = None;
                self.step(false);
            }
            "enter" | "space" => {
                if let Some(index) = self.lit {
                    self.run(index, window, cx);
                }
            }
            "escape" | "tab" => cx.emit(Closed),
            letter => {
                let letter = letter.to_lowercase();
                let starts = |item: &Item| item.label.to_lowercase().starts_with(&letter);
                if let Some(index) = self.position(starts) {
                    self.lit = Some(index);
                }
            }
        }
        cx.notify();
    }

    fn row(&self, index: usize, item: &Item, cx: &mut Context<Self>) -> impl IntoElement {
        let enabled = item.disabled.is_none();
        let ink = match (enabled, item.danger) {
            (false, _) => theme::DISABLED,
            (true, true) => theme::ERROR,
            (true, false) => theme::TEXT,
        };
        let has_marks = self.position(|item| item.checked.is_some()).is_some();
        let mark = has_marks.then(|| {
            div().w(px(16.0)).children(
                (item.checked == Some(true)).then(|| icon(Icon::Check, 14.0, theme::TEXT)),
            )
        });
        div()
            .id(index)
            .role(match item.checked {
                Some(_) => Role::MenuItemRadio,
                None => Role::MenuItem,
            })
            .aria_label(item.label.clone())
            .when_some(item.checked, |it, checked| it.aria_selected(checked))
            .when_some(item.disabled.clone(), |it, reason| {
                it.aria_description(format!("Unavailable. {reason}"))
                    .tooltip(Tip::view(reason, SharedString::default(), None))
                    .tooltip_show_delay(theme::TOOLTIP_AFTER)
            })
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .px(px(8.0))
            .rounded(theme::RADIUS_CONTROL)
            .text_color(ink)
            .when(self.lit == Some(index) && enabled, |it| {
                it.bg(theme::ACTIVE)
            })
            .map(|it| match enabled {
                true => it.cursor_pointer(),
                false => it.cursor_not_allowed(),
            })
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                this.lit = over.then_some(index);
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.run(index, window, cx)))
            .children(mark)
            .children(item.icon.map(|name| icon(name, 16.0, ink)))
            .child(div().flex_1().child(item.label.clone()))
            .children(
                (!item.key.is_empty())
                    .then(|| words(item.key.clone(), theme::SMALL, theme::TEXT_2).pl(px(16.0))),
            )
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = (0..self.entries.len())
            .map(|index| match &self.entries[index] {
                Entry::Item(item) => self.row(index, item, cx).into_any_element(),
                Entry::Note(text) => words(text.clone(), theme::SMALL, theme::TEXT_3)
                    .whitespace_normal()
                    .max_w(px(260.0))
                    .px(px(8.0))
                    .py(px(5.0))
                    .into_any_element(),
                Entry::Line => div()
                    .h(px(1.0))
                    .my(px(4.0))
                    .mx(px(8.0))
                    .bg(theme::BORDER)
                    .into_any_element(),
            })
            .collect();
        div()
            .id("menu")
            .role(Role::Menu)
            .aria_label("Menu")
            .track_focus(&self.focus)
            .occlude()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(Closed)))
            .popover()
            .min_w(px(self.width))
            .max_h(px(480.0))
            .overflow_y_scroll()
            .p(px(5.0))
            .rounded(theme::RADIUS_BLOCK)
            .type_size(theme::BODY)
            .whitespace_nowrap()
            .children(rows)
    }
}
