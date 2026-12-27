//! A window: the welcome screen, or an open project with its panels.

mod beginning;
mod brand;
mod chat;
mod divider;
mod effects;
mod export;
mod first_start;
mod generate;
mod help;
mod inspector;
mod key_form;
mod library;
mod link;
mod media_analysis;
mod media_copies;
pub mod menus;
mod new_project;
pub mod record;
mod sounds;
mod start;
mod title_bar;
mod titles;
mod transcript;
mod viewer;
mod welcome;

use std::any::Any;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext as _, Context, Div, DragMoveEvent, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, MouseDownEvent,
    MouseMoveEvent, ParentElement as _, PlatformInput, Render, Role, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

use uncut_protocol::Import;

#[cfg(feature = "driver")]
use self::chat::Composer;
use self::chat::{Chat, PlanPage};
pub use self::chat::{item_chip, moment_chip, words_chip};
use self::divider::Dividers;
pub use self::export::{open as export, open_marked as export_marked};
pub use self::generate::draft_of;
use self::inspector::Inspector;
use self::library::Library;
pub use self::library::add_to_timeline;
pub use self::link::open as import_from_link;
use self::title_bar::TitleBar;
pub use self::title_bar::drag_area;
use self::viewer::Viewer;
use self::welcome::Welcome;
use crate::agent::Talk;
use crate::analyses::Analyses;
use crate::app::is_driven;
use crate::commands::{act, from_menu_bar, run};
use crate::copies::Copies;
use crate::desk::{Desk, Models, Section, keep_panels};
use crate::elements::Elements;
use crate::exports::Exports;
use crate::finder::{Finder, Links};
use crate::host::{Outside, WindowView};
use crate::imports::Imports;
use crate::keymap::{Command, command_of, key_of};
use crate::kits::Kits;
use crate::layout::{Arrangement, Panel, TITLE_BAR};
use crate::loudness::Loudness;
use crate::menus::{Act, Ask, copy_text_or_clips};
use crate::parts::{
    Look as _, Popups, filling, give_up_hold, go_home, kept, popups, shadow, words,
};
use crate::pictures::Pictures;
use crate::preferences::on_preferences;
use crate::seen::SeenThings;
use crate::session::{Drafted, Edited, Session, Switched};
use crate::setup::machine;
use crate::slip::Slip;
use crate::sounds::{Listening, Sounds};
use crate::stage::Stage;
use crate::stills::Stills;
use crate::theme;
use crate::timeline::lanes::{import_files, names_of};
use crate::timeline::panel::TimelinePanel;
use crate::timeline::strip::Strip;
use crate::tool_keys::tool_of;
use crate::transport::{Jumped, Transport};
use crate::words::Words;

/// The smallest window for the welcome screen and for an open project.
pub const WELCOME_LEAST: (f64, f64) = (760.0, 560.0);
const FIELD_SHOWS_WITHIN: Duration = Duration::from_millis(150);
const EDITOR_LEAST: (f64, f64) = (960.0, 600.0);

pub struct Shell {
    pub models: Models,
    view: WindowView,
    title: Entity<TitleBar>,
    library: Entity<Library>,
    viewer: Entity<Viewer>,
    inspector: Entity<Inspector>,
    chat: Entity<Chat>,
    timeline: Entity<TimelinePanel>,
    strip: Entity<Strip>,
    welcome: Entity<Welcome>,
    plan: Entity<PlanPage>,
    dividers: Entity<Dividers>,
    regions: Regions,
    /// The view a new project started in.
    arranged: Option<start::Arranged>,
    has_files_over: bool,
    pub draws: u64,
    /// Since 1970, for the launch time.
    #[cfg(feature = "driver")]
    pub first_drawn_ms: Option<f64>,
    _kept: Box<dyn Any>,
}

/// Where ⌃Tab goes.
struct Regions {
    library: FocusHandle,
    viewer: FocusHandle,
    inspector: FocusHandle,
    chat: FocusHandle,
    timeline: FocusHandle,
}

impl Shell {
    pub fn new(
        outside: Outside,
        view: WindowView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Outside {
            client,
            modules,
            agents,
            artwork,
            host,
            ear,
            studio,
            player,
            kept,
        } = outside;
        let line = host.open_playhead(view, theme::PLAYHEAD_LINE).ok();
        let session = cx.new(|cx| Session::new(client, window, cx));
        let transport = cx.new(|cx| Transport::new(player, line, window, cx));
        let analyses = cx.new(|cx| Analyses::new(&session, window, cx));
        let stage = cx.new(Stage::new);
        let elements = {
            let (artwork, session, stage) = (artwork.clone(), session.clone(), stage.clone());
            cx.new(|cx| Elements::new(artwork, session, stage, cx))
        };
        let stills = cx.new(|_| Stills::new(artwork.clone()));
        let pictures = cx.new(|_| Pictures::new(artwork));
        let slip = {
            let (session, stills, pictures) = (session.clone(), stills.clone(), pictures.clone());
            cx.new(|cx| Slip::new(session, stills, pictures, window, cx))
        };
        let models = Models {
            words: cx.new(|cx| Words::new(&session, &analyses, &transport, cx)),
            exports: cx.new(|cx| Exports::new(&session, window, cx)),
            copies: cx.new(|cx| Copies::new(&session, window, cx)),
            imports: cx.new(|cx| Imports::new(&session, window, cx)),
            loudness: cx.new(|cx| Loudness::new(&session, &analyses, &transport, cx)),
            finder: cx.new(|cx| Finder::new(&session, cx)),
            links: cx.new(|cx| Links::new(&session, window, cx)),
            seen: cx.new(|cx| SeenThings::new(&session, window, cx)),
            kits: cx.new(|cx| Kits::new(&session, window, cx)),
            analyses,
            sounds: cx.new(|cx| Sounds::new(&session, &transport, cx)),
            listening: cx.new(|cx| Listening::new(ear, transport.clone(), cx)),
            session,
            stage,
            elements,
            transport,
            pictures,
            stills,
            slip,
            desk: cx.new(Desk::new),
            popups: popups(window, cx),
            host,
            studio,
            modules,
            talk: cx.new(|cx| Talk::new(agents, window, cx)),
        };
        let toasts = models.popups.read(cx).toasts.clone();
        Self::connect(&models, window, cx);
        cx.defer_in(window, |this, window, cx| this.name_window(window, cx));
        let welcome = cx.new(|cx| Welcome::new(models.clone(), toasts.clone(), window, cx));
        welcome.update(cx, |welcome, cx| welcome.take_focus(window, cx));
        Self {
            view,
            title: cx.new(|cx| TitleBar::new(models.clone(), cx)),
            library: cx.new(|cx| Library::new(models.clone(), window, cx)),
            viewer: cx.new(|cx| Viewer::new(models.clone(), toasts, window, cx)),
            inspector: cx.new(|cx| Inspector::new(models.clone(), cx)),
            chat: cx.new(|cx| Chat::new(models.clone(), window, cx)),
            timeline: cx.new(|cx| TimelinePanel::new(models.clone(), window, cx)),
            strip: cx.new(|cx| Strip::new(models.clone(), cx)),
            welcome,
            plan: cx.new(|cx| PlanPage::new(models.clone(), cx)),
            dividers: cx.new(|cx| Dividers::new(models.clone(), cx)),
            regions: Regions {
                library: cx.focus_handle(),
                viewer: cx.focus_handle(),
                inspector: cx.focus_handle(),
                chat: cx.focus_handle(),
                timeline: cx.focus_handle(),
            },
            models,
            arranged: None,
            has_files_over: false,
            draws: 0,
            #[cfg(feature = "driver")]
            first_drawn_ms: None,
            _kept: kept,
        }
    }

    /// Keeps the player, the timeline's scroll and the pictures with the open project.
    fn connect(models: &Models, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_in(&models.desk, window, |this, desk, window, cx| {
            cx.notify();
            this.show_in_menu_bar(window, cx);
            cx.defer(move |cx| keep_panels(&desk, cx));
        })
        .detach();
        cx.subscribe_in(&models.desk, window, |this, _, ask: &Ask, window, cx| {
            if *ask == Ask::WriteMessage {
                this.write_message(window, cx);
            }
        })
        .detach();
        cx.observe_in(&machine(cx), window, |this, _, window, cx| {
            first_start::offer(&this.models, window, cx);
        })
        .detach();
        cx.defer_in(window, |this, window, cx| {
            first_start::offer(&this.models, window, cx);
        });
        cx.on_focus_lost(window, |_, window, cx| {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(FIELD_SHOWS_WITHIN).await;
                this.update_in(cx, Self::take_lost_focus).ok();
            })
            .detach();
        })
        .detach();
        on_preferences(cx, |_, cx| menus::show_preferences(cx));
        let id = window.window_handle().window_id();
        cx.on_release(move |_, cx| menus::show_window(id, None, cx))
            .detach();
        cx.observe(&models.stage, |this, stage, cx| {
            let follow = stage.read(cx).linking;
            this.models
                .session
                .update(cx, |session, _| session.set_overlays_follow(follow));
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, cx| {
            let desk = this.models.desk.clone();
            desk.update(cx, |desk, cx| desk.resized(window, cx));
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.show_in_menu_bar(window, cx);
            } else {
                this.models.stage.update(cx, Stage::forget_keys);
            }
        })
        .detach();
        cx.subscribe_in(
            &models.session,
            window,
            |this, _, _: &Switched, window, cx| {
                this.switch(window, cx);
            },
        )
        .detach();
        cx.subscribe(&models.session, |this, _, _: &Edited, cx| {
            let end = this.show_timeline(cx);
            this.models
                .stage
                .update(cx, |stage, cx| stage.set_end(end, cx));
        })
        .detach();
        cx.subscribe(&models.session, |this, _, _: &Drafted, cx| {
            this.show_timeline(cx);
        })
        .detach();
        Self::connect_kits(models, window, cx);
        cx.subscribe(&models.transport, |this, transport, _: &Jumped, cx| {
            let frame = transport.read(cx).frame();
            this.models
                .stage
                .update(cx, |stage, cx| stage.reveal(frame, cx));
        })
        .detach();
        cx.observe(&models.transport, |this, transport, cx| {
            let transport = transport.read(cx);
            if transport.is_playing() {
                let frame = transport.frame();
                this.models
                    .stage
                    .update(cx, |stage, cx| stage.follow(frame, cx));
            }
        })
        .detach();
    }

    fn show_timeline(&self, cx: &mut Context<Self>) -> f64 {
        let session = self.models.session.read(cx);
        let timeline = session.timeline();
        let end = timeline
            .as_ref()
            .map_or(0.0, |timeline| timeline.layout().duration);
        self.models
            .transport
            .update(cx, |transport, cx| transport.show(timeline, end, cx));
        end
    }

    fn switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.show_timeline(cx);
        let open = self.models.session.read(cx).open();
        let project = open.map(|open| open.snapshot.dir.clone());
        self.models
            .stage
            .update(cx, |stage, cx| stage.switch(project, end, cx));
        self.models.elements.update(cx, Elements::switch);
        self.models.pictures.update(cx, Pictures::switch);
        self.models
            .desk
            .update(cx, |desk, cx| desk.show_full(false, window, cx));
        self.name_window(window, cx);
        let is_open = self.is_open(cx);
        let least = if is_open { EDITOR_LEAST } else { WELCOME_LEAST };
        let (host, view) = (self.models.host.clone(), self.view);
        window.defer(cx, move |_, _| host.set_least_size(view, least));
        if is_open {
            go_home(window, cx);
        } else {
            self.welcome.update(cx, |welcome, cx| {
                welcome.refresh(window, cx);
                welcome.take_focus(window, cx);
            });
            first_start::offer(&self.models, window, cx);
        }
        cx.notify();
    }

    #[cfg(feature = "driver")]
    pub fn lanes(&self, cx: &gpui::App) -> Entity<crate::timeline::lanes::Lanes> {
        self.timeline.read(cx).lanes.clone()
    }

    #[cfg(feature = "driver")]
    pub fn mixer(&self, cx: &gpui::App) -> Entity<crate::mixer::Mixer> {
        self.timeline.read(cx).mixer.clone()
    }

    #[cfg(feature = "driver")]
    pub fn library(&self) -> &Entity<Library> {
        &self.library
    }

    #[cfg(feature = "driver")]
    pub fn chat(&self) -> Entity<Chat> {
        self.chat.clone()
    }

    #[cfg(feature = "driver")]
    pub fn viewer_corner(&self, cx: &gpui::App) -> Option<(f64, f64)> {
        self.viewer.read(cx).corner()
    }

    #[cfg(feature = "driver")]
    pub fn notes(&self, cx: &gpui::App) -> Vec<String> {
        self.viewer.read(cx).notes(cx)
    }

    #[cfg(feature = "driver")]
    pub fn on_picture(&self, cx: &mut gpui::App) -> serde_json::Value {
        self.viewer.update(cx, |viewer, cx| viewer.on_picture(cx))
    }

    pub fn is_open(&self, cx: &gpui::App) -> bool {
        self.models.session.read(cx).open().is_some()
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let is_covered = self.models.popups.read(cx).is_open();
        if !self.is_open(cx) || is_covered || is_typing(window) {
            self.keep_from_menu_bar(stroke, window, cx);
            return;
        }
        if stroke.key == "tab" && stroke.modifiers.control {
            cx.stop_propagation();
            self.next_region(stroke.modifiers.shift, window, cx);
            return;
        }
        if stroke.key == "menu" || (stroke.key == "f10" && stroke.modifiers.shift) {
            cx.stop_propagation();
            let lanes = self.timeline.read(cx).lanes.clone();
            lanes.update(cx, |lanes, cx| lanes.open_selection_menu(window, cx));
            return;
        }
        if self.answers_agent(stroke, cx) {
            cx.stop_propagation();
            return;
        }
        let presses_control = matches!(stroke.key.as_str(), "space" | "enter");
        if presses_control && !self.is_between_controls(window, cx) {
            return;
        }
        if self.models.slip.read(cx).is_open() {
            cx.stop_propagation();
            let slip = self.models.slip.clone();
            slip.update(cx, |slip, cx| slip.key(stroke, event.is_held, window, cx));
            return;
        }
        let key = key_of(stroke, self.models.host.key_code(), window);
        let Some(command) = command_of(&key, cx) else {
            return;
        };
        cx.stop_propagation();
        if event.is_held && !repeats(command) {
            return;
        }
        if command == Command::Deselect && self.leave(window, cx) {
            return;
        }
        match tool_of(command) {
            Some(tool) => self
                .models
                .stage
                .update(cx, |stage, cx| stage.press_tool_key(tool, &stroke.key, cx)),
            None => run(command, &self.models, window, cx),
        }
    }

    /// macOS gives a key that nobody takes to the menu bar. The commands wait until the typing is
    /// over.
    fn keep_from_menu_bar(&self, stroke: &Keystroke, window: &Window, cx: &mut Context<Self>) {
        let key = key_of(stroke, self.models.host.key_code(), window);
        if stroke.modifiers.platform && command_of(&key, cx).is_some() {
            cx.stop_propagation();
        }
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke.key;
        self.models
            .stage
            .update(cx, |stage, cx| stage.release_key(key, cx));
        if matches!(key.as_str(), "left" | "right") {
            self.models.slip.update(cx, |slip, _| slip.end());
        }
    }

    /// The keys of a request that waits in the chat.
    fn answers_agent(&self, stroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let held = &stroke.modifiers;
        let chat = self.chat.clone();
        match stroke.key.as_str() {
            "enter" if held.platform => chat.update(cx, |chat, cx| chat.reply(true, cx)),
            "backspace" if held.platform => chat.update(cx, |chat, cx| chat.reply(false, cx)),
            key if !held.modified() => match key.parse::<usize>() {
                Ok(number @ 1..=9) => chat.update(cx, |chat, cx| chat.choose(number - 1, cx)),
                _ => false,
            },
            _ => false,
        }
    }

    #[cfg(feature = "driver")]
    pub fn composer(&self, cx: &gpui::App) -> Entity<Composer> {
        self.chat.read(cx).composer.clone()
    }

    /// The message field gets the keyboard, in a chat that shows.
    fn write_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_shown = self.models.desk.read(cx).goal(window).chat > 0.0;
        if !is_shown {
            act(Act::Chat, &self.models, window, cx);
        }
        let composer = self.chat.read(cx).composer.clone();
        composer.update(cx, |composer, cx| composer.focus(window, cx));
    }

    /// A focused control can go away. A field that is about to show keeps the keyboard.
    fn take_lost_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.focused(cx);
        let is_lost = focused.is_none_or(|focus| !focus.is_rendered(window));
        if is_lost && !self.models.popups.read(cx).is_open() {
            go_home(window, cx);
        }
    }

    fn name_window(&self, window: &mut Window, cx: &mut Context<Self>) {
        let name = match self.is_open(cx) {
            true => self.models.session.read(cx).name(),
            false => "Uncut".into(),
        };
        window.set_window_title(&name);
        menus::show_window(window.window_handle().window_id(), Some(name), cx);
        self.show_in_menu_bar(window, cx);
    }

    /// What the menu bar says about this window while it is in front.
    fn show_in_menu_bar(&self, window: &Window, cx: &mut Context<Self>) {
        let is_in_front = match is_driven(cx) {
            true => menus::is_newest(window, cx),
            false => window.is_window_active(),
        };
        if !is_in_front {
            return;
        }
        let desk = self.models.desk.read(cx);
        let bar = menus::Bar {
            is_open: self.is_open(cx),
            view: desk.view(),
            library: desk.is_open(Panel::Library, window),
            inspector: desk.is_open(Panel::Inspector, window),
            chat: desk.is_open(Panel::Chat, window),
            timeline: desk.shape().timeline,
        };
        menus::show_front(bar, window, cx);
    }

    /// What Esc does before it deselects.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if give_up_hold(window, cx) {
            return true;
        }
        if self.models.desk.read(cx).is_full() {
            let desk = self.models.desk.clone();
            desk.update(cx, |desk, cx| desk.show_full(false, window, cx));
            return true;
        }
        if self.models.desk.read(cx).shows_plan {
            let desk = self.models.desk.clone();
            desk.update(cx, |desk, cx| desk.show_plan(false, cx));
            return true;
        }
        let lanes = self.timeline.read(cx).lanes.clone();
        let was_carrying = cx.stop_active_drag(window);
        if lanes.update(cx, |lanes, cx| lanes.cancel(cx)) || was_carrying {
            return true;
        }
        let is_home = self.models.popups.read(cx).home.is_focused(window);
        go_home(window, cx);
        let sizes = self
            .models
            .desk
            .update(cx, |desk, _| desk.sizes_now(window));
        if sizes.drawer {
            self.close_drawer(window, cx);
            return true;
        }
        !is_home
    }

    fn arrangement(&self, window: &mut Window, cx: &mut Context<Self>) -> Arrangement {
        self.models
            .desk
            .update(cx, |desk, _| desk.arrangement(window))
    }

    fn close_drawer(&self, window: &mut Window, cx: &mut Context<Self>) {
        let still = self.models.is_still(cx);
        self.models.desk.update(cx, |desk, cx| {
            if desk.is_open(Panel::Library, window) {
                desk.toggle(Panel::Library, still, window, cx);
            }
        });
    }

    fn is_between_controls(&self, window: &Window, cx: &gpui::App) -> bool {
        let regions = self.open_regions(window, cx);
        window.focused(cx).is_none()
            || self.models.popups.read(cx).home.is_focused(window)
            || self
                .timeline
                .read(cx)
                .lanes
                .read(cx)
                .focus
                .is_focused(window)
            || regions.iter().any(|region| region.is_focused(window))
    }

    fn open_regions(&self, window: &Window, cx: &gpui::App) -> Vec<FocusHandle> {
        let desk = self.models.desk.read(cx);
        let size = desk.goal(window);
        let regions = &self.regions;
        let all = [
            (size.library > 0.0, &regions.library),
            (true, &regions.viewer),
            (size.inspector > 0.0, &regions.inspector),
            (size.chat > 0.0, &regions.chat),
            (size.timeline > 0.0, &regions.timeline),
        ];
        let open = all.into_iter().filter(|(is_open, _)| *is_open);
        open.map(|(_, region)| region.clone()).collect()
    }

    fn next_region(&self, is_back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let regions = self.open_regions(window, cx);
        let count = regions.len();
        let now = regions
            .iter()
            .position(|region| region.contains_focused(window, cx));
        let next = match (now, is_back) {
            (None, false) => 0,
            (None, true) => count - 1,
            (Some(now), false) => (now + 1) % count,
            (Some(now), true) => (now + count - 1) % count,
        };
        window.focus(&regions[next], cx);
        cx.notify();
    }

    /// GPUI calls back once what is drawn now is on its way to the screen.
    #[cfg(feature = "driver")]
    fn note_first_draw(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.first_drawn_ms.is_some() {
            return;
        }
        cx.on_next_frame(window, |shell, _, _| {
            let now = std::time::SystemTime::now();
            let since = now
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            shell
                .first_drawn_ms
                .get_or_insert(since.as_secs_f64() * 1000.0);
        });
    }

    fn region(
        &self,
        id: &'static str,
        name: &'static str,
        focus: &FocusHandle,
        window: &Window,
    ) -> Stateful<Div> {
        let shows_ring = focus.is_focused(window) && window.last_input_was_keyboard();
        let ring = div()
            .absolute()
            .inset_0()
            .border_2()
            .border_color(theme::ACCENT);
        div()
            .id(id)
            .role(Role::Region)
            .aria_label(name)
            .track_focus(focus)
            .relative()
            .flex_none()
            .overflow_hidden()
            .children(shows_ring.then(|| gpui::deferred(ring)))
    }

    /// The panels beside the viewer keep their full width while they slide.
    fn columns(
        &mut self,
        size: &Arrangement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let shape = *self.models.desk.read(cx).shape();
        self.library
            .update(cx, |library, cx| library.set_width(shape.library_width, cx));
        let is_read =
            size.library > 0.0 && self.models.desk.read(cx).section == Section::Transcript;
        self.models
            .words
            .update(cx, |words, cx| words.show(is_read, cx));
        self.viewer.update(cx, |viewer, cx| {
            viewer.set_transport_height(size.transport, cx)
        });
        let mut columns = Vec::new();
        if size.library > 0.0 && !size.drawer {
            let library = div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(px(shape.library_width))
                .child(kept(&self.library, filling(), window));
            let region = self.region("library-panel", "Library", &self.regions.library, window);
            columns.push(
                region
                    .h_full()
                    .w(px(size.library))
                    .child(library)
                    .into_any_element(),
            );
        }
        let plan = self.models.desk.read(cx).shows_plan.then(|| {
            let page = div().absolute().inset_0().child(self.plan.clone());
            gpui::deferred(page)
        });
        let viewer = self
            .region("viewer-panel", "Viewer", &self.regions.viewer, window)
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.viewer.clone())
            .children(plan);
        columns.push(viewer.into_any_element());
        if size.inspector > 0.0 {
            let region = self.region(
                "inspector-panel",
                "Inspector",
                &self.regions.inspector,
                window,
            );
            columns.push(
                region
                    .h_full()
                    .w(px(size.inspector))
                    .child(kept(&self.inspector, filling(), window))
                    .into_any_element(),
            );
        }
        if size.chat > 0.0 && !size.is_chat {
            columns.push(self.chat_panel(size, window));
        }
        columns
    }

    fn chat_panel(&self, size: &Arrangement, window: &Window) -> AnyElement {
        self.region("chat-panel", "Chat", &self.regions.chat, window)
            .h_full()
            .w(px(size.chat))
            .child(kept(&self.chat, filling(), window))
            .into_any_element()
    }

    fn drawer(&self, size: &Arrangement, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let region = self.region("library-panel", "Library", &self.regions.library, window);
        let drawer = region
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(px(size.library))
            .occlude()
            .shadow(vec![shadow(0.0, 32.0, 0.5)])
            .child(kept(&self.library, filling(), window))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                let is_covered = this.models.popups.read(cx).is_open();
                if event.position.y > px(TITLE_BAR) && !is_covered {
                    this.close_drawer(window, cx);
                }
            }));
        drawer.into_any_element()
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if let Some(start) = self.start(window, cx) {
            self.models
                .transport
                .update(cx, |transport, _| transport.place_playhead(None));
            return div().flex_1().min_h_0().child(start);
        }
        let size = self.arrangement(window, cx);
        if size.timeline <= 0.0 {
            self.models
                .transport
                .update(cx, |transport, _| transport.place_playhead(None));
        }
        let columns = self.columns(&size, window, cx);
        let top = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .children(columns)
            .children(size.drawer.then(|| self.drawer(&size, window, cx)));
        let region = self.region("timeline-panel", "Timeline", &self.regions.timeline, window);
        let timeline = region.w_full().h(px(size.timeline));
        let timeline = match size.is_chat {
            true => timeline.child(kept(&self.strip, filling(), window)),
            false => timeline
                .border_t_1()
                .border_color(theme::HAIRLINE)
                .child(self.timeline.clone()),
        };
        let stacked = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(top)
            .children((size.timeline > 0.0).then_some(timeline));
        let chat = (size.is_chat && size.chat > 0.0).then(|| self.chat_panel(&size, window));
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .child(stacked)
            .children(chat)
            .child(self.dividers.clone())
    }

    fn full_screen(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        self.models
            .transport
            .update(cx, |transport, _| transport.place_playhead(None));
        self.region("viewer-panel", "Viewer", &self.regions.viewer, window)
            .size_full()
            .child(self.viewer.clone())
            .into_any_element()
    }

    fn project(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.models.desk.read(cx).is_full() {
            return self.full_screen(window, cx);
        }
        let title = div().relative().flex_none().h(px(TITLE_BAR)).child(kept(
            &self.title,
            filling(),
            window,
        ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(title)
            .child(self.body(window, cx))
            .into_any_element()
    }

    fn with_edit_actions(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        if !self.is_open(cx) {
            return root;
        }
        root.on_action(cx.listener(|this, _: &Undo, window, cx| {
            if this.models.slip.read(cx).is_open() {
                this.models.slip.update(cx, Slip::undo);
                return;
            }
            let session = this.models.session.clone();
            session.update(cx, |session, cx| session.undo(window, cx));
        }))
        .on_action(cx.listener(|this, _: &Redo, window, cx| {
            if this.models.slip.read(cx).is_open() {
                this.models.slip.update(cx, Slip::redo);
                return;
            }
            let session = this.models.session.clone();
            session.update(cx, |session, cx| session.redo(window, cx));
        }))
        .on_action(cx.listener(|this, _: &Cut, window, cx| {
            act(Act::Cut, &this.models, window, cx);
        }))
        .on_action(cx.listener(|this, _: &Copy, window, cx| {
            copy_text_or_clips(&this.models, window, cx);
        }))
        .on_action(cx.listener(|this, _: &Paste, window, cx| {
            act(Act::Paste, &this.models, window, cx);
        }))
        .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
            act(Act::SelectAll, &this.models, window, cx);
        }))
    }
}

/// Files dropped on the element are imported.
fn takes_files<E: gpui::InteractiveElement>(element: E, models: &Models) -> E {
    let models = models.clone();
    element.on_drop(move |paths: &ExternalPaths, window, cx| {
        let import = Import {
            paths: names_of(paths),
            drop: None,
        };
        import_files(&models, import, window, cx);
    })
}

/// After a key GPUI takes nothing for hovered until the mouse moves, and files from another app
/// don't count as that: nobody would take them.
fn hover_again(moved: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Shell>) {
    if window.last_input_was_keyboard() {
        let moved = PlatformInput::MouseMove(moved.clone());
        window.defer(cx, move |window, cx| {
            window.dispatch_event(moved, cx);
        });
    }
}

/// Shows while files are held over the window.
fn drop_hint(is_open: bool) -> impl IntoElement {
    let (what, more) = match is_open {
        true => (
            "Drop to add to the project",
            "On the timeline it also goes where you let go",
        ),
        false => (
            "Drop to start with this footage",
            "Then say what to make of it, or leave that for later",
        ),
    };
    let plate = div()
        .popover()
        .rounded(theme::RADIUS_BLOCK)
        .px(px(16.0))
        .py(px(10.0))
        .child(words(what, theme::BODY, theme::TEXT))
        .child(words(more, theme::SMALL, theme::TEXT_2));
    div()
        .absolute()
        .inset_0()
        .border_2()
        .border_color(theme::ACCENT)
        .flex()
        .justify_center()
        .pt(px(64.0))
        .child(div().child(plate))
}

/// These go on while their key is held.
fn repeats(command: Command) -> bool {
    use Command::{
        FrameBack, FrameForward, NextEdit, PreviousEdit, SecondBack, SecondForward, ZoomIn, ZoomOut,
    };
    matches!(
        command,
        FrameBack
            | FrameForward
            | SecondBack
            | SecondForward
            | PreviousEdit
            | NextEdit
            | ZoomIn
            | ZoomOut
    )
}

fn is_typing(window: &Window) -> bool {
    let contexts = window.context_stack();
    contexts.iter().any(|context| context.contains("Input"))
}

fn about(window: &mut Window, cx: &mut gpui::App) {
    let view = cx.new(|_| About);
    Popups::open_sheet(view.into(), window, cx);
}

struct About;

impl Render for About {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
        let text = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(words(version, theme::BODY, theme::TEXT_2))
            .child(words(
                "Set in Inter, under the SIL Open Font License.",
                theme::SMALL,
                theme::TEXT_3,
            ));
        let done = crate::parts::Button::secondary("done", "Done")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        crate::parts::sheet("Uncut", 320.0, text, vec![done.into_any_element()])
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws += 1;
        #[cfg(feature = "driver")]
        self.note_first_draw(window, cx);
        self.has_files_over &= cx.has_active_drag();
        let is_open = self.is_open(cx);
        let content = match is_open {
            true => self.project(window, cx),
            false => {
                self.models
                    .transport
                    .update(cx, |transport, _| transport.place_playhead(None));
                self.welcome.clone().into_any_element()
            }
        };
        let home = self.models.popups.read(cx).home.clone();
        let root = div()
            .id("uncut")
            .key_context(menus::CONTEXT)
            .track_focus(&home)
            .size_full()
            .relative()
            .bg(theme::STAGE)
            .text_color(theme::TEXT)
            .font_family(theme::FONT)
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(Self::key_up))
            .on_action(cx.listener(|_, _: &menus::About, window, cx| about(window, cx)))
            .on_action(cx.listener(|this, _: &menus::SetUp, window, cx| {
                first_start::open(&this.models, window, cx);
            }))
            .on_action(cx.listener(|this, _: &menus::NewProject, window, cx| {
                let welcome = this.welcome.clone();
                welcome.update(cx, |welcome, cx| welcome.new_project(window, cx));
            }))
            .on_action(cx.listener(|this, _: &menus::OpenProject, window, cx| {
                welcome::choose_project(&this.models, window, cx);
            }))
            .on_action(cx.listener(|this, open: &menus::OpenRecent, window, cx| {
                let (session, dir) = (this.models.session.clone(), open.dir.clone());
                session.update(cx, |session, cx| session.open_at(dir, window, cx));
            }))
            .on_action(cx.listener(|this, _: &menus::CloseProject, window, cx| {
                act(Act::Close, &this.models, window, cx);
            }))
            .on_action(|_: &menus::Minimise, window, _| window.minimize_window())
            .on_action(|_: &menus::Zoom, window, _| window.zoom_window())
            .on_action(cx.listener(|this, wanted: &menus::Do, window, cx| {
                from_menu_bar(wanted.act, &this.models, window, cx);
            }));
        let root = root.on_drag_move(cx.listener(
            |this, drag: &DragMoveEvent<ExternalPaths>, window, cx| {
                hover_again(&drag.event, window, cx);
                if !this.has_files_over {
                    this.has_files_over = true;
                    cx.notify();
                }
            },
        ));
        let root = match is_open {
            true => takes_files(root, &self.models),
            false => {
                let welcome = self.welcome.clone();
                root.on_drop(move |paths: &ExternalPaths, window, cx| {
                    welcome.update(cx, |welcome, cx| welcome.add_footage(paths, window, cx));
                })
            }
        };
        self.with_edit_actions(root, cx)
            .child(content)
            .children(self.has_files_over.then(|| drop_hint(is_open)))
            .child(self.models.popups.clone())
    }
}
