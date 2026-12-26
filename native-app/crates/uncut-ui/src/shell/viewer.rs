//! The viewer: a place for the player's own view, with GPUI's layer over it, and the transport.

use gpui::{
    App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement,
    NativeView, ParentElement as _, Pixels, Render, Role, StatefulInteractiveElement as _,
    Styled as _, Window, canvas, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use crate::assets::Icon;
use crate::commands::{LATER, run, seek_edit};
use crate::desk::Models;
use crate::host::{Rect, View, ViewerView, WindowView};
use crate::keymap::Command;
use crate::number::{leading_zeros, timecode_text, typed_time};
use crate::parts::{
    Button, Item, Look as _, Popups, TextField, Toasts, filling, go_home, kept, ring, words,
};
use crate::theme;

const INSET: f32 = 14.0;

pub struct Viewer {
    models: Models,
    native: Option<(NativeView, Box<dyn ViewerView>)>,
    problem: Option<String>,
    overlay: Entity<Overlay>,
    transport: Entity<TransportBar>,
    /// Points per picture point. `None` fits.
    zoom: Entity<Option<f64>>,
    height: f32,
    corner: std::cell::Cell<Option<(f64, f64)>>,
}

impl Viewer {
    pub fn set_transport_height(&mut self, height: f32, cx: &mut Context<Self>) {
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
        let zoom = cx.new(|_| None);
        cx.observe(&zoom, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        Self {
            native,
            problem,
            overlay: cx.new(|cx| {
                cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
                Overlay {
                    models: models.clone(),
                    toasts,
                }
            }),
            transport: cx.new(|cx| TransportBar::new(models.clone(), zoom.clone(), cx)),
            models,
            zoom,
            height: 44.0,
            corner: std::cell::Cell::default(),
        }
    }

    fn picture(&self, area: (f64, f64), scale: f64, cx: &App) -> Option<Rect> {
        let board = self.models.session.read(cx).kept_board()?;
        let canvas = &board.project.canvas;
        let inset = f64::from(INSET) * 2.0;
        let room = ((area.0 - inset).max(1.0), (area.1 - inset).max(1.0));
        let fit = (room.0 / canvas.width).min(room.1 / canvas.height);
        let factor = self.zoom.read(cx).map_or(fit, |zoom| zoom / scale);
        let (w, h) = (canvas.width * factor, canvas.height * factor);
        Some(Rect {
            x: (area.0 - w) / 2.0,
            y: (area.1 - h) / 2.0,
            w,
            h,
        })
    }

    /// Where the player's view starts in the window.
    #[cfg(feature = "driver")]
    pub fn corner(&self) -> Option<(f64, f64)> {
        self.corner.get()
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
        let pixels = |points: f64| (points * scale).round();
        self.models.transport.read(cx).set_view(View {
            layer: (pixels(area.0) as u32, pixels(area.1) as u32),
            picture: Rect {
                x: pixels(picture.x),
                y: pixels(picture.y),
                w: pixels(picture.w),
                h: pixels(picture.h),
            },
        });
    }
}

fn open(
    models: &Models,
    view: WindowView,
    window: &mut Window,
    cx: &mut App,
) -> Result<(NativeView, Box<dyn ViewerView>), String> {
    let viewer = models.host.open_viewer(view)?;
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
            .map(|problem| words(problem, theme::BODY, theme::TEXT_2).p(px(24.0)));
        let height = self.height;
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::STAGE)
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
            .child(div().relative().flex_none().h(px(height)).child(kept(
                &self.transport,
                filling(),
                window,
            )))
    }
}

/// Over the picture: it takes the pointer, so nothing reaches the player's view.
struct Overlay {
    models: Models,
    toasts: Entity<Toasts>,
}

impl Render for Overlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let before = self.models.desk.read(cx).compared.is_some().then(|| {
            div()
                .absolute()
                .top(px(12.0))
                .left(px(12.0))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(theme::RADIUS_CONTROL)
                .bg(theme::faded(0x000000, 0.6))
                .child(words("Before", theme::SMALL, theme::TEXT))
        });
        let over = div()
            .id("viewer-overlay")
            .size_full()
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| go_home(window, cx))
            .children(before)
            .child(self.toasts.clone());
        super::takes_files(over, &self.models)
    }
}

struct TransportBar {
    models: Models,
    zoom: Entity<Option<f64>>,
    typing: Option<Entity<InputState>>,
}

impl TransportBar {
    fn new(models: Models, zoom: Entity<Option<f64>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.transport, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&zoom, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            zoom,
            typing: None,
        }
    }

    fn type_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let transport = self.models.transport.read(cx);
        let now = timecode_text(transport.frame(), transport.fps());
        let input = cx.new(|cx| InputState::new(window, cx).default_value(now));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            let goes = matches!(event, InputEvent::PressEnter { .. });
            if !(goes || matches!(event, InputEvent::Blur)) || this.typing.take().is_none() {
                return;
            }
            cx.notify();
            if goes {
                go_home(window, cx);
                let text = input.read(cx).value();
                this.models.transport.update(cx, |transport, cx| {
                    if let Some(frame) = typed_time(&text, transport.fps()) {
                        transport.seek(frame, cx);
                    }
                });
            }
        })
        .detach();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.typing = Some(input);
        cx.notify();
    }

    fn time(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if let Some(input) = &self.typing {
            return div()
                .w(px(108.0))
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.typing = None;
                        go_home(window, cx);
                        cx.notify();
                    }
                }))
                .child(TextField::new("Time", input))
                .into_any_element();
        }
        let transport = self.models.transport.read(cx);
        let time = timecode_text(transport.frame(), transport.fps());
        let zeros = leading_zeros(&time);
        let (quiet, loud) = time.split_at(zeros);
        div()
            .id("time")
            .role(Role::Button)
            .aria_label("Time")
            .aria_value(time.clone())
            .tab_index(0)
            .flex()
            .px(px(4.0))
            .mx(px(-4.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_text()
            .focus_visible(ring)
            .hover(|style| style.bg(theme::HOVER))
            .type_size(theme::BODY)
            .figures()
            .on_click(cx.listener(|this, _, window, cx| this.type_time(window, cx)))
            .child(div().text_color(theme::DISABLED).child(quiet.to_string()))
            .child(div().text_color(theme::TEXT).child(loud.to_string()))
            .into_any_element()
    }

    fn controls(&self, cx: &App) -> impl IntoElement + use<> {
        let transport = self.models.transport.read(cx);
        let (is_playing, rate) = (transport.is_playing(), transport.rate());
        let (back, next, play) = (
            self.models.clone(),
            self.models.clone(),
            self.models.clone(),
        );
        let (face, name) = match is_playing {
            true => (Icon::Pause, "Pause"),
            false => (Icon::Play, "Play"),
        };
        let speed = (is_playing && rate != 1.0).then(|| {
            words(crate::number::speed(rate), theme::SMALL, theme::TEXT_2)
                .absolute()
                .left(px(96.0))
        });
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(
                Button::icon("previous-edit", Icon::PreviousEdit, "Previous edit")
                    .key("↑")
                    .on_press(move |_, _, cx| seek_edit(&back, false, cx)),
            )
            .child(
                Button::icon("play", face, name)
                    .key("Space")
                    .icon_size(14.0)
                    .height(30.0)
                    .round()
                    .filled()
                    .colour(theme::TEXT)
                    .on_press(move |_, window, cx| run(Command::Play, &play, window, cx)),
            )
            .child(
                Button::icon("next-edit", Icon::NextEdit, "Next edit")
                    .key("↓")
                    .on_press(move |_, _, cx| seek_edit(&next, true, cx)),
            )
            .children(speed)
    }

    fn zoom_menu(&self, cx: &App) -> Button {
        let zoom = *self.zoom.read(cx);
        let name = |zoom: Option<f64>| match zoom {
            None => "Fit".to_string(),
            Some(zoom) => crate::number::percent(zoom),
        };
        let choice = self.zoom.clone();
        Button::quiet("zoom-menu", name(zoom))
            .named("Preview size")
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .chevron()
            .on_press(move |press, window, cx| {
                let entries = [None, Some(0.5), Some(1.0), Some(2.0)].map(|it| {
                    let choice = choice.clone();
                    Item::new(name(it), move |_, cx| {
                        choice.update(cx, |zoom, cx| {
                            *zoom = it;
                            cx.notify();
                        });
                    })
                    .checked(it == zoom)
                    .into()
                });
                Popups::menu_above_right(press, entries.into(), window, cx);
            })
    }
}

impl Render for TransportBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_waiting = self.models.transport.read(cx).is_waiting();
        div()
            .id("transport")
            .role(Role::Toolbar)
            .aria_label("Playback")
            .size_full()
            .flex()
            .items_center()
            .px(px(16.0))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.time(cx))
                    .children(is_waiting.then(|| words("Loading", theme::SMALL, theme::TEXT_3))),
            )
            .child(self.controls(cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(self.zoom_menu(cx))
                    .child(
                        Button::icon("full-screen", Icon::FullScreen, "Full screen")
                            .disabled(Some(LATER)),
                    )
                    .mr(px(-8.0)),
            )
    }
}
