//! Windows put together as tabs. macOS keeps the group. GPUI hides the bar macOS has for it, so the
//! tabs are drawn here.

use std::rc::Rc;

use gpui::{
    AnyElement, AnyWindowHandle, App, Context, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    SystemWindowTab, SystemWindowTabController, Window, WindowId, div, px,
};

use crate::app::view_of;
use crate::assets::Icon;
use crate::desk::Models;
use crate::exports::short_words;
use crate::host::WindowHost;
use crate::parts::{Button, Tip, words};
use crate::theme;

/// Windows with this name can be tabs of each other.
pub const GROUP: &str = "uncut";
const HEIGHT: f32 = 30.0;

/// What the title bar of a window says, for its tab in the others.
#[derive(Clone, Default, PartialEq)]
struct Work {
    is_unsaved: bool,
    export: Option<SharedString>,
}

#[derive(Default)]
struct Works(Vec<(WindowId, Work)>);

impl Global for Works {}

pub struct WindowTabs {
    host: Rc<dyn WindowHost>,
}

/// The windows in the place of this one, from left to right. Empty when it is alone.
fn tabs(window: &Window) -> Vec<SystemWindowTab> {
    let tabs = window.tabbed_windows().unwrap_or_default();
    if tabs.len() > 1 { tabs } else { Vec::new() }
}

/// For a window that is no tab. GPUI turns the tabs of the whole app off when one opens, and
/// macOS takes its entries for them out of the menu.
pub fn keep_apart(window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id().as_u64();
    window.set_tabbing_identifier(Some(format!("alone-{id}")));
    cx.defer(super::menus::draw);
}

pub fn count(window: &Window) -> usize {
    tabs(window).len()
}

/// Shows the tab beside this one. False when there is none.
pub fn show_next(is_back: bool, window: &Window, cx: &mut App) -> bool {
    let tabs = tabs(window);
    let id = window.window_handle().window_id();
    let Some(now) = tabs.iter().position(|tab| tab.id == id) else {
        return false;
    };
    let step = if is_back { tabs.len() - 1 } else { 1 };
    show(tabs[(now + step) % tabs.len()].handle, cx);
    true
}

fn show(tab: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        tab.update(cx, |_, window, _| window.activate_window()).ok();
    });
}

/// As its red button does. The tab comes to the front when the user is asked first.
fn close(tab: AnyWindowHandle, host: Rc<dyn WindowHost>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let view = tab
            .update(cx, |_, window, _| view_of(window))
            .ok()
            .flatten();
        if let Some(view) = view {
            host.close(view);
        }
        tab.update(cx, |_, window, _| window.activate_window()).ok();
    })
    .detach();
}

impl WindowTabs {
    pub fn new(models: &Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.default_global::<Works>();
        cx.observe_global::<Works>(|_, cx| cx.notify()).detach();
        cx.observe_global::<SystemWindowTabController>(|_, cx| cx.notify())
            .detach();
        let id = window.window_handle().window_id();
        let (session, exports) = (models.session.clone(), models.exports.clone());
        let note = move |cx: &mut App| {
            let work = Work {
                is_unsaved: session.read(cx).trouble().is_some(),
                export: exports.read(cx).current(cx).map(short_words),
            };
            keep(id, work, cx);
        };
        let note = Rc::new(note);
        let again = note.clone();
        cx.observe(&models.session, move |_, _, cx| note(cx))
            .detach();
        cx.observe(&models.exports, move |_, _, cx| again(cx))
            .detach();
        cx.on_release(move |_, cx| {
            cx.global_mut::<Works>().0.retain(|(it, _)| *it != id);
        })
        .detach();
        Self {
            host: models.host.clone(),
        }
    }

    fn tab(&self, tab: &SystemWindowTab, is_shown: bool, cx: &App) -> AnyElement {
        let id = tab.id.as_u64();
        let handle = tab.handle;
        let works = &cx.global::<Works>().0;
        let work = works.iter().find(|(it, _)| *it == tab.id);
        let work = work.map(|(_, work)| work.clone()).unwrap_or_default();
        let state = match (work.is_unsaved, work.export) {
            (true, _) => Some((SharedString::from("Not saved"), theme::WARNING)),
            (false, Some(export)) => Some((format!("Export, {export}").into(), theme::TEXT_3)),
            (false, None) => None,
        };
        let name = match &state {
            Some((state, _)) => format!("{}, {state}", tab.title),
            None => tab.title.to_string(),
        };
        let group = SharedString::from(format!("window-tab-{id}"));
        let host = self.host.clone();
        let close = Button::icon(("close-tab", id as usize), Icon::Close, "Close")
            .named(format!("Close {}", tab.title))
            .height(20.0)
            .icon_size(11.0)
            .on_press(move |_, _, cx| close(handle, host.clone(), cx));
        let close = match is_shown {
            true => div().child(close),
            false => div()
                .invisible()
                .group_hover(group.clone(), |style| style.visible())
                .child(close),
        };
        let (ink, ground) = match is_shown {
            true => (theme::TEXT, theme::ACTIVE),
            false => (theme::TEXT_2, theme::PANEL),
        };
        let label = words(tab.title.clone(), theme::SMALL, ink)
            .font_weight(theme::MEDIUM)
            .truncate()
            .min_w_0();
        let state = state.map(|(state, ink)| words(state, theme::SMALL, ink).flex_none());
        div()
            .id(("window-tab", id as usize))
            .group(group)
            .role(Role::Tab)
            .aria_label(name)
            .aria_selected(is_shown)
            .tooltip(Tip::view(tab.title.clone(), SharedString::default(), None))
            .tooltip_show_delay(theme::TOOLTIP_AFTER)
            .tab_index(0)
            .focus_visible(crate::parts::ring)
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(6.0))
            .pl(px(4.0))
            .pr(px(28.0))
            .border_r_1()
            .border_color(theme::HAIRLINE)
            .bg(ground)
            .cursor_pointer()
            .hover(|style| style.bg(if is_shown { ground } else { theme::HOVER }))
            .on_click(move |_, _, cx| show(handle, cx))
            .child(close)
            .child(div().flex_1())
            .child(label)
            .children(state)
            .child(div().flex_1())
            .into_any_element()
    }
}

fn keep(id: WindowId, work: Work, cx: &mut App) {
    let known = cx.global::<Works>().0.iter().find(|(it, _)| *it == id);
    if known.map(|(_, work)| work) == Some(&work) {
        return;
    }
    let works = &mut cx.global_mut::<Works>().0;
    works.retain(|(it, _)| *it != id);
    works.push((id, work));
}

/// Nothing while the window is alone.
impl Render for WindowTabs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let own = window.window_handle().window_id();
        let tabs = tabs(window);
        let all: Vec<_> = tabs
            .iter()
            .map(|tab| self.tab(tab, tab.id == own, cx))
            .collect();
        let strip = div()
            .id("window-tabs")
            .role(Role::TabList)
            .aria_label("Open windows")
            .size_full()
            .flex()
            .border_t_1()
            .border_b_1()
            .border_color(theme::HAIRLINE)
            .children(all);
        let height = if tabs.is_empty() { 0.0 } else { HEIGHT };
        div()
            .flex_none()
            .w_full()
            .h(px(height))
            .children((!tabs.is_empty()).then_some(strip))
    }
}
