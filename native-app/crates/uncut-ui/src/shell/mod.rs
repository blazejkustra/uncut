//! A window: the welcome screen, or an open project with its panels.

mod about;
mod asks;
mod beginning;
mod brand;
pub mod broken;
mod chat;
mod divider;
mod dropping;
mod effects;
mod elsewhere;
mod ended;
mod export;
mod first_start;
mod generate;
mod help;
mod inspector;
mod key_form;
mod keyboard;
mod keys;
mod library;
mod link;
mod media_analysis;
mod media_copies;
mod media_marks;
mod media_wave;
pub mod menus;
mod missing;
mod naming;
mod new_project;
mod notes;
mod pointers;
mod rail;
pub mod record;
mod sounds;
mod start;
mod title_bar;
mod titles;
mod transcript;
mod translate;
mod viewer;
mod welcome;
pub mod window_tabs;

use std::any::Any;

use gpui::{
    AnyElement, AppContext as _, Context, Div, DragMoveEvent, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, MouseDownEvent, ParentElement as _, Render, Role,
    Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

#[cfg(feature = "driver")]
use self::chat::Composer;
pub use self::chat::{COMPOSER, item_chip, moment_chip, words_chip};
use self::chat::{Chat, PlanPage};
use self::divider::Dividers;
use self::dropping::{add_from_this_mac, drop_hint, hear_links, hover_again};
pub use self::dropping::{link_of, paste_footage, takes_files};
pub use self::export::KeptExport;
pub use self::export::{open as export, open_marked as export_marked};
pub use self::generate::draft_of;
use self::inspector::Inspector;
pub use self::keyboard::catch_keys;
pub use self::keys::is_typing;
use self::library::Library;
pub use self::library::{add_to_timeline, choose_files};
pub use self::link::{open as import_from_link, open_with as import_this_link};
pub use self::missing::open as find_missing;
use self::notes::paste_notes;
pub use self::notes::{SHOT_GONE, ask_about_note, choose_notes, take_notes};
use self::pointers::Pointers;
pub use self::rail::Rail;
use self::title_bar::TitleBar;
pub use self::title_bar::drag_area;
use self::viewer::Viewer;
pub use self::viewer::draw_zoom;
use self::welcome::Welcome;
use self::window_tabs::WindowTabs;
use crate::agent::Talk;
use crate::analyses::Analyses;
use crate::app::is_driven;
use crate::away::{Arrived, Away};
use crate::clipboard::{import_copied, of_system};
use crate::commands::{act, from_menu_bar};
use crate::copies::Copies;
use crate::desk::{Desk, Models, Section, keep_panels};
use crate::elements::Elements;
use crate::exports::Exports;
use crate::finder::{Finder, Links};
use crate::glimpse::Glimpse;
use crate::host::{Outside, WindowView};
use crate::imports::Imports;
use crate::kits::Kits;
use crate::layout::{Arrangement, Panel, TITLE_BAR};
use crate::leaving::{self, Generations, Leave};
use crate::loudness::Loudness;
use crate::menus::{Act, Ask, copy_text_or_clips};
use crate::missing::Missing;
use crate::outside_change::OutsideChanges;
use crate::parts::{filling, give_up_hold, go_home, kept, popups, shadow};
use crate::pictures::Pictures;
use crate::preferences::on_preferences;
use crate::seen::SeenThings;
use crate::session::{Drafted, Edited, Entered, Session, Switched};
use crate::setup::machine;
use crate::slip::Slip;
use crate::sounds::{Listening, Sounds};
use crate::stage::Stage;
use crate::stills::Stills;
use crate::theme;
use crate::timeline::panel::TimelinePanel;
use crate::timeline::strip::Strip;
use crate::transport::{Jumped, Transport};
use crate::updates;
use crate::window_size;
use crate::words::Words;

/// The smallest window for the welcome screen and for an open project.
pub const WELCOME_LEAST: (f64, f64) = (760.0, 560.0);
const EDITOR_LEAST: (f64, f64) = (960.0, 600.0);

pub struct Shell {
    pub models: Models,
    view: WindowView,
    title: Entity<TitleBar>,
    tabs: Entity<WindowTabs>,
    library: Entity<Library>,
    viewer: Entity<Viewer>,
    inspector: Entity<Inspector>,
    chat: Entity<Chat>,
    timeline: Entity<TimelinePanel>,
    strip: Entity<Strip>,
    welcome: Entity<Welcome>,
    plan: Entity<PlanPage>,
    dividers: Entity<Dividers>,
    pointers: Entity<Pointers>,
    regions: Regions,
    away: Option<Entity<Away>>,
    /// The view a new project started in.
    arranged: Option<start::Arranged>,
    has_files_over: bool,
    /// The last control that went away was in the library.
    is_left_in_library: bool,
    pub draws: u64,
    /// Since 1970, for the launch time.
    #[cfg(feature = "driver")]
    pub first_drawn_ms: Option<f64>,
    came_forward: Box<dyn Fn()>,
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
            elsewhere,
            came_forward,
            kept,
        } = outside;
        let away = elsewhere.map(|place| Away::install(place, client.clone(), window, cx));
        if let Some(away) = &away {
            cx.observe(away, |_, _, cx| cx.notify()).detach();
            cx.subscribe_in(away, window, |this, _, _: &Arrived, window, cx| {
                this.arrive(window, cx);
            })
            .detach();
        }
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
        let glimpse = cx.new(|_| Glimpse::new(artwork.clone()));
        let pictures = cx.new(|cx| Pictures::new(artwork, &session, cx));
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
            missing: cx.new(|cx| Missing::new(&session, &transport, window, cx)),
            generations: cx.new(|cx| Generations::new(&session, cx)),
            _outside: cx.new(|cx| OutsideChanges::new(&session, window, cx)),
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
            glimpse,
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
        hear_links(&models, view, window, cx);
        cx.defer_in(window, |this, window, cx| this.name_window(window, cx));
        let tabs = cx.new(|cx| WindowTabs::new(&models, window, cx));
        let welcome = cx.new(|cx| Welcome::new(models.clone(), toasts.clone(), window, cx));
        welcome.update(cx, |welcome, cx| welcome.take_focus(window, cx));
        let library = cx.new(|cx| Library::new(models.clone(), window, cx));
        let viewer = cx.new(|cx| Viewer::new(models.clone(), toasts, window, cx));
        let pointers = {
            let (viewer, library) = (viewer.clone(), library.clone());
            cx.new(|cx| Pointers::new(models.clone(), viewer, library, cx))
        };
        Self {
            view,
            title: cx.new(|cx| TitleBar::new(models.clone(), cx)),
            tabs,
            library,
            viewer,
            pointers,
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
            away,
            arranged: None,
            has_files_over: false,
            is_left_in_library: false,
            draws: 0,
            #[cfg(feature = "driver")]
            first_drawn_ms: None,
            came_forward,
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
        cx.observe_in(&models.session, window, |this, _, window, cx| {
            let is_renamed = this.models.session.read(cx).name() != window.window_title();
            if is_renamed && this.is_open(cx) {
                this.name_window(window, cx);
            }
        })
        .detach();
        cx.subscribe_in(
            &models.desk,
            window,
            |this, _, ask: &Ask, window, cx| match ask {
                Ask::WriteMessage => this.write_message(window, cx),
                Ask::ShowWork(agent) => this.show_work(agent, window, cx),
                Ask::DrawPicture => {
                    this.show_timeline(cx);
                }
                Ask::WriteComponent(id) => this.write_component(id.clone(), window, cx),
                Ask::WriteTranslation => this.write_translation(window, cx),
                _ => {}
            },
        )
        .detach();
        cx.observe(&updates::updates(cx), |_, _, cx| cx.notify())
            .detach();
        cx.observe_in(&machine(cx), window, |this, _, window, cx| {
            first_start::offer(&this.models, window, cx);
        })
        .detach();
        cx.defer_in(window, |this, window, cx| {
            first_start::offer(&this.models, window, cx);
        });
        Self::keep_keyboard(window, cx);
        on_preferences(cx, |_, cx| menus::show_preferences(cx));
        let id = window.window_handle().window_id();
        cx.on_release(move |_, cx| menus::note_window(id, false, cx))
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
            window_size::keep(this.is_open(cx), window, cx);
        })
        .detach();
        let leaves = models.clone();
        window.on_window_should_close(cx, move |window, cx| {
            leaving::may_close(&leaves, window, cx)
        });
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                (this.came_forward)();
                this.show_in_menu_bar(window, cx);
                this.read_recents(window, cx);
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
        cx.subscribe(&models.session, |this, _, entered: &Entered, cx| {
            this.enter(entered.frame, cx);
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
        let timeline = timeline.map(|it| self.models.desk.read(cx).as_drawn_on(it));
        self.models
            .transport
            .update(cx, |transport, cx| transport.show(timeline, end, cx));
        end
    }

    /// Another timeline of the same project stands in the window.
    fn enter(&self, frame: f64, cx: &mut Context<Self>) {
        let end = self.show_timeline(cx);
        self.models
            .stage
            .update(cx, |stage, cx| stage.show_other(end, cx));
        self.models
            .transport
            .update(cx, |transport, cx| transport.seek(frame, cx));
    }

    fn switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.show_timeline(cx);
        let open = self.models.session.read(cx).open();
        let project = open.map(|open| open.snapshot.dir.clone());
        self.models
            .stage
            .update(cx, |stage, cx| stage.switch(project.clone(), end, cx));
        self.models
            .transport
            .update(cx, |transport, _| transport.forget_marks());
        let toasts = self.models.popups.read(cx).toasts.clone();
        toasts.update(cx, |toasts, cx| toasts.go_to(project, cx));
        self.models.elements.update(cx, Elements::switch);
        self.models
            .desk
            .update(cx, |desk, cx| desk.show_full(false, window, cx));
        self.name_window(window, cx);
        let is_open = self.is_open(cx);
        if let Some(away) = &self.away {
            away.update(cx, |away, _| away.has_project = is_open);
        }
        let least = if is_open { EDITOR_LEAST } else { WELCOME_LEAST };
        let (host, view) = (self.models.host.clone(), self.view);
        window_size::fit(is_open, least, host, view, window, cx);
        self.read_recents(window, cx);
        if is_open {
            go_home(window, cx);
        } else {
            self.welcome
                .update(cx, |welcome, cx| welcome.take_focus(window, cx));
            first_start::offer(&self.models, window, cx);
        }
        cx.notify();
    }

    /// The menu bar, the Dock and the welcome screen show them.
    fn read_recents(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.welcome
            .update(cx, |welcome, cx| welcome.refresh(window, cx));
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

    #[cfg(feature = "driver")]
    pub fn composer(&self, cx: &gpui::App) -> Entity<Composer> {
        self.chat.read(cx).composer.clone()
    }

    fn name_window(&self, window: &mut Window, cx: &mut Context<Self>) {
        let name = match self.is_open(cx) {
            true => self.models.session.read(cx).name(),
            false => "Uncut".into(),
        };
        window.set_window_title(&name);
        menus::note_window(window.window_handle().window_id(), true, cx);
        cx.defer(|cx| cx.refresh_windows());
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
        if self.models.desk.update(cx, Desk::stop_drawing) {
            return true;
        }
        if self.models.desk.read(cx).shows_plan {
            let desk = self.models.desk.clone();
            desk.update(cx, |desk, cx| desk.show_plan(false, cx));
            return true;
        }
        let lanes = self.timeline.read(cx).lanes.clone();
        let was_carrying = cx.stop_active_drag(window);
        self.viewer.update(cx, |viewer, cx| viewer.give_up_drag(cx));
        if lanes.update(cx, |lanes, cx| lanes.cancel(cx)) || was_carrying {
            return true;
        }
        let is_home = self.models.popups.read(cx).home.is_focused(window);
        go_home(window, cx);
        if self.models.transport.update(cx, Transport::close_source) {
            return true;
        }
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
        let room = size.viewer_width(window.viewport_size().width.into());
        self.viewer
            .update(cx, |viewer, cx| viewer.make_room(room, size.transport, cx));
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
        let body = self.body(window, cx);
        let begins = self.models.session.read(cx).begins();
        let notices = self.notices(cx);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(title)
            .children(notices)
            .child(self.tabs.clone())
            .child(body)
            .children((!begins).then(|| kept(&self.pointers, filling(), window)))
            .into_any_element()
    }

    /// Tabs and notices lie under the window's own buttons.
    #[cfg(feature = "driver")]
    pub fn start_page(&self) -> &Entity<Welcome> {
        &self.welcome
    }

    fn welcome(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let transport = &self.models.transport;
        transport.update(cx, |transport, _| transport.place_playhead(None));
        let notices = self.notices(cx);
        let under = match window_tabs::count(window) {
            0 if notices.is_empty() => 0.0,
            _ => TITLE_BAR,
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(drag_area().flex_none().h(px(under)))
            .children(notices)
            .child(self.tabs.clone())
            .child(div().flex_1().min_h_0().child(self.welcome.clone()))
            .into_any_element()
    }

    fn with_edit_actions(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        if !self.is_open(cx) {
            return root.on_action(cx.listener(|this, _: &Paste, window, cx| {
                if let Some(copied) = of_system(cx) {
                    paste_footage(&copied, &this.welcome, window, cx);
                }
            }));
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
            if !this.is_in_library(window, cx) {
                act(Act::Cut, &this.models, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Copy, window, cx| {
            copy_text_or_clips(&this.models, window, cx);
        }))
        .on_action(cx.listener(|this, _: &Paste, window, cx| {
            if paste_notes(&this.models, window, cx) {
                return;
            }
            let copied = of_system(cx);
            if !import_copied(copied, &this.models, window, cx) {
                act(Act::Paste, &this.models, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
            act(Act::SelectAll, &this.models, window, cx);
        }))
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
            false => self.welcome(window, cx),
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
            .on_action(cx.listener(|_, _: &menus::About, window, cx| about::open(window, cx)))
            .on_action(cx.listener(|this, _: &menus::SetUp, window, cx| {
                first_start::open(&this.models, window, cx);
            }))
            .on_action(cx.listener(|this, _: &menus::NewProject, window, cx| {
                let welcome = this.welcome.clone();
                leaving::ask(
                    Leave::Project,
                    &this.models,
                    window,
                    cx,
                    move |window, cx| {
                        welcome.update(cx, |welcome, cx| welcome.new_project(window, cx));
                    },
                );
            }))
            .on_action(|_: &menus::OpenProject, window, cx| welcome::choose_project(window, cx))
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
                    add_from_this_mac(paths, &welcome, window, cx);
                })
            }
        };
        self.with_edit_actions(root, cx)
            .child(content)
            .children(self.has_files_over.then(|| drop_hint(is_open)))
            .children(updates::notice(cx))
            .child(self.models.popups.clone())
    }
}
