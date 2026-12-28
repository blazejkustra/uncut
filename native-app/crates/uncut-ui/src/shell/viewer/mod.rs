//! The viewer: a place for the player's own view, with GPUI's layer over it, and the transport.

mod agent_change;
mod area;
mod follow;
mod framing;
mod on_picture;
mod overlay;
mod pointed;
mod source;
mod spot;
mod time_field;
mod transport_bar;
mod volume;

use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _,
    IntoElement, NativeView, ParentElement as _, Pixels, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Task, Window, canvas, div, point, px, size,
};
use uncut_model::Id;

use self::framing::{Framing, PictureArea, Room};
pub use self::on_picture::draw_zoom;
use self::overlay::Overlay;
use self::source::{SOURCE_STRIP, SourceBar};
use self::transport_bar::TransportBar;
use crate::desk::Models;
use crate::host::{Rect, View, ViewerView, WindowView};
use crate::parts::{Notice, Toasts, filling, kept};
use crate::theme;
use crate::transport::Source;

const INSET: f32 = 14.0;
/// The transport over a full screen, and how long it stays after the pointer moved.
const FULL_TRANSPORT: f32 = 48.0;
const TRANSPORT_LEAVES_AFTER: Duration = Duration::from_secs(2);

pub struct Viewer {
    models: Models,
    native: Option<(NativeView, Box<dyn ViewerView>)>,
    problem: Option<String>,
    overlay: Entity<Overlay>,
    transport: Entity<TransportBar>,
    source: Entity<SourceBar>,
    /// The media that shows in place of the timeline.
    shown: Option<Id>,
    framing: Entity<Framing>,
    height: f32,
    corner: std::cell::Cell<Option<(f64, f64)>>,
    picture_area: PictureArea,
    /// Shows the transport over a full screen until it ends.
    awake: Option<Task<()>>,
}

impl Viewer {
    pub fn make_room(&mut self, width: f32, height: f32, cx: &mut Context<Self>) {
        self.transport.update(cx, |bar, cx| bar.fit(width, cx));
        if self.height != height {
            self.height = height;
            cx.notify();
        }
    }

    pub fn new(
        models: Models,
        toasts: Entity<Toasts>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let opened = crate::app::view_of(window)
            .ok_or("The window has no view".to_string())
            .and_then(|view| open(&models, view, window, cx));
        let (native, problem) = match opened {
            Ok(native) => (Some(native), None),
            Err(problem) => (None, Some(problem)),
        };
        let framing = cx.new(|_| Framing::default());
        cx.observe(&framing, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.desk, |this, desk, cx| {
            if !desk.read(cx).is_full() {
                this.awake = None;
            }
        })
        .detach();
        cx.observe(&models.transport, |this, transport, cx| {
            let source = transport.read(cx).source();
            let shown = source.map(|source| source.media.id.clone());
            if this.shown != shown {
                this.shown = shown;
                cx.notify();
            }
        })
        .detach();
        let picture_area = PictureArea::default();
        Self {
            native,
            problem,
            overlay: cx.new(|cx| {
                let area = picture_area.clone();
                Overlay::new(models.clone(), toasts, area, framing.clone(), window, cx)
            }),
            transport: cx.new(|cx| TransportBar::new(models.clone(), framing.clone(), cx)),
            source: cx.new(|cx| SourceBar::new(models.clone(), window, cx)),
            shown: None,
            models,
            framing,
            height: 44.0,
            corner: std::cell::Cell::default(),
            picture_area,
            awake: None,
        }
    }

    pub fn give_up_drag(&self, cx: &mut Context<Self>) {
        self.overlay.update(cx, |overlay, cx| overlay.leave(cx));
    }

    /// The pointer moved over a full screen.
    fn wake(&mut self, cx: &mut Context<Self>) {
        let was_asleep = self.awake.is_none();
        self.awake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TRANSPORT_LEAVES_AFTER).await;
            this.update(cx, |this, cx| {
                this.awake = None;
                cx.notify();
            })
            .ok();
        }));
        if was_asleep {
            cx.notify();
        }
    }

    fn picture(&self, area: (f64, f64), scale: f64, cx: &App) -> Option<Rect> {
        let board = self.models.session.read(cx).kept_board()?;
        let canvas = &board.project.canvas;
        let is_full = self.models.desk.read(cx).is_full();
        let source = self.models.transport.read(cx).source();
        let room = Room {
            size: area,
            canvas: source.map_or((canvas.width, canvas.height), Source::size),
            inset: if is_full { 0.0 } else { f64::from(INSET) },
            density: scale,
        };
        let framing = match is_full || source.is_some() {
            true => Framing::default(),
            false => *self.framing.read(cx),
        };
        Some(framing.picture(&room))
    }

    /// Where the picture is in the window.
    pub fn picture_place(&self) -> Option<Bounds<Pixels>> {
        let area = self.picture_area.get()?;
        let [x, y, w, h] = [area.x, area.y, area.w, area.h].map(|it| px(it as f32));
        Some(Bounds::new(point(x, y), size(w, h)))
    }

    /// Where the player's view starts in the window.
    #[cfg(feature = "driver")]
    pub fn corner(&self) -> Option<(f64, f64)> {
        self.corner.get()
    }

    #[cfg(feature = "driver")]
    pub fn notes(&self, cx: &App) -> Vec<String> {
        let notes = self.overlay.read(cx).notes.iter();
        notes.map(|note| note.text.to_string()).collect()
    }

    #[cfg(feature = "driver")]
    pub fn on_picture(&self, cx: &mut App) -> serde_json::Value {
        let picture = self.overlay.read(cx).on_picture.clone();
        picture.update(cx, |picture, cx| picture.told(cx))
    }

    /// Tells the player where the picture goes, in the pixels of its layer.
    fn place(&self, bounds: Bounds<Pixels>, window: &Window, cx: &App) {
        self.corner
            .set(Some((bounds.left().into(), bounds.top().into())));
        let scale = f64::from(window.scale_factor());
        let area = (bounds.size.width.into(), bounds.size.height.into());
        let Some(picture) = self.picture(area, scale, cx) else {
            return;
        };
        self.picture_area.set(Some(Rect {
            x: picture.x + f64::from(bounds.left()),
            y: picture.y + f64::from(bounds.top()),
            ..picture
        }));
        let pixels = |points: f64| (points * scale).round();
        let letterbox = match self.models.desk.read(cx).is_full() {
            true => [0.0, 0.0, 0.0, 1.0],
            false => [theme::STAGE.r, theme::STAGE.g, theme::STAGE.b, 1.0],
        };
        self.models.transport.read(cx).set_view(View {
            layer: (pixels(area.0) as u32, pixels(area.1) as u32),
            picture: Rect {
                x: pixels(picture.x),
                y: pixels(picture.y),
                w: pixels(picture.w),
                h: pixels(picture.h),
            },
            letterbox,
        });
    }
}

fn open(
    models: &Models,
    view: WindowView,
    window: &mut Window,
    cx: &mut App,
) -> Result<(NativeView, Box<dyn ViewerView>), String> {
    let player = models.transport.read(cx).player().clone();
    let opened = player.open_viewer(&*models.host, view);
    let viewer = opened.map_err(|error| error.to_string())?;
    // SAFETY: the pointer is an `NSView` that `viewer` keeps alive, and both are dropped together
    // with this entity, the `NativeView` first.
    let native = unsafe { NativeView::new(viewer.native_view(), window, cx) }
        .map_err(|error| error.to_string())?;
    native.set_background(theme::STAGE, cx);
    Ok((native, viewer))
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let measure = canvas(
            move |bounds, window, cx| this.read(cx).place(bounds, window, cx),
            |_, (), _, _| (),
        );
        let problem = self
            .problem
            .clone()
            .map(|problem| div().p(px(24.0)).child(Notice::new("no-preview", problem)));
        let is_full = self.models.desk.read(cx).is_full();
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(if is_full { theme::BLACK } else { theme::STAGE })
            .child(
                div()
                    .id("viewer")
                    .role(Role::Image)
                    .aria_label("Preview")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .children(self.native.as_ref().map(|(native, _)| native.clone()))
                    .children(problem)
                    .child(measure.absolute().inset_0().size_full())
                    .child(kept(&self.overlay, filling(), window)),
            )
            .children(self.transport_over(is_full, window))
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                if this.models.desk.read(cx).is_full() {
                    this.wake(cx);
                }
            }))
    }
}

impl Viewer {
    /// Under the picture, or over its lower edge while it fills the screen.
    fn transport_over(&self, is_full: bool, window: &Window) -> Option<AnyElement> {
        let bar = || match self.shown {
            Some(_) => kept(&self.source, filling(), window).into_any_element(),
            None => kept(&self.transport, filling(), window).into_any_element(),
        };
        let strip = self.shown.as_ref().map_or(0.0, |_| SOURCE_STRIP);
        if !is_full {
            let under = div().relative().flex_none().h(px(self.height + strip));
            return Some(under.child(bar()).into_any_element());
        }
        self.awake.as_ref()?;
        let over = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(FULL_TRANSPORT + strip))
            .occlude()
            .bg(theme::faded(0x000000, 0.72));
        Some(over.child(bar()).into_any_element())
    }
}
