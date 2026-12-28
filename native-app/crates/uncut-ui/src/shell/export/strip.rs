//! The film in small under the picture, with handles for the part to export.

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, DispatchPhase, HitboxBehavior,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _, Pixels, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, canvas, div, img, px,
};

use super::choices::RangeKind;
use super::{ExportSheet, PICTURE};
use crate::number::timecode_text;
use crate::parts::ring;
use crate::theme;

const HEIGHT: f32 = 28.0;
const HANDLE: f32 = 7.0;
const TILES: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    In,
    Out,
    /// The frame of the picture.
    Line,
}

/// A handle that is dragged, where the pointer took it and where it was then.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    handle: Handle,
    from: Pixels,
    frame: f64,
}

fn frame_under(area: Bounds<Pixels>, x: Pixels, end: f64) -> f64 {
    f64::from((x - area.left()) / area.size.width) * end
}

impl ExportSheet {
    /// The main track's picture at a frame.
    pub fn frame_at(
        &self,
        frame: f64,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<std::sync::Arc<gpui::RenderImage>> {
        let board = self.models.session.read(cx).kept_board()?;
        let clips = &board.lanes[board.main()?].clips;
        let clip = clips.iter().find(|clip| clip.holds(frame));
        let clip = clip.or(clips.last())?;
        let media = clip.media.as_ref()?.id.clone();
        let seconds = (clip.source_in + (frame - clip.start).max(0.0)) / board.fps;
        self.models.pictures.update(cx, |pictures, cx| {
            pictures.frame(&media, seconds, height as u32 * 2, cx)
        })
    }

    fn x_of(&self, frame: f64) -> f32 {
        (frame / self.film.end.max(1.0)) as f32 * PICTURE.0
    }

    /// Moves a handle, which makes the range one of its own.
    fn move_to(&mut self, handle: Handle, frame: f64, cx: &mut Context<Self>) {
        let end = self.film.end;
        let frame = frame.round().clamp(0.0, end);
        let (_, (from, to)) = self.choices.span(&self.film);
        let custom = match handle {
            Handle::In => (frame.min(to - 1.0).max(0.0), to),
            Handle::Out => (from, frame.max(from + 1.0)),
            Handle::Line => (from, to),
        };
        self.shown = frame.min(end - 1.0).max(0.0);
        if handle != Handle::Line {
            self.choices.range = RangeKind::Custom;
            self.choices.custom = custom;
            self.problem = None;
        }
        self.refresh(cx);
        cx.notify();
    }

    fn handle(&self, handle: Handle, cx: &mut Context<Self>) -> AnyElement {
        let (_, (from, to)) = self.choices.span(&self.film);
        let (id, name, frame, left) = match handle {
            Handle::Out => ("out-handle", "End", to, self.x_of(to) - HANDLE),
            _ => ("in-handle", "Start", from, self.x_of(from)),
        };
        let fps = self.film.fps;
        div()
            .id(id)
            .role(Role::Slider)
            .aria_label(name)
            .aria_value(timecode_text(frame, fps))
            .aria_numeric_value(frame)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(self.film.end)
            .tab_index(0)
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(left))
            .w(px(HANDLE))
            .bg(theme::ACCENT)
            .rounded(px(2.0))
            .cursor(CursorStyle::ResizeLeftRight)
            .focus_visible(ring)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let by = match event.keystroke.modifiers.shift {
                    true => fps.round(),
                    false => 1.0,
                };
                let by = match event.keystroke.key.as_str() {
                    "left" | "down" => -by,
                    "right" | "up" => by,
                    _ => return,
                };
                cx.stop_propagation();
                this.move_to(handle, frame + by, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.held = Some(Held {
                        handle,
                        from: event.position.x,
                        frame,
                    });
                }),
            )
            .into_any_element()
    }

    fn follow_pointer(&self, cx: &mut Context<Self>) -> gpui::Canvas<gpui::Hitbox> {
        let this = cx.entity();
        canvas(
            |area, window, _| window.insert_hitbox(area, HitboxBehavior::Normal),
            move |area, hitbox, window, _| {
                let pressed = this.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let is_here = phase == DispatchPhase::Bubble && hitbox.is_hovered(window);
                    if is_here && event.button == MouseButton::Left {
                        window.prevent_default();
                        pressed.update(cx, |this, cx| {
                            let frame = frame_under(area, event.position.x, this.film.end);
                            this.held = Some(Held {
                                handle: Handle::Line,
                                from: event.position.x,
                                frame,
                            });
                            this.move_to(Handle::Line, frame, cx);
                        });
                    }
                });
                let moved = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    let held = moved.read(cx).held;
                    let Some(held) = held.filter(|_| phase == DispatchPhase::Capture) else {
                        return;
                    };
                    moved.update(cx, |this, cx| {
                        let by = (event.position.x - held.from) / area.size.width;
                        let frame = held.frame + f64::from(by) * this.film.end;
                        this.move_to(held.handle, frame, cx);
                    });
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && this.read(cx).held.is_some() {
                        this.update(cx, |this, _| this.held = None);
                    }
                });
            },
        )
    }

    pub fn strip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let width = PICTURE.0 / TILES as f32;
        let tiles: Vec<_> = (0..TILES)
            .map(|tile| {
                let frame = self.film.end * (tile as f64 + 0.5) / TILES as f64;
                let picture = self.frame_at(frame.floor(), HEIGHT, cx);
                let tile = div().flex().w(px(width)).h(px(HEIGHT)).bg(theme::RAISED);
                tile.children(picture.map(|picture| {
                    img(picture)
                        .w(px(width))
                        .h(px(HEIGHT))
                        .object_fit(ObjectFit::Cover)
                }))
            })
            .collect();
        let (_, (from, to)) = self.choices.span(&self.film);
        let (from, to) = (self.x_of(from), self.x_of(to));
        let shade = |left: f32, right: f32| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(left))
                .w(px((right - left).max(0.0)))
                .bg(theme::faded(0x0a0a0a, 0.7))
        };
        let frame = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(from))
            .w(px(to - from))
            .rounded(theme::RADIUS_CLIP)
            .border_2()
            .border_color(theme::ACCENT);
        let line = div()
            .absolute()
            .top(px(-3.0))
            .bottom(px(-3.0))
            .left(px(self.x_of(self.shown) - 1.0))
            .w(px(2.0))
            .rounded(px(1.0))
            .bg(theme::TEXT);
        div()
            .id("export-strip")
            .role(Role::Group)
            .aria_label("Part to export")
            .relative()
            .w(px(PICTURE.0))
            .h(px(HEIGHT))
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .overflow_hidden()
                    .rounded(theme::RADIUS_CLIP)
                    .children(tiles),
            )
            .child(shade(0.0, from))
            .child(shade(to, PICTURE.0))
            .child(frame)
            .child(line)
            .child(self.follow_pointer(cx).absolute().inset_0())
            .child(self.handle(Handle::In, cx))
            .child(self.handle(Handle::Out, cx))
    }
}
