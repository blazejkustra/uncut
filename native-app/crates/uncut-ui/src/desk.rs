//! What a window shows around the project: the view, its panels and the library's section.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{App, Context, Entity, Window};
use uncut_model::Modules;

use crate::assets::Icon;
use crate::host::WindowHost;
use crate::layout::{Arrangement, Divider, Panel, Shape, ViewKind};
use crate::parts::Popups;
use crate::pictures::Pictures;
use crate::session::Session;
use crate::stage::Stage;
use crate::theme;
use crate::transport::Transport;

/// The models the views of one window share.
#[derive(Clone)]
pub struct Models {
    pub session: Entity<Session>,
    pub stage: Entity<Stage>,
    pub transport: Entity<Transport>,
    pub pictures: Entity<Pictures>,
    pub desk: Entity<Desk>,
    pub popups: Entity<Popups>,
    pub host: Rc<dyn WindowHost>,
    pub modules: Arc<Modules>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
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
}

impl Section {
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
        }
    }
}

pub struct Desk {
    view: ViewKind,
    before_chat: ViewKind,
    shapes: HashMap<ViewKind, Shape>,
    pub section: Section,
    moving: Option<(Arrangement, Instant)>,
}

impl Default for Desk {
    fn default() -> Self {
        let shapes = ViewKind::ALL.map(|view| (view, Shape::of(view)));
        Self {
            view: ViewKind::Edit,
            before_chat: ViewKind::Edit,
            shapes: shapes.into(),
            section: Section::default(),
            moving: None,
        }
    }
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

    pub fn step_frames(&self, by: f64, cx: &mut App) {
        self.transport.update(cx, |transport, cx| {
            transport.seek(transport.frame() + by, cx);
        });
    }
}
