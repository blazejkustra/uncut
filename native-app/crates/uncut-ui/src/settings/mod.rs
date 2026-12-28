//! The Settings window. What it changes applies at once in every window.

mod add_plugin;
mod agent;
mod allow_plugin;
mod editing;
mod environments;
mod make_plugin;
mod plugins;
mod programs;
mod rows;
mod shortcuts;
mod without_window;

use std::rc::Rc;

use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, Focusable as _,
    Global, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _,
    Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, point, px, size,
};
use gpui_kit::component::input::{InputEvent, InputState};

pub use self::programs::{programs, rows_of};
use self::rows::Group;
pub use self::rows::Row;
use self::shortcuts::Keys;
use crate::app::{host_of_app, is_driven, view_of};
use crate::assets::Icon;
use crate::host::WindowHost;
use crate::parts::{
    Popups, Scrollbar, TextField, bottom_fade, give_up_hold, icon, nothing, popups, ring, words,
};
use crate::preferences::{on_preferences, preferences};
use crate::setup::machine;
use crate::shell::window_tabs::keep_apart;
use crate::shell::{catch_keys, drag_area, menus};
use crate::theme;
use crate::updates;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    General,
    Editing,
    Agent,
    Plugins,
    Shortcuts,
    Environments,
    Privacy,
    Labs,
}

impl Page {
    const ALL: [Self; 8] = [
        Self::General,
        Self::Editing,
        Self::Agent,
        Self::Plugins,
        Self::Shortcuts,
        Self::Environments,
        Self::Privacy,
        Self::Labs,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Editing => "Editing",
            Self::Agent => "Agent",
            Self::Plugins => "Plugins",
            Self::Shortcuts => "Shortcuts",
            Self::Environments => "Environments",
            Self::Privacy => "Privacy",
            Self::Labs => "Labs",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::General => Icon::General,
            Self::Editing => Icon::Media,
            Self::Agent => Icon::Chat,
            Self::Plugins => Icon::Plugins,
            Self::Shortcuts => Icon::Keyboard,
            Self::Environments => Icon::Machines,
            Self::Privacy => Icon::Privacy,
            Self::Labs => Icon::Labs,
        }
    }

    /// Environments shows once it is on in Labs, and as long as a machine is in use.
    fn shown(cx: &App) -> Vec<Self> {
        let is_away = machine(cx).read(cx).state().environments.in_use.is_some();
        let has_environments = preferences(cx).shows_environments || is_away;
        let is_shown = |page: &Self| *page != Self::Environments || has_environments;
        Self::ALL.into_iter().filter(is_shown).collect()
    }
}

const SIZE: (f32, f32) = (760.0, 560.0);
const LEAST: (f32, f32) = (640.0, 480.0);
const LIST: f32 = 184.0;
const COLUMN: f32 = 520.0;
const HEAD: f32 = 44.0;

struct Opened {
    window: AnyWindowHandle,
    settings: Entity<Settings>,
}

impl Global for Opened {}

/// Opens the window at a page, or brings it there. Its own keys may ask for that, so it waits
/// until the window is done with them.
pub fn open_settings(page: Page, cx: &mut App) {
    cx.defer(move |cx| show_window(page, "", cx));
}

/// Opens the window with the rows that have these words.
pub fn find_in_settings(words: &'static str, cx: &mut App) {
    cx.defer(move |cx| show_window(Page::Plugins, words, cx));
}

fn show_window(page: Page, sought: &'static str, cx: &mut App) {
    if let Some(Opened { window, settings }) = cx.try_global::<Opened>() {
        let (window, settings) = (*window, settings.clone());
        let shown = window.update(cx, |_, window, cx| {
            settings.update(cx, |settings, cx| {
                settings.show(page, window, cx);
                settings.seek(sought, window, cx);
            });
            if !is_driven(cx) {
                window.activate_window();
            }
        });
        if shown.is_ok() {
            return;
        }
    }
    let opened = gpui_kit::open_window(options(cx), cx, move |window, cx| {
        keep_apart(window, cx);
        let host = host_of_app(cx);
        let settings = cx.new(|cx| Settings::new(page, host.clone(), window, cx));
        settings.update(cx, |settings, cx| settings.seek(sought, window, cx));
        cx.set_global(Opened {
            window: window.window_handle(),
            settings: settings.clone(),
        });
        let view = view_of(window).expect("a window of macOS has a view");
        if is_driven(cx) {
            window.defer(cx, move |_, _| host.show_without_focus(view));
        }
        #[cfg(feature = "driver")]
        crate::driver::add_settings(&settings, view, window, cx);
        settings
    });
    cx.spawn(async move |_| {
        if let Err(error) = opened.await {
            eprintln!("The settings did not open: {error}");
        }
    })
    .detach();
}

fn options(cx: &App) -> WindowOptions {
    let wanted = size(px(SIZE.0), px(SIZE.1));
    let bounds = match is_driven(cx) {
        true => Bounds::new(point(px(0.0), px(40.0)), wanted),
        false => Bounds::centered(None, wanted, cx),
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(LEAST.0), px(LEAST.1))),
        titlebar: Some(TitlebarOptions {
            title: Some("Settings".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.0), px(15.0))),
        }),
        app_owns_titlebar_drag: true,
        focus: !is_driven(cx),
        show: !is_driven(cx),
        inactive_frame_interval: None,
        ..WindowOptions::default()
    }
}

pub struct Settings {
    page: Page,
    search: Entity<InputState>,
    scroll: ScrollHandle,
    popups: Entity<Popups>,
    keys: Keys,
    /// The key of a service being typed.
    service: Option<(&'static str, Entity<InputState>)>,
    /// The outside program whose setup shows.
    client: usize,
    shows_token: bool,
    /// The plugin that is on its way here. What it asks for opens when it is.
    wanted_plugin: Option<String>,
    /// The plugins from before one was added, whose id isn't known yet.
    known_plugins: Option<Vec<String>>,
    /// The Plugins page tells how to make one.
    shows_guide: bool,
    /// The machine that gets another name.
    renamed: Option<(String, Entity<InputState>)>,
    host: Rc<dyn WindowHost>,
    pub draws: u64,
}

impl Settings {
    fn new(
        page: Page,
        host: Rc<dyn WindowHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.scroll.set_offset(point(px(0.0), px(0.0)));
                cx.notify();
            }
        })
        .detach();
        on_preferences(cx, |this, cx| {
            if !Page::shown(cx).contains(&this.page) {
                this.page = Page::Labs;
            }
            cx.notify();
        });
        cx.observe(&updates::updates(cx), |_, _, cx| cx.notify())
            .detach();
        cx.observe_in(&machine(cx), window, |this, _, window, cx| {
            this.find_new_plugin(cx);
            this.ask_for_wanted(window, cx);
            cx.notify();
        })
        .detach();
        let popups = popups(window, cx);
        let home = popups.read(cx).home.clone();
        window.focus(&home, cx);
        catch_keys(window, cx, |this, _, cx| {
            let popups = this.popups.read(cx);
            popups.top(cx).unwrap_or_else(|| popups.home.clone())
        });
        Self {
            page,
            search,
            scroll: ScrollHandle::new(),
            popups,
            keys: Keys::default(),
            service: None,
            client: 0,
            shows_token: false,
            wanted_plugin: None,
            known_plugins: None,
            shows_guide: false,
            renamed: None,
            host,
            draws: 0,
        }
    }

    pub fn page(&self) -> Page {
        self.page
    }

    fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.look_at_environments(cx);
        self.keys = Keys::default();
        self.service = None;
        self.wanted_plugin = None;
        self.renamed = None;
        self.shows_guide = false;
        self.shows_token = false;
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        self.seek("", window, cx);
        cx.notify();
    }

    fn seek(&self, words: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.set_value(words, window, cx));
    }

    fn groups(&self, page: Page, cx: &Context<Self>) -> Vec<Group> {
        match page {
            Page::General => editing::general(cx),
            Page::Editing => editing::page(cx),
            Page::Agent => self.agent(cx),
            Page::Plugins if self.shows_guide => make_plugin::guide(cx),
            Page::Plugins => self.plugins(cx),
            Page::Shortcuts => self.shortcuts(cx),
            Page::Environments => self.environments(cx),
            Page::Privacy => editing::privacy(cx),
            Page::Labs => editing::labs(cx),
        }
    }

    fn wanted(&self, cx: &App) -> Vec<String> {
        let typed = self.search.read(cx).value().to_lowercase();
        typed.split_whitespace().map(str::to_string).collect()
    }

    /// The rows of every page with the typed words, under the names of their pages.
    fn found(&self, wanted: &[String], cx: &Context<Self>) -> Vec<AnyElement> {
        let mut found = Vec::new();
        for page in Page::shown(cx) {
            let groups = self.groups(page, cx).into_iter();
            let groups: Vec<Group> = groups.filter_map(|it| it.matching(wanted)).collect();
            if groups.is_empty() {
                continue;
            }
            let rows = groups.into_iter().flat_map(|it| it.rows).collect();
            found.push(Group::new(page.name(), rows).draw());
        }
        found
    }

    fn list(&self, is_searching: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let pages = Page::shown(cx);
        let (page, count) = (self.page, pages.len());
        let rows = pages.iter().map(|it| {
            let (to, is_chosen) = (*it, *it == page && !is_searching);
            let ink = if is_chosen {
                theme::TEXT
            } else {
                theme::TEXT_2
            };
            div()
                .id(to.name())
                .role(Role::Tab)
                .aria_label(to.name())
                .aria_selected(is_chosen)
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(theme::CONTROL))
                .px(px(8.0))
                .rounded(theme::RADIUS_CONTROL)
                .cursor_pointer()
                .hover(|style| style.bg(theme::HOVER))
                .bg(if is_chosen {
                    theme::ACTIVE
                } else {
                    theme::CLEAR
                })
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |this, _, window, cx| this.show(to, window, cx)))
                .child(icon(to.icon(), 16.0, ink))
                .child(words(to.name(), theme::BODY, ink))
        });
        let at = pages.iter().position(|it| *it == page).unwrap_or(0);
        let rows: Vec<_> = rows.collect();
        let move_to = cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            let next = match event.keystroke.key.as_str() {
                "up" => at.saturating_sub(1),
                "down" => (at + 1).min(count - 1),
                _ => return,
            };
            cx.stop_propagation();
            let to = Page::shown(cx)[next];
            this.show(to, window, cx);
        });
        div()
            .id("pages")
            .role(Role::TabList)
            .aria_label("Pages")
            .tab_index(0)
            .rounded(theme::RADIUS_CONTROL)
            .focus_visible(ring)
            .on_key_down(move_to)
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(rows)
    }

    fn side(&self, is_searching: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let search = TextField::new("Search settings", &self.search).with_icon(Icon::Search);
        div()
            .flex_none()
            .w(px(LIST))
            .h_full()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::HAIRLINE)
            .flex()
            .flex_col()
            .child(drag_area().flex_none().h(px(HEAD)))
            .child(
                div()
                    .px(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(search)
                    .child(self.list(is_searching, cx)),
            )
    }

    fn content(&self, cx: &Context<Self>) -> (SharedString, Vec<AnyElement>) {
        let wanted = self.wanted(cx);
        if wanted.is_empty() {
            let groups = self.groups(self.page, cx).into_iter();
            return (self.page.name().into(), groups.map(Group::draw).collect());
        }
        let found = self.found(&wanted, cx);
        let found = match found.is_empty() {
            true => vec![
                nothing("No setting is called that", "Try another word.")
                    .h(px(240.0))
                    .into_any_element(),
            ],
            false => found,
        };
        ("Search".into(), found)
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key != "escape" || self.popups.read(cx).is_open() {
            return;
        }
        cx.stop_propagation();
        let has_words = !self.search.read(cx).value().is_empty();
        if give_up_hold(window, cx) {
            return;
        }
        if self.service.take().is_some() {
            let home = self.popups.read(cx).home.clone();
            window.focus(&home, cx);
            cx.notify();
        } else if has_words {
            self.search
                .update(cx, |search, cx| search.set_value("", window, cx));
        } else {
            window.remove_window();
        }
    }
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws += 1;
        let is_searching = !self.wanted(cx).is_empty();
        let (title, content) = self.content(cx);
        let column = div()
            .id("page")
            .role(Role::Group)
            .aria_label(title.clone())
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(px(22.0))
            .children(content);
        let head = drag_area()
            .flex_none()
            .h(px(HEAD))
            .px(px(28.0))
            .flex()
            .items_end()
            .pb(px(2.0))
            .child(words(title, theme::TITLE, theme::TEXT).font_weight(theme::SEMIBOLD));
        let body = div()
            .id("page-body")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(28.0))
            .pt(px(16.0))
            .pb(px(28.0))
            .child(column);
        let page = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(head)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .child(bottom_fade(&self.scroll, theme::SHEET))
                    .child(Scrollbar::new("settings-scrollbar", &self.scroll)),
            );
        let home = self.popups.read(cx).home.clone();
        div()
            .id("settings")
            .key_context("Uncut Settings")
            .track_focus(&home)
            .size_full()
            .relative()
            .flex()
            .bg(theme::SHEET)
            .text_color(theme::TEXT)
            .font_family(theme::FONT)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.stop_listening(cx)),
            )
            .on_action(|_: &menus::CloseProject, window, _| window.remove_window())
            .on_action(|_: &menus::Minimise, window, _| window.minimize_window())
            .on_action(cx.listener(|this, _: &menus::Find, window, cx| {
                let field = this.search.read(cx).focus_handle(cx);
                window.focus(&field, cx);
            }))
            .child(self.side(is_searching, cx))
            .child(page)
            .child(self.popups.clone())
    }
}
