//! The frame of a media under the pointer in the library, large in the viewer. It lies over the
//! picture, so the timeline underneath stays as it is.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Render, RenderImage, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Task, Window, div, img, px,
};
use uncut_core::Timeline;
use uncut_model::{Canvas, Id, Item, ItemType, Media, Project, Track, TrackKind};

use crate::host::{Artwork, Grab};
use crate::number::clock;
use crate::pictures::picture;
use crate::theme;

/// The pointer that only crosses the tiles shows nothing.
const SHOWS_AFTER: Duration = Duration::from_millis(140);
/// From one tile to the next the picture stays.
const LEAVES_AFTER: Duration = Duration::from_millis(90);
/// The files stay open a little for the next look.
const CLOSES_AFTER: Duration = Duration::from_secs(5);
const HEIGHT: u32 = 720;
const INSET: f32 = 14.0;

#[derive(Clone, PartialEq)]
struct Moment {
    media: Arc<Media>,
    /// In frames of the project.
    frame: f64,
    fps: f64,
}

impl Moment {
    /// Blocks.
    fn draw(&self, grab: &mut dyn Grab) -> Option<Arc<RenderImage>> {
        let timeline = Arc::new(Timeline::new(&film_of(self)?));
        picture(grab.grab(&timeline, self.frame, HEIGHT)?)
    }
}

/// The media alone over the whole canvas.
fn film_of(moment: &Moment) -> Option<Arc<Project>> {
    let media = &moment.media;
    let probe = media.probe.as_ref()?;
    let (width, height) = (probe.width?, probe.height?);
    let mut clip = Item::new("clip".to_string(), ItemType::Clip, probe.frames?);
    clip.media = Some(media.id.clone());
    clip.in_frame = Some(0.0);
    let (id, name) = ("main".to_string(), "Main".to_string());
    let mut track = Track::new(id, TrackKind::Video, name, vec![Arc::new(clip)]);
    track.role = Some(uncut_model::TrackRole::Main);
    Some(Arc::new(Project::new(
        "uncut/0".to_string(),
        media.name.clone(),
        Canvas::new(width, height, moment.fps),
        vec![media.clone()],
        vec![Arc::new(track)],
    )))
}

struct Shown {
    moment: Moment,
    image: Arc<RenderImage>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    Shows,
    Leaves,
}

type Drawn = Option<(Box<dyn Grab>, Option<Arc<RenderImage>>)>;

pub struct Glimpse {
    artwork: Arc<dyn Artwork>,
    /// Under the pointer.
    wanted: Option<Moment>,
    shown: Option<Shown>,
    /// The pointer stayed long enough.
    is_looking: bool,
    turn: Option<(Turn, Task<()>)>,
    grab: Option<Box<dyn Grab>>,
    closes: Option<Task<()>>,
    is_drawing: bool,
}

impl Glimpse {
    pub fn new(artwork: Arc<dyn Artwork>) -> Self {
        Self {
            artwork,
            wanted: None,
            shown: None,
            is_looking: false,
            turn: None,
            grab: None,
            closes: None,
            is_drawing: false,
        }
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.is_drawing || self.turn.is_some()
    }

    /// The media and its frame that the viewer shows.
    #[cfg(feature = "driver")]
    pub fn told(&self) -> Option<(&Id, f64)> {
        let moment = &self.shown.as_ref()?.moment;
        Some((&moment.media.id, moment.frame))
    }

    pub fn look(&mut self, media: &Arc<Media>, frame: f64, fps: f64, cx: &mut Context<Self>) {
        self.wanted = Some(Moment {
            media: media.clone(),
            frame,
            fps,
        });
        match self.is_looking {
            true => {
                self.turn = None;
                self.draw_next(cx);
            }
            false => self.turn_soon(Turn::Shows, SHOWS_AFTER, cx),
        }
    }

    /// The pointer went off the picture of a tile, maybe to the next one.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.wanted = None;
        match self.is_looking {
            true => self.turn_soon(Turn::Leaves, LEAVES_AFTER, cx),
            false => self.turn = None,
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        (self.wanted, self.turn) = (None, None);
        if !std::mem::take(&mut self.is_looking) {
            return;
        }
        if let Some(shown) = self.shown.take() {
            cx.drop_image(shown.image, None);
            cx.notify();
        }
        self.closes = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CLOSES_AFTER).await;
            this.update(cx, |this, _| this.grab = None).ok();
        }));
    }

    fn turn_soon(&mut self, turn: Turn, after: Duration, cx: &mut Context<Self>) {
        if self.turn.as_ref().is_some_and(|(it, _)| *it == turn) {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            this.update(cx, |this, cx| match turn {
                Turn::Shows => this.start(cx),
                Turn::Leaves => this.close(cx),
            })
            .ok();
        });
        self.turn = Some((turn, task));
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.turn = None;
        self.closes = None;
        self.is_looking = true;
        self.draw_next(cx);
    }

    /// Only the last place of the pointer is drawn.
    fn draw_next(&mut self, cx: &mut Context<Self>) {
        let is_there = self.shown.as_ref().map(|shown| &shown.moment) == self.wanted.as_ref();
        if self.is_drawing || is_there {
            return;
        }
        let Some(moment) = self.wanted.clone() else {
            return;
        };
        self.is_drawing = true;
        let (artwork, open, drawn) = (self.artwork.clone(), self.grab.take(), moment.clone());
        let drawn = cx.background_spawn(async move {
            let mut grab = open.or_else(|| artwork.grab())?;
            let image = drawn.draw(&mut *grab);
            Some((grab, image))
        });
        cx.spawn(async move |this, cx| {
            let drawn = drawn.await;
            this.update(cx, |this, cx| this.take(moment, drawn, cx))
                .ok();
        })
        .detach();
    }

    fn take(&mut self, moment: Moment, drawn: Drawn, cx: &mut Context<Self>) {
        self.is_drawing = false;
        let Some((grab, image)) = drawn else { return };
        self.grab = Some(grab);
        let was_wanted = self.wanted.as_ref() == Some(&moment);
        let Some(image) = image else {
            if !was_wanted {
                self.draw_next(cx);
            }
            return;
        };
        if !self.is_looking {
            cx.drop_image(image, None);
            return;
        }
        if let Some(before) = self.shown.replace(Shown { moment, image }) {
            cx.drop_image(before.image, None);
        }
        cx.notify();
        self.draw_next(cx);
    }
}

impl Render for Glimpse {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some(Shown { moment, image }) = &self.shown else {
            return div().into_any_element();
        };
        let at = clock(moment.frame / moment.fps);
        div()
            .id("glimpse")
            .role(Role::Image)
            .aria_label(SharedString::from(format!("{} at {at}", moment.media.name)))
            .absolute()
            .inset_0()
            .flex()
            .p(px(INSET))
            .bg(theme::STAGE)
            .child(
                img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    }
}
