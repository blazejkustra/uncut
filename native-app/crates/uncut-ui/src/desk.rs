//! What a window shows around the project: the view, its panels and the library's section.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{App, AppContext as _, Context, Entity, Window};
use serde::{Deserialize, Serialize};
use uncut_core::Timeline;
use uncut_model::{Id, Modules};

use crate::agent::Talk;
use crate::analyses::Analyses;
use crate::assets::Icon;
use crate::copies::Copies;
use crate::elements::Elements;
use crate::exports::Exports;
use crate::finder::{Finder, Links};
use crate::glimpse::Glimpse;
use crate::host::Studio;
use crate::host::WindowHost;
use crate::imports::Imports;
use crate::kits::Kits;
use crate::layout::{Arrangement, Divider, Panel, Shape, ViewKind};
use crate::leaving::Generations;
use crate::loudness::Loudness;
use crate::missing::Missing;
use crate::outside_change::OutsideChanges;
use crate::parts::Popups;
use crate::pictures::Pictures;
use crate::preferences::{Panels, on_preferences, prefer, preferences};
use crate::seen::SeenThings;
use crate::session::Session;
use crate::slip::Slip;
use crate::sounds::{Listening, Sounds};
use crate::stage::Stage;
use crate::stills::Stills;
use crate::theme;
use crate::timeline::plan::{uncropped, unzoomed};
use crate::transport::Transport;
use crate::words::Words;

/// The models the views of one window share.
#[derive(Clone)]
pub struct Models {
    pub session: Entity<Session>,
    pub stage: Entity<Stage>,
    pub transport: Entity<Transport>,
    pub pictures: Entity<Pictures>,
    pub elements: Entity<Elements>,
    pub desk: Entity<Desk>,
    pub popups: Entity<Popups>,
    pub host: Rc<dyn WindowHost>,
    pub studio: Studio,
    pub modules: Arc<Modules>,
    pub talk: Entity<Talk>,
    pub exports: Entity<Exports>,
    pub copies: Entity<Copies>,
    pub imports: Entity<Imports>,
    pub analyses: Entity<Analyses>,
    pub words: Entity<Words>,
    pub stills: Entity<Stills>,
    pub glimpse: Entity<Glimpse>,
    pub slip: Entity<Slip>,
    pub sounds: Entity<Sounds>,
    pub listening: Entity<Listening>,
    pub loudness: Entity<Loudness>,
    pub finder: Entity<Finder>,
    pub links: Entity<Links>,
    pub seen: Entity<SeenThings>,
    pub missing: Entity<Missing>,
    pub generations: Entity<Generations>,
    /// Only listens.
    pub _outside: Entity<OutsideChanges>,
    pub kits: Entity<Kits>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    #[default]
    Media,
    Transcript,
    Titles,
    Effects,
    Sound,
    Record,
    Generate,
    Brand,
    /// Only while the project has review notes.
    Notes,
}

impl Section {
    /// Those that are always there.
    pub const ALL: [Self; 8] = [
        Self::Media,
        Self::Transcript,
        Self::Titles,
        Self::Effects,
        Self::Sound,
        Self::Record,
        Self::Generate,
        Self::Brand,
    ];

    pub fn look(self) -> (Icon, &'static str) {
        match self {
            Self::Media => (Icon::Media, "Media"),
            Self::Transcript => (Icon::Transcript, "Transcript"),
            Self::Titles => (Icon::Titles, "Titles"),
            Self::Effects => (Icon::Effects, "Effects"),
            Self::Sound => (Icon::Sound, "Sound"),
            Self::Record => (Icon::Record, "Record"),
            Self::Generate => (Icon::Generate, "Generate"),
            Self::Brand => (Icon::Brand, "Brand"),
            Self::Notes => (Icon::Note, "Review notes"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Full {
    /// The window was already as large as the screen, or it stays as it is for the test driver.
    AsItWas,
    /// The window grows to the whole screen.
    Growing,
    Grown,
}

pub struct Desk {
    view: ViewKind,
    before_chat: ViewKind,
    shapes: HashMap<ViewKind, Shape>,
    pub section: Section,
    pub shows_plan: bool,
    /// From the countdown until the take is in the project.
    pub is_recording: bool,
    /// Only the picture, on the whole screen.
    full: Option<Full>,
    /// The turn whose project from before shows.
    pub compared: Option<String>,
    /// An item to find by eye on the timeline.
    pub marked: Option<Id>,
    /// The clip whose crop is changed in the picture, where all of it shows meanwhile.
    pub cropped: Option<Id>,
    /// The clip that gets a zoom to the part drawn on its picture, which shows without zooms
    /// meanwhile.
    pub zooming: Option<Id>,
    /// The review note whose spot shows on the picture.
    pub note: Option<Id>,
    moving: Option<(Arrangement, Instant)>,
}

fn fresh_shapes() -> HashMap<ViewKind, Shape> {
    ViewKind::ALL.map(|view| (view, Shape::of(view))).into()
}

impl Desk {
    /// As the last window was left.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut shapes = fresh_shapes();
        let kept = preferences(cx).panels.clone();
        let view = kept.as_ref().map_or(ViewKind::Edit, |kept| kept.view);
        let kept = kept.into_iter().flat_map(|kept| kept.shapes);
        shapes.extend(kept.map(|(view, shape)| (view, shape.sound())));
        on_preferences(cx, |this, cx| {
            if preferences(cx).panels.is_none() {
                this.shapes = fresh_shapes();
                cx.notify();
            }
        });
        Self {
            view,
            before_chat: ViewKind::Edit,
            shapes,
            section: Section::default(),
            cropped: None,
            zooming: None,
            note: None,
            shows_plan: false,
            is_recording: false,
            full: None,
            compared: None,
            marked: None,
            moving: None,
        }
    }
}

/// Writes down what a new window starts with.
pub fn keep_panels(desk: &Entity<Desk>, cx: &mut App) {
    let desk = desk.read(cx);
    let (view, shapes) = (desk.view, desk.shapes.clone());
    let is_fresh = view == ViewKind::Edit && shapes == fresh_shapes();
    if is_fresh && preferences(cx).panels.is_none() {
        return;
    }
    prefer(cx, |it| it.panels = Some(Panels { view, shapes }));
}

fn size_of(window: &Window) -> (f32, f32) {
    let size = window.viewport_size();
    (size.width.into(), size.height.into())
}

impl Desk {
    pub fn view(&self) -> ViewKind {
        self.view
    }

    pub fn shape(&self) -> &Shape {
        &self.shapes[&self.view]
    }

    fn shape_mut(&mut self) -> &mut Shape {
        self.shapes.entry(self.view).or_insert(Shape::of(self.view))
    }

    pub fn is_open(&self, panel: Panel, window: &Window) -> bool {
        self.shape().shown(size_of(window).0).is_open(panel)
    }

    pub fn goal(&self, window: &Window) -> Arrangement {
        Arrangement::new(size_of(window), self.view, self.shape())
    }

    /// The sizes for the frame being drawn. Asks for the next frame while they move.
    pub fn arrangement(&mut self, window: &mut Window) -> Arrangement {
        let now = self.sizes_now(window);
        if self.is_moving() {
            window.request_animation_frame();
        }
        now
    }

    pub fn sizes_now(&mut self, window: &Window) -> Arrangement {
        let goal = self.goal(window);
        let Some((from, since)) = &self.moving else {
            return goal;
        };
        let part = since.elapsed().as_secs_f32() / theme::PANELS.as_secs_f32();
        if part >= 1.0 {
            self.moving = None;
            return goal;
        }
        Arrangement::between(from, &goal, theme::ease(part))
    }

    pub fn is_moving(&self) -> bool {
        self.moving.is_some()
    }

    fn animate(&mut self, still: bool, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.sizes_now(window);
        let jumps = still || cx.reduce_motion();
        self.moving = (!jumps).then(|| (from, Instant::now()));
        cx.notify();
    }

    /// With `still` the panels jump, as they do while the timeline plays.
    pub fn show(
        &mut self,
        view: ViewKind,
        still: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if view == self.view {
            return;
        }
        self.animate(still, window, cx);
        if view == ViewKind::Chat {
            self.before_chat = self.view;
        }
        self.view = view;
    }

    /// Chat view and back.
    pub fn toggle_chat_view(&mut self, still: bool, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.view {
            ViewKind::Chat => self.before_chat,
            _ => ViewKind::Chat,
        };
        self.show(next, still, window, cx);
    }

    pub fn toggle(
        &mut self,
        panel: Panel,
        still: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.animate(still, window, cx);
        let width = size_of(window).0;
        self.shape_mut().toggle(panel, width);
    }

    pub fn toggle_timeline(&mut self, still: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.animate(still, window, cx);
        let shape = self.shape_mut();
        shape.timeline = !shape.timeline;
    }

    pub fn resize(&mut self, divider: Divider, size: f32, cx: &mut Context<Self>) {
        self.shape_mut().resize(divider, size);
        cx.notify();
    }

    pub fn reset(&mut self, divider: Divider, cx: &mut Context<Self>) {
        let view = self.view;
        self.shape_mut().reset(divider, view);
        cx.notify();
    }

    pub fn is_full(&self) -> bool {
        self.full.is_some()
    }

    /// Whether the window itself changes its size for that.
    pub fn show_full(&mut self, shows: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if shows == self.is_full() {
            return false;
        }
        let grows = shows && !window.is_fullscreen() && !crate::app::is_driven(cx);
        let has_grown = matches!(self.full, Some(Full::Growing | Full::Grown));
        if grows || has_grown {
            window.toggle_fullscreen();
        }
        self.full = shows.then_some(if grows { Full::Growing } else { Full::AsItWas });
        cx.notify();
        grows || has_grown
    }

    /// The window has another size, perhaps because macOS left the full screen.
    pub fn resized(&mut self, window: &Window, cx: &mut Context<Self>) {
        match (self.full, window.is_fullscreen()) {
            (Some(Full::Growing), true) => self.full = Some(Full::Grown),
            (Some(Full::Grown), false) => {
                self.full = None;
                cx.notify();
            }
            _ => {}
        }
    }

    pub fn show_plan(&mut self, shows: bool, cx: &mut Context<Self>) {
        self.shows_plan = shows;
        cx.notify();
    }

    pub fn note_recording(&mut self, is_recording: bool, cx: &mut Context<Self>) {
        if self.is_recording != is_recording {
            self.is_recording = is_recording;
            cx.notify();
        }
    }

    pub fn toggle_plan(&mut self, cx: &mut Context<Self>) {
        self.show_plan(!self.shows_plan, cx);
    }

    pub fn mark(&mut self, item: Option<Id>, cx: &mut Context<Self>) {
        if self.marked != item {
            self.marked = item;
            cx.notify();
        }
    }

    pub fn crop_in_picture(&mut self, item: Option<Id>, cx: &mut Context<Self>) {
        self.draw_on(item, None, cx);
    }

    pub fn zoom_in_picture(&mut self, item: Option<Id>, cx: &mut Context<Self>) {
        self.draw_on(None, item, cx);
    }

    fn draw_on(&mut self, cropped: Option<Id>, zooming: Option<Id>, cx: &mut Context<Self>) {
        if self.cropped != cropped || self.zooming != zooming {
            (self.cropped, self.zooming) = (cropped, zooming);
            cx.emit(crate::menus::Ask::DrawPicture);
            cx.notify();
        }
    }

    /// Ends the crop or the zoom that is drawn on the picture. False when there is none.
    pub fn stop_drawing(&mut self, cx: &mut Context<Self>) -> bool {
        let is_drawing = self.cropped.is_some() || self.zooming.is_some();
        self.draw_on(None, None, cx);
        is_drawing
    }

    /// The project as the picture shows it while a crop or a zoom is drawn on it.
    pub fn as_drawn_on(&self, timeline: Arc<Timeline>) -> Arc<Timeline> {
        match (&self.cropped, &self.zooming) {
            (Some(id), _) => uncropped(timeline, id),
            (_, Some(id)) => unzoomed(timeline, id),
            _ => timeline,
        }
    }

    pub fn show_note(&mut self, note: Option<Id>, cx: &mut Context<Self>) {
        if self.note != note {
            self.note = note;
            cx.notify();
        }
    }

    pub fn open_section(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        cx.notify();
    }
}

impl Models {
    /// Panels don't glide while the timeline plays.
    pub fn is_still(&self, cx: &App) -> bool {
        self.transport.read(cx).is_playing()
    }

    /// Shows the project as it was before a turn, or as it is again.
    pub fn compare(&self, turn: Option<&String>, window: &mut Window, cx: &mut App) {
        let turn = turn.cloned();
        self.desk.update(cx, |desk, cx| {
            desk.compared.clone_from(&turn);
            cx.notify();
        });
        let Some(turn) = turn else {
            self.session
                .update(cx, |session, cx| session.show_other(None, cx));
            return;
        };
        let agents = self.talk.read(cx).agents().clone();
        let wanted = turn.clone();
        let before = cx.background_spawn(async move { agents.before(&wanted) });
        let models = self.clone();
        window
            .spawn(cx, async move |cx| {
                let before = before.await;
                cx.update(|_, cx| {
                    if models.desk.read(cx).compared.as_ref() == Some(&turn) {
                        models
                            .session
                            .update(cx, |session, cx| session.show_other(before, cx));
                    }
                })
                .ok();
            })
            .detach();
    }

    pub fn step_frames(&self, by: f64, cx: &mut App) {
        self.transport.update(cx, |transport, cx| {
            transport.seek(transport.frame() + by, cx);
        });
    }
}
