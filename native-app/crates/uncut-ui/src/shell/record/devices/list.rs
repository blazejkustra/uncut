//! Many devices, in a list with a search.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::shown::Offered;
use crate::assets::Icon;
use crate::parts::{Popups, Press, Scrollbar, TextField, icon, words};
use crate::recording::Phone;
use crate::theme;

const WIDTH: f32 = 280.0;
const MOST: f32 = 300.0;

type Pick = Rc<dyn Fn(Option<Phone>, &mut Window, &mut App)>;

struct List {
    devices: Vec<Offered>,
    now: Option<String>,
    pick: Pick,
    search: Entity<InputState>,
    /// By the arrow keys.
    at: usize,
    scroll: ScrollHandle,
}

pub(super) fn open(
    press: &Press,
    devices: Vec<Offered>,
    now: Option<String>,
    pick: impl Fn(Option<Phone>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
    let view = cx.new(|cx| {
        cx.subscribe_in(
            &search,
            window,
            |this: &mut List, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.at = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.pick_at(window, cx),
                _ => {}
            },
        )
        .detach();
        List {
            devices,
            now,
            pick: Rc::new(pick),
            search: search.clone(),
            at: 0,
            scroll: ScrollHandle::new(),
        }
    });
    Popups::panel_under(press, view.into(), window, cx);
    search.update(cx, |search, cx| search.focus(window, cx));
}

impl List {
    /// None is Off, which goes away while something is searched for.
    fn rows(&self, cx: &App) -> Vec<Option<Offered>> {
        let wanted = self.search.read(cx).value().trim().to_lowercase();
        let is_wanted = |it: &&Offered| it.phone.name.to_lowercase().contains(&wanted);
        let found = self.devices.iter().filter(is_wanted).cloned().map(Some);
        let off = wanted.is_empty().then_some(None);
        off.into_iter().chain(found).collect()
    }

    fn pick_at(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.rows(cx).into_iter().nth(self.at) {
            self.take(row.map(|it| it.phone), window, cx);
        }
    }

    fn take(&self, phone: Option<Phone>, window: &mut Window, cx: &mut Context<Self>) {
        let pick = self.pick.clone();
        window.defer(cx, move |window, cx| {
            Popups::close_panel_of(window, cx);
            pick(phone, window, cx);
        });
    }

    fn step(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.rows(cx).len().saturating_sub(1);
        self.at = match event.keystroke.key.as_str() {
            "down" => (self.at + 1).min(last),
            "up" => self.at.saturating_sub(1),
            _ => return,
        };
        self.scroll.scroll_to_item(self.at);
        cx.stop_propagation();
        cx.notify();
    }

    fn row(&self, index: usize, row: Option<Offered>, cx: &mut Context<Self>) -> AnyElement {
        let label = row.as_ref().map_or("Off".into(), Offered::label);
        let phone = row.map(|it| it.phone);
        let is_now = phone.as_ref().map(|phone| &phone.id) == self.now.as_ref();
        let mark = is_now.then(|| icon(Icon::Check, 14.0, theme::TEXT_2));
        div()
            .id(SharedString::from(format!("device {index}")))
            .role(Role::MenuItemRadio)
            .aria_label(label.clone())
            .aria_toggled(is_now.into())
            .flex_none()
            .h(px(theme::CONTROL))
            .px(px(8.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|style| style.bg(theme::HOVER))
            .when(self.at == index, |it| it.bg(theme::ACTIVE))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.take(phone.clone(), window, cx);
            }))
            .child(words(label, theme::BODY, theme::TEXT).truncate())
            .children(mark)
            .into_any_element()
    }
}

impl Render for List {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows(cx).into_iter().enumerate();
        let rows: Vec<_> = rows.map(|(index, row)| self.row(index, row, cx)).collect();
        let none = rows.is_empty().then(|| {
            words("No device has this name.", theme::SMALL, theme::TEXT_3)
                .px(px(8.0))
                .py(px(6.0))
        });
        let field = TextField::new("Search devices", &self.search).with_icon(Icon::Search);
        let list = div()
            .id("device-list")
            .max_h(px(MOST))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .children(rows)
            .children(none);
        div()
            .id("devices")
            .role(Role::Dialog)
            .aria_label("Devices")
            .w(px(WIDTH))
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .capture_key_down(cx.listener(Self::step))
            .child(field)
            .child(
                div()
                    .relative()
                    .child(list)
                    .child(Scrollbar::new("device-scrollbar", &self.scroll)),
            )
    }
}
