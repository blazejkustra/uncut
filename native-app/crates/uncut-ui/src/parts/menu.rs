//! Menus, with menus of their own beside them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Anchor, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render,
    Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, Window, canvas, div, point, px,
};

use gpui_kit::component::FocusTrapElement as _;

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
    does: Does,
}

#[derive(Clone)]
enum Does {
    Run(Run),
    /// Shows these beside it.
    More(Rc<Vec<Entry>>),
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
            does: Does::Run(Rc::new(run)),
        }
    }

    /// An entry with a menu of its own.
    pub fn more(label: impl Into<SharedString>, entries: Vec<Entry>) -> Self {
        Self {
            does: Does::More(Rc::new(entries)),
            ..Self::new(label, |_, _| {})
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

/// Something was chosen, or the menu is no longer wanted.
pub struct Closed;

/// Back to the menu this one belongs to.
struct Back;

pub struct Menu {
    name: SharedString,
    entries: Rc<Vec<Entry>>,
    lit: Option<usize>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    area: Rc<Cell<Bounds<Pixels>>>,
    /// Where the entries with a menu of their own are.
    rows: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    beside: Option<Beside>,
    turning: Option<Task<()>>,
    typed: (String, Option<Instant>),
    is_beside: bool,
}

struct Beside {
    index: usize,
    view: Entity<Menu>,
    _heard: [Subscription; 3],
}

impl EventEmitter<Closed> for Menu {}
impl EventEmitter<Back> for Menu {}

impl Focusable for Menu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

const NARROWEST: f32 = 180.0;
const WIDEST: f32 = 360.0;
/// The pointer may cross other entries on its way to the menu beside.
const TURNS_AFTER: Duration = Duration::from_millis(180);
/// Letters typed faster than this look for a word together.
const ONE_WORD: Duration = Duration::from_millis(700);

/// A menu and where it goes.
pub(super) type Placed = (Entity<Menu>, Point<Pixels>, Anchor);

impl Menu {
    pub(super) fn new(
        name: SharedString,
        entries: Rc<Vec<Entry>>,
        by_keyboard: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut menu = Self {
            name,
            entries,
            lit: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            area: Rc::default(),
            rows: Rc::default(),
            beside: None,
            turning: None,
            typed: (String::new(), None),
            is_beside: false,
        };
        let checked = menu.position(|item| item.checked == Some(true) && item.disabled.is_none());
        menu.lit = checked.or_else(|| {
            let first = menu.position(|item| item.disabled.is_none());
            first.filter(|_| by_keyboard)
        });
        menu.show_lit();
        menu
    }

    fn show_lit(&self) {
        if let Some(lit) = self.lit {
            self.scroll.scroll_to_item(lit);
        }
    }

    fn position(&self, wanted: impl Fn(&Item) -> bool) -> Option<usize> {
        self.entries.iter().position(|entry| match entry {
            Entry::Item(item) => wanted(item),
            Entry::Line | Entry::Note(_) => false,
        })
    }

    fn item(&self, index: usize) -> Option<&Item> {
        match self.entries.get(index) {
            Some(Entry::Item(item)) if item.disabled.is_none() => Some(item),
            _ => None,
        }
    }

    fn step(&mut self, forwards: bool) {
        let count = self.entries.len();
        let from = self.lit.unwrap_or(if forwards { count - 1 } else { 0 });
        let mut steps = (1..=count).map(|step| match forwards {
            true => (from + step) % count,
            false => (from + count - step) % count,
        });
        let next = steps.find(|index| self.item(*index).is_some());
        self.lit = next.or(self.lit);
    }

    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(does) = self.item(index).map(|item| item.does.clone()) else {
            return;
        };
        match does {
            Does::Run(run) => {
                cx.emit(Closed);
                window.defer(cx, move |window, cx| run(window, cx));
            }
            Does::More(_) => self.open_beside(index, false, window, cx),
        }
    }

    fn open_beside(
        &mut self,
        index: usize,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.item(index) else { return };
        let Does::More(entries) = item.does.clone() else {
            return;
        };
        let is_open = self.beside.as_ref().is_some_and(|it| it.index == index);
        if !is_open {
            let name = item.label.clone();
            let view = cx.new(|cx| Self {
                is_beside: true,
                ..Self::new(name, entries, by_keyboard, cx)
            });
            self.beside = Some(Beside {
                index,
                _heard: [
                    cx.subscribe(&view, |_, _, _: &Closed, cx| cx.emit(Closed)),
                    cx.subscribe_in(&view, window, |this, _, _: &Back, window, cx| {
                        this.close_beside(window, cx);
                    }),
                    cx.observe(&view, |_, _, cx| cx.notify()),
                ],
                view,
            });
        }
        if let Some(beside) = self.beside.as_ref().filter(|_| by_keyboard) {
            beside.view.update(cx, |view, cx| {
                view.lit = view
                    .lit
                    .or_else(|| view.position(|it| it.disabled.is_none()));
                window.focus(&view.focus, cx);
            });
        }
        cx.notify();
    }

    fn close_beside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(beside) = self.beside.take() {
            self.lit = Some(beside.index);
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// The menu beside follows the pointer, but not at once.
    fn turn(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = self.beside.as_ref().is_some_and(|it| it.index == index);
        if is_open {
            self.turning = None;
            return;
        }
        if self.beside.is_none() {
            self.open_beside(index, false, window, cx);
            return;
        }
        self.turning = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(TURNS_AFTER).await;
            this.update_in(cx, |this, window, cx| {
                if this.lit == Some(index) {
                    this.beside = None;
                    this.open_beside(index, false, window, cx);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn hover(&mut self, index: usize, is_over: bool, window: &mut Window, cx: &mut Context<Self>) {
        if is_over {
            self.lit = Some(index);
            if !self.focus.is_focused(window) {
                window.focus(&self.focus, cx);
            }
            self.turn(index, window, cx);
        } else if self.lit == Some(index) {
            self.lit = None;
        }
        cx.notify();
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
            "right" => {
                if let Some(index) = self.lit {
                    self.open_beside(index, true, window, cx);
                }
            }
            "left" => cx.emit(Back),
            "escape" if self.is_beside => cx.emit(Back),
            "enter" | "space" => self.press(window, cx),
            "escape" => cx.emit(Closed),
            letter if letter.chars().count() == 1 => self.find(letter),
            _ => {}
        }
        self.show_lit();
        cx.notify();
    }

    fn press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.lit else { return };
        let has_more = |item: &Item| matches!(item.does, Does::More(_));
        match self.item(index).is_some_and(has_more) {
            true => self.open_beside(index, true, window, cx),
            false => self.choose(index, window, cx),
        }
    }

    /// Goes to the next entry that starts with what is typed, or has a word that does.
    fn find(&mut self, letter: &str) {
        let (typed, last) = &self.typed;
        let goes_on = last.is_some_and(|last| last.elapsed() < ONE_WORD);
        let mut word = if goes_on {
            typed.clone()
        } else {
            String::new()
        };
        word.push_str(&letter.to_lowercase());
        let found = match word.chars().count() {
            1 => None,
            _ => self.next_with(&word, 0),
        };
        let found = found.or_else(|| self.next_with(&letter.to_lowercase(), 1));
        self.lit = found.or(self.lit);
        self.typed = (word, Some(Instant::now()));
    }

    fn next_with(&self, word: &str, skips: usize) -> Option<usize> {
        let count = self.entries.len();
        let from = self.lit.map_or(0, |lit| lit + skips);
        let label = |index: &usize| self.item(*index).map(|item| item.label.to_lowercase());
        let starts = |index: &usize| label(index).is_some_and(|it| it.starts_with(word));
        let inside = format!(" {word}");
        let has_word = |index: &usize| label(index).is_some_and(|it| it.contains(&inside));
        let mut places = (0..count).map(|step| (from + step) % count);
        places
            .clone()
            .find(starts)
            .or_else(|| places.find(has_word))
    }

    pub(super) fn holds(&self, at: Point<Pixels>, cx: &App) -> bool {
        let beside = self.beside.as_ref();
        self.area.get().contains(&at) || beside.is_some_and(|it| it.view.read(cx).holds(at, cx))
    }

    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        let beside = self.beside.as_ref();
        self.focus.is_focused(window)
            || beside.is_some_and(|it| it.view.read(cx).has_focus(window, cx))
    }

    /// Nearly as wide as it will be drawn.
    fn width(&self) -> f32 {
        let widths = self.entries.iter().map(|entry| match entry {
            Entry::Item(item) => {
                let letters = item.label.chars().count() + item.key.chars().count();
                letters as f32 * 7.0 + 56.0
            }
            Entry::Line | Entry::Note(_) => 0.0,
        });
        widths.fold(0.0, f32::max).clamp(NARROWEST, WIDEST)
    }

    /// The menus open beside this one, the last on top.
    pub(super) fn all_beside(&self, window: &Window, cx: &App) -> Vec<Placed> {
        let Some(beside) = &self.beside else {
            return Vec::new();
        };
        let Some(row) = self.rows.borrow().get(&beside.index).copied() else {
            return Vec::new();
        };
        let menu = beside.view.read(cx);
        let has_room = row.right() + px(menu.width() + 12.0) <= window.viewport_size().width;
        let (at, corner) = match has_room {
            true => (row.top_right() + point(px(3.0), px(-6.0)), Anchor::TopLeft),
            false => (row.origin + point(px(-3.0), px(-6.0)), Anchor::TopRight),
        };
        let mut placed = vec![(beside.view.clone(), at, corner)];
        placed.extend(menu.all_beside(window, cx));
        placed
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
            div().flex_none().w(px(16.0)).children(
                (item.checked == Some(true)).then(|| icon(Icon::Check, 14.0, theme::TEXT)),
            )
        });
        let has_more = matches!(item.does, Does::More(_));
        let is_beside = self.beside.as_ref().is_some_and(|it| it.index == index);
        let is_lit = self.lit == Some(index) && enabled;
        let rows = self.rows.clone();
        let place = has_more.then(|| {
            let note = move |bounds, _: &mut Window, _: &mut App| {
                rows.borrow_mut().insert(index, bounds);
            };
            canvas(note, |_, (), _, _| ()).absolute().inset_0()
        });
        let arrow = has_more.then(|| {
            let ink = if enabled {
                theme::TEXT_2
            } else {
                theme::DISABLED
            };
            icon(Icon::ChevronRight, 12.0, ink)
        });
        div()
            .id(index)
            .relative()
            .role(match item.checked {
                Some(_) => Role::MenuItemRadio,
                None => Role::MenuItem,
            })
            .aria_label(item.label.clone())
            .when(!item.key.is_empty() && enabled, |it| {
                it.aria_description(item.key.clone())
            })
            .when(has_more, |it| it.aria_expanded(is_beside))
            .when(is_lit, |it| it.aria_active_descendant())
            .when_some(item.checked, |it, checked| it.aria_toggled(checked.into()))
            .when_some(item.disabled.clone(), |it, reason| {
                it.aria_description(format!("Unavailable. {reason}"))
                    .tooltip(Tip::view(reason, SharedString::default(), None))
                    .tooltip_show_delay(theme::TOOLTIP_AFTER)
            })
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .px(px(8.0))
            .rounded(theme::RADIUS_CONTROL)
            .text_color(ink)
            .when(is_lit || is_beside, |it| it.bg(theme::ACTIVE))
            .map(|it| match enabled {
                true => it.cursor_pointer(),
                false => it.cursor_not_allowed(),
            })
            .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                this.hover(index, *over, window, cx);
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.choose(index, window, cx)))
            .children(place)
            .children(mark)
            .children(item.icon.map(|name| icon(name, 16.0, ink)))
            .child(
                div()
                    .flex_auto()
                    .min_w_0()
                    .truncate()
                    .child(item.label.clone()),
            )
            .children((!item.key.is_empty()).then(|| {
                let ink = if enabled {
                    theme::TEXT_2
                } else {
                    theme::DISABLED
                };
                words(item.key.clone(), theme::SMALL, ink).pl(px(16.0))
            }))
            .children(arrow)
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
                    .flex_none()
                    .h(px(1.0))
                    .my(px(4.0))
                    .mx(px(8.0))
                    .bg(theme::BORDER)
                    .into_any_element(),
            })
            .collect();
        let area = self.area.clone();
        let place = canvas(move |bounds, _, _| area.set(bounds), |_, (), _, _| ());
        div()
            .id("menu")
            .role(Role::Menu)
            .aria_label(self.name.clone())
            .occlude()
            .on_key_down(cx.listener(Self::key))
            .popover()
            .rounded(theme::RADIUS_BLOCK)
            .child(place.absolute().inset_0())
            .child(
                div()
                    .id("entries")
                    .flex()
                    .flex_col()
                    .min_w(px(NARROWEST))
                    .max_w(px(WIDEST))
                    .max_h(px(560.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .p(px(5.0))
                    .type_size(theme::BODY)
                    .whitespace_nowrap()
                    .children(rows),
            )
            .focus_trap("menu", &self.focus)
    }
}
