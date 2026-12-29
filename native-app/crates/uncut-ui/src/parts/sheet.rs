//! What lies over the panels of a window: one menu, one sheet, one toast.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, AnyView, App, AppContext as _, Bounds,
    Context, Entity, FocusHandle, Focusable as _, Global, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseDownEvent, ParentElement as _, Pixels, Point, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, WindowId, anchored,
    deferred, div, point, px,
};

use gpui_kit::component::FocusTrapElement as _;

use super::menu::{Closed, Entry, Menu};
use super::tip::watch_presses;
use super::{Button, Look as _, Press, Toast, Toasts, give_up_hold, shadow, words};
use crate::assets::Icon;
use crate::theme;

#[derive(Default)]
struct Windows(HashMap<WindowId, Entity<Popups>>);

impl Global for Windows {}

/// The popups of this window.
pub fn popups(window: &mut Window, cx: &mut App) -> Entity<Popups> {
    let id = window.window_handle().window_id();
    if let Some(popups) = cx.default_global::<Windows>().0.get(&id) {
        return popups.clone();
    }
    let popups = cx.new(Popups::new);
    cx.default_global::<Windows>().0.insert(id, popups.clone());
    popups
}

/// Gives the keyboard back to the window.
pub fn go_home(window: &mut Window, cx: &mut App) {
    let home = popups(window, cx).read(cx).home.clone();
    window.focus(&home, cx);
}

/// The next key is for what a click just put on the timeline. By keyboard the place is kept.
pub fn leave_after_click(window: &mut Window, cx: &mut App) {
    if !window.last_input_was_keyboard() {
        go_home(window, cx);
    }
}

pub struct Popups {
    /// The keyboard goes here when nothing else has it.
    pub home: FocusHandle,
    pub toasts: Entity<Toasts>,
    menu: Option<OpenMenu>,
    panel: Option<OpenPanel>,
    /// The last one has the keyboard. One lies over another only while it answers it.
    sheets: Vec<OpenSheet>,
}

struct OpenMenu {
    view: Entity<Menu>,
    at: Point<Pixels>,
    corner: Anchor,
    back: Option<FocusHandle>,
    _heard: [Subscription; 2],
}

/// Controls of one value, over the panels, under what opened them.
struct OpenPanel {
    view: AnyView,
    focus: FocusHandle,
    at: Point<Pixels>,
    corner: Anchor,
    back: Option<FocusHandle>,
}

struct OpenSheet {
    view: AnyView,
    focus: FocusHandle,
    back: Option<FocusHandle>,
}

impl Popups {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            home: cx.focus_handle(),
            toasts: cx.new(|_| Toasts::default()),
            menu: None,
            panel: None,
            sheets: Vec::new(),
        }
    }

    pub fn has_sheet(&self) -> bool {
        !self.sheets.is_empty()
    }

    /// Something lies over the panels.
    pub fn is_open(&self) -> bool {
        self.menu.is_some() || self.panel.is_some() || !self.sheets.is_empty()
    }

    /// What has the keyboard while something lies over the panels.
    pub fn top(&self, cx: &App) -> Option<FocusHandle> {
        let menu = self.menu.as_ref().map(|menu| menu.view.focus_handle(cx));
        let panel = self.panel.as_ref().map(|panel| panel.focus.clone());
        let sheet = self.sheets.last().map(|sheet| sheet.focus.clone());
        menu.or(panel).or(sheet)
    }

    /// Whether the keyboard is in the topmost of what lies over the panels.
    pub fn have_focus(&self, window: &Window, cx: &App) -> bool {
        let within = |focus: &FocusHandle| focus.contains_focused(window, cx);
        match (&self.menu, &self.panel, self.sheets.last()) {
            (Some(menu), ..) => menu.view.read(cx).has_focus(window, cx),
            (None, panel, sheet) => {
                panel.as_ref().is_some_and(|it| within(&it.focus))
                    || sheet.is_some_and(|it| within(&it.focus))
            }
        }
    }

    /// Opens a menu under a control.
    pub fn menu_under(press: &Press, entries: Vec<Entry>, window: &mut Window, cx: &mut App) {
        let at = press.bounds.bottom_left() + point(px(0.0), px(4.0));
        Self::open_menu(at, Anchor::TopLeft, entries, window, cx);
    }

    /// Opens a menu under a control, along its right edge.
    pub fn menu_under_right(press: &Press, entries: Vec<Entry>, window: &mut Window, cx: &mut App) {
        let at = press.bounds.bottom_right() + point(px(0.0), px(4.0));
        Self::open_menu(at, Anchor::TopRight, entries, window, cx);
    }

    pub fn menu_above(press: &Press, entries: Vec<Entry>, window: &mut Window, cx: &mut App) {
        let at = press.bounds.origin - point(px(0.0), px(4.0));
        Self::open_menu(at, Anchor::BottomLeft, entries, window, cx);
    }

    pub fn menu_above_right(press: &Press, entries: Vec<Entry>, window: &mut Window, cx: &mut App) {
        let at = press.bounds.top_right() - point(px(0.0), px(4.0));
        Self::open_menu(at, Anchor::BottomRight, entries, window, cx);
    }

    /// Opens a menu of its own name, for what is under the pointer.
    pub fn menu_of(
        name: impl Into<SharedString>,
        at: Point<Pixels>,
        entries: Vec<Entry>,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::open_named(name.into(), at, Anchor::TopLeft, entries, window, cx);
    }

    pub fn menu_at(at: Point<Pixels>, entries: Vec<Entry>, window: &mut Window, cx: &mut App) {
        Self::open_menu(at, Anchor::TopLeft, entries, window, cx);
    }

    fn open_menu(
        at: Point<Pixels>,
        corner: Anchor,
        entries: Vec<Entry>,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::open_named("Menu".into(), at, corner, entries, window, cx);
    }

    fn open_named(
        name: SharedString,
        at: Point<Pixels>,
        corner: Anchor,
        entries: Vec<Entry>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if entries.is_empty() {
            return;
        }
        let by_keyboard = window.last_input_was_keyboard();
        let back = window.focused(cx);
        popups(window, cx).update(cx, |this, cx| {
            let view = cx.new(|cx| Menu::new(name, Rc::new(entries), by_keyboard, cx));
            window.focus(&view.focus_handle(cx), cx);
            let closed = cx.subscribe_in(&view, window, |this, _, _: &Closed, window, cx| {
                this.close_menu(window, cx);
            });
            let grown = cx.observe(&view, |_, _, cx| cx.notify());
            this.menu = Some(OpenMenu {
                view,
                at,
                corner,
                back,
                _heard: [closed, grown],
            });
            cx.notify();
        });
    }

    /// What had the keyboard before a menu whose entry opens something.
    fn behind_menu(window: &mut Window, cx: &mut App) -> Option<FocusHandle> {
        popups(window, cx).update(cx, |this, cx| this.close_menu(window, cx));
        window.focused(cx)
    }

    /// A menu may be larger than the panel that opened it.
    fn is_on_menu(&self, at: Point<Pixels>, cx: &App) -> bool {
        let menu = self.menu.as_ref();
        menu.is_some_and(|menu| menu.view.read(cx).holds(at, cx))
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.take() {
            if menu.view.read(cx).has_focus(window, cx) {
                window.focus(&menu.back.unwrap_or_else(|| self.home.clone()), cx);
            }
            cx.notify();
        }
    }

    /// Opens a view under a control, along its right edge.
    pub fn panel_under(press: &Press, view: AnyView, window: &mut Window, cx: &mut App) {
        let at = press.bounds.bottom_right() + point(px(0.0), px(6.0));
        Self::open_panel(at, Anchor::TopRight, view, window, cx);
    }

    pub fn panel_at(at: Point<Pixels>, view: AnyView, window: &mut Window, cx: &mut App) {
        Self::open_panel(at, Anchor::TopLeft, view, window, cx);
    }

    pub fn panel_above(press: &Press, view: AnyView, window: &mut Window, cx: &mut App) {
        let at = press.bounds.top_right() - point(px(0.0), px(6.0));
        Self::open_panel(at, Anchor::BottomRight, view, window, cx);
    }

    /// Opens a view at the bottom of the window beside a column, so that the column with the
    /// pressed control stays in sight.
    pub fn panel_beside(
        column: Bounds<Pixels>,
        width: f32,
        view: AnyView,
        window: &mut Window,
        cx: &mut App,
    ) {
        let gap = px(8.0);
        let size = window.viewport_size();
        let floor = size.height - gap;
        let has_room = column.right() + px(width) + gap * 2.0 <= size.width;
        let (at, corner) = match has_room {
            true => (point(column.right() + gap, floor), Anchor::BottomLeft),
            false => (point(column.left() - gap, floor), Anchor::BottomRight),
        };
        Self::open_panel(at, corner, view, window, cx);
    }

    fn open_panel(
        at: Point<Pixels>,
        corner: Anchor,
        view: AnyView,
        window: &mut Window,
        cx: &mut App,
    ) {
        let back = Self::behind_menu(window, cx);
        popups(window, cx).update(cx, |this, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            this.panel = Some(OpenPanel {
                view,
                focus,
                at,
                corner,
                back,
            });
            cx.notify();
        });
    }

    pub fn close_panel_of(window: &mut Window, cx: &mut App) {
        popups(window, cx).update(cx, |this, cx| this.close_panel(window, cx));
    }

    fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.panel.take() {
            window.focus(&panel.back.unwrap_or_else(|| self.home.clone()), cx);
            cx.notify();
        }
    }

    fn draw_panel(&self, panel: &OpenPanel, cx: &mut Context<Self>) -> AnyElement {
        let body = div()
            .occlude()
            .popover()
            .rounded(theme::RADIUS_BLOCK)
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if !this.is_on_menu(event.position, cx) {
                    this.close_panel(window, cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    if !give_up_hold(window, cx) {
                        this.close_panel(window, cx);
                    }
                }
            }))
            .child(panel.view.clone())
            .focus_trap("panel", &panel.focus);
        let place = anchored()
            .position(panel.at)
            .anchor(panel.corner)
            .snap_to_window_with_margin(px(8.0))
            .child(body);
        deferred(place).with_priority(2).into_any_element()
    }

    /// The sheet has the keyboard. Its view may give it to a field after this.
    pub fn open_sheet(view: AnyView, window: &mut Window, cx: &mut App) {
        let back = Self::behind_menu(window, cx);
        popups(window, cx).update(cx, |this, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            this.sheets = vec![OpenSheet { view, focus, back }];
            cx.notify();
        });
    }

    /// Leaves an open sheet as it is, under this one.
    pub fn open_over(view: AnyView, window: &mut Window, cx: &mut App) {
        let back = Self::behind_menu(window, cx);
        popups(window, cx).update(cx, |this, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            this.sheets.push(OpenSheet { view, focus, back });
            cx.notify();
        });
    }

    /// What lay over a project that is gone.
    pub fn close_all(window: &mut Window, cx: &mut App) {
        popups(window, cx).update(cx, |this, cx| {
            this.close_menu(window, cx);
            this.close_panel(window, cx);
            this.sheets.clear();
            cx.notify();
        });
    }

    pub fn close_sheet(window: &mut Window, cx: &mut App) {
        popups(window, cx).update(cx, |this, cx| {
            if let Some(sheet) = this.sheets.pop() {
                window.focus(&sheet.back.unwrap_or_else(|| this.home.clone()), cx);
                cx.notify();
            }
        });
    }

    pub fn toast(toast: Toast, window: &mut Window, cx: &mut App) -> usize {
        let toasts = popups(window, cx).read(cx).toasts.clone();
        toasts.update(cx, |toasts, cx| toasts.show(toast, cx))
    }

    pub fn withdraw_toast(number: usize, window: &mut Window, cx: &mut App) {
        let toasts = popups(window, cx).read(cx).toasts.clone();
        toasts.update(cx, |toasts, cx| toasts.withdraw(number, cx));
    }

    /// The toast about something says this from now on, if it still shows.
    pub fn retell(cause: &str, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        let toasts = popups(window, cx).read(cx).toasts.clone();
        toasts.update(cx, |toasts, cx| toasts.retell(cause, text.into(), cx));
    }

    /// Closes the toast about something at once.
    pub fn close_about(cause: &str, window: &mut Window, cx: &mut App) {
        let toasts = popups(window, cx).read(cx).toasts.clone();
        toasts.update(cx, |toasts, cx| toasts.close_about(cause, cx));
    }

    /// Closes the toast about something that is no longer so, once it could be read.
    pub fn settle(cause: &str, window: &mut Window, cx: &mut App) {
        let toasts = popups(window, cx).read(cx).toasts.clone();
        toasts.update(cx, |toasts, cx| toasts.settle(cause, cx));
    }

    fn key_in_sheet(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && !self.sheets.is_empty() {
            cx.stop_propagation();
            if !give_up_hold(window, cx) {
                window.defer(cx, Self::close_sheet);
            }
        }
    }

    fn draw_sheet(&self, sheet: &OpenSheet, cx: &mut Context<Self>) -> AnyElement {
        let entry = || Animation::new(theme::SHEET_IN).with_easing(theme::ease);
        let body = div()
            .occlude()
            .on_key_down(cx.listener(Self::key_in_sheet))
            .child(sheet.view.clone())
            .focus_trap("sheet", &sheet.focus)
            .with_animation("sheet-in", entry(), |it, part| {
                it.opacity(part).mt(px(8.0 - 8.0 * part))
            });
        let scrim = div()
            .id("scrim")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::SCRIM)
            .child(body);
        deferred(scrim).with_priority(1).into_any_element()
    }
}

impl Render for Popups {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sheets: Vec<_> = self
            .sheets
            .iter()
            .map(|sheet| self.draw_sheet(sheet, cx))
            .collect();
        let menus = self
            .menu
            .as_ref()
            .map(|menu| draw_menus(menu, window, cx))
            .unwrap_or_default();
        let panel = self.panel.as_ref().map(|panel| self.draw_panel(panel, cx));
        div()
            .absolute()
            .inset_0()
            .child(watch_presses())
            .children(sheets)
            .children(panel)
            .children(menus)
    }
}

/// The menu with those open beside it.
fn draw_menus(menu: &OpenMenu, window: &Window, cx: &mut Context<Popups>) -> Vec<AnyElement> {
    let first = (menu.view.clone(), menu.at, menu.corner);
    let beside = menu.view.read(cx).all_beside(window, cx);
    let drawn = [first].into_iter().chain(beside).enumerate();
    let drawn = drawn.map(|(depth, (view, at, corner))| {
        let body = div().child(view);
        let body = match depth {
            0 => body.on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if !this.is_on_menu(event.position, cx) {
                    this.close_menu(window, cx);
                }
            })),
            _ => body,
        };
        let place = anchored()
            .position(at)
            .anchor(corner)
            .snap_to_window_with_margin(px(8.0))
            .child(body);
        deferred(place).with_priority(2 + depth).into_any_element()
    });
    drawn.collect()
}

/// The frame of a sheet: its title, its content and its buttons.
pub fn sheet(
    title: impl Into<SharedString>,
    width: f32,
    content: impl IntoElement,
    buttons: Vec<AnyElement>,
) -> impl IntoElement {
    sheet_with(title, width, None, content, buttons)
}

/// A sheet with a line of text beside its buttons.
pub fn sheet_with(
    title: impl Into<SharedString>,
    width: f32,
    note: Option<SharedString>,
    content: impl IntoElement,
    buttons: Vec<AnyElement>,
) -> impl IntoElement {
    let title = title.into();
    let close = Button::icon("close-sheet", Icon::Close, "Close")
        .on_press(|_, window, cx| Popups::close_sheet(window, cx));
    let head = div()
        .h(px(56.0))
        .pl(px(24.0))
        .pr(px(16.0))
        .flex()
        .items_center()
        .justify_between()
        .child(words(title.clone(), theme::TITLE, theme::TEXT).font_weight(theme::SEMIBOLD))
        .child(close);
    let note = note.map(|note| {
        words(note.clone(), theme::SMALL, theme::TEXT_2)
            .figures()
            .id("sheet-note")
            .role(Role::Status)
            .aria_label(note)
    });
    let foot = div()
        .mt(px(24.0))
        .h(px(60.0))
        .px(px(24.0))
        .border_t_1()
        .border_color(theme::HAIRLINE)
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(div().flex_1().children(note))
        .children(buttons);
    div()
        .id("dialog")
        .role(Role::Dialog)
        .aria_label(title)
        .w(px(width))
        .bg(theme::SHEET)
        .rounded(theme::RADIUS_SHEET)
        .border_1()
        .border_color(theme::BORDER)
        .shadow(vec![shadow(24.0, 64.0, 0.6)])
        .flex()
        .flex_col()
        .child(head)
        .child(div().px(px(24.0)).child(content))
        .child(foot)
}
