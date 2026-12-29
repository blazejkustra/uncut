//! The whole media in small, with its playhead and the marks as handles.

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, DispatchPhase, HitboxBehavior,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _, Pixels, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, canvas, div, img, px, relative,
};
use uncut_model::MediaKind;

use super::bar::SourceBar;
use super::picture::wave;
use crate::keymap::Command;
use crate::number::timecode_text;
use crate::parts::ring;
use crate::theme;

const HEIGHT: f32 = 28.0;
const HANDLE: f32 = 7.0;
const TILE: f32 = 50.0;
/// A press that moves less than this is a click, which moves the playhead and no handle.
const DRAGS_AFTER: f32 = 3.0;

/// What the pointer holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Playhead,
    In,
    Out,
}

impl Held {
    fn command(self) -> Command {
        match self {
            Self::Out => Command::MarkOut,
            _ => Command::MarkIn,
        }
    }
}

/// The pointer since it went down.
#[derive(Clone, Copy)]
pub struct Grip {
    held: Held,
    pressed_at: Pixels,
    is_drag: bool,
}

/// Where things are along the strip, from 0 to 1.
struct Parts {
    from: f32,
    to: f32,
    now: f32,
}

impl SourceBar {
    fn move_held(&mut self, held: Held, frame: f64, cx: &mut Context<Self>) {
        self.models
            .transport
            .update(cx, |transport, cx| match held {
                Held::Playhead => transport.seek_source(frame, true, cx),
                _ => transport.drag_source_mark(held.command(), frame, cx),
            });
    }

    /// The handle at a place, else the playhead.
    fn held_at(&self, x: f32, cx: &App) -> Held {
        let Some(Parts { from, to, .. }) = self.parts(cx) else {
            return Held::Playhead;
        };
        let (from, to) = (from * self.width, to * self.width);
        match x {
            x if (from..from + HANDLE).contains(&x) => Held::In,
            x if (to - HANDLE..=to).contains(&x) => Held::Out,
            _ => Held::Playhead,
        }
    }

    fn press(&mut self, area: Bounds<Pixels>, x: Pixels, frame: f64, cx: &mut Context<Self>) {
        self.grip = Some(Grip {
            held: self.held_at(f32::from(x - area.left()), cx),
            pressed_at: x,
            is_drag: false,
        });
        self.move_held(Held::Playhead, frame, cx);
    }

    fn drag(&mut self, x: Pixels, frame: f64, cx: &mut Context<Self>) {
        let Some(grip) = &mut self.grip else { return };
        grip.is_drag |= f32::from((x - grip.pressed_at).abs()) > DRAGS_AFTER;
        if grip.is_drag || grip.held == Held::Playhead {
            let held = grip.held;
            self.move_held(held, frame, cx);
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.grip.take().is_some() {
            self.models
                .transport
                .update(cx, |transport, cx| transport.end_scrub(cx));
        }
    }

    fn follow_pointer(&self, end: f64, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let frame_at = move |area: Bounds<Pixels>, x: Pixels| {
            (f64::from((x - area.left()) / area.size.width) * end).clamp(0.0, end)
        };
        canvas(
            {
                let this = this.clone();
                move |area, window, cx| {
                    let width = f32::from(area.size.width);
                    if this.read(cx).width != width {
                        let this = this.clone();
                        cx.defer(move |cx| {
                            this.update(cx, |this, cx| {
                                this.width = width;
                                cx.notify();
                            });
                        });
                    }
                    window.insert_hitbox(area, HitboxBehavior::Normal)
                }
            },
            move |area, hitbox, window, _| {
                let pressed = this.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let is_here = phase == DispatchPhase::Bubble && hitbox.is_hovered(window);
                    if is_here && event.button == MouseButton::Left {
                        window.prevent_default();
                        let x = event.position.x;
                        pressed.update(cx, |this, cx| {
                            this.press(area, x, frame_at(area, x), cx);
                        });
                    }
                });
                let moved = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && moved.read(cx).grip.is_some() {
                        let x = event.position.x;
                        moved.update(cx, |this, cx| this.drag(x, frame_at(area, x), cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        this.update(cx, |this, cx| this.let_go(cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    fn handle(&self, held: Held, frame: f64, end: f64, cx: &mut Context<Self>) -> AnyElement {
        let transport = self.models.transport.read(cx);
        let fps = transport.fps();
        let source = transport.source();
        let mark = source.and_then(|it| match held {
            Held::Out => it.mark_out,
            _ => it.mark_in,
        });
        let colour = match mark {
            Some(_) => theme::ACCENT,
            None => theme::faded(0xffffff, 0.4),
        };
        let (id, name, shift) = match held {
            Held::Out => ("source-out", "Out", -HANDLE),
            _ => ("source-in", "In", 0.0),
        };
        div()
            .id(id)
            .role(Role::Slider)
            .aria_label(name)
            .aria_value(timecode_text(frame, fps))
            .aria_numeric_value(frame)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(end)
            .tab_index(0)
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative((frame / end.max(1.0)) as f32))
            .ml(px(shift))
            .w(px(HANDLE))
            .bg(colour)
            .rounded(px(2.0))
            .cursor(CursorStyle::ResizeLeftRight)
            .focus_visible(ring)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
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
                this.move_held(held, (frame + by).clamp(0.0, end), cx);
                this.models
                    .transport
                    .update(cx, |transport, cx| transport.end_scrub(cx));
            }))
            .into_any_element()
    }

    /// Frames of a video, the wave of a sound.
    fn film(&self, now: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let transport = self.models.transport.read(cx);
        let source = transport.source()?;
        let (media, seconds) = (source.media.clone(), source.end / transport.fps());
        if media.kind == MediaKind::Audio {
            let pictures = self.models.pictures.clone();
            let peaks = pictures.update(cx, |pictures, cx| pictures.peaks(&media.id, cx))?;
            return Some(wave(peaks, seconds, now).into_any_element());
        }
        let tiles = (self.width / TILE).ceil().max(1.0) as usize;
        let pictures: Vec<_> = self.models.pictures.update(cx, |pictures, cx| {
            let place = |tile: usize| seconds * (tile as f64 + 0.5) / tiles as f64;
            (0..tiles)
                .map(|tile| pictures.frame(&media.id, place(tile), HEIGHT as u32 * 2, cx))
                .collect()
        });
        let tiles = pictures.into_iter().map(|picture| {
            let tile = div().flex().flex_1().min_w_0().h_full().overflow_hidden();
            tile.children(
                picture.map(|picture| img(picture).size_full().object_fit(ObjectFit::Cover)),
            )
        });
        Some(div().flex().size_full().children(tiles).into_any_element())
    }

    fn parts(&self, cx: &App) -> Option<Parts> {
        let transport = self.models.transport.read(cx);
        let source = transport.source()?;
        let part = |frame: f64| (frame / source.end.max(1.0)) as f32;
        let (from, to) = source.span();
        Some(Parts {
            from: part(from),
            to: part(to),
            now: part(transport.source_frame()),
        })
    }

    pub(super) fn strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Parts { from, to, now } = self.parts(cx)?;
        let source = self.models.transport.read(cx).source()?;
        let ((in_frame, out_frame), end) = (source.span(), source.end);
        let shade = |left: f32, width: f32| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(left))
                .w(relative(width.max(0.0)))
                .bg(theme::faded(0x0a0a0a, 0.7))
        };
        let line = div()
            .absolute()
            .top(px(-3.0))
            .bottom(px(-3.0))
            .left(relative(now))
            .ml(px(-1.0))
            .w(px(2.0))
            .rounded(px(1.0))
            .bg(theme::TEXT);
        let film = div()
            .size_full()
            .overflow_hidden()
            .rounded(theme::RADIUS_CLIP)
            .bg(theme::RAISED)
            .children(self.film(now, cx));
        let strip = div()
            .id("source-strip")
            .role(Role::Group)
            .aria_label("The whole media")
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(HEIGHT))
            .cursor_pointer()
            .child(film)
            .child(shade(0.0, from))
            .child(shade(to, 1.0 - to))
            .child(self.follow_pointer(end, cx))
            .child(self.handle(Held::In, in_frame, end, cx))
            .child(self.handle(Held::Out, out_frame, end, cx))
            .child(line);
        Some(strip.into_any_element())
    }
}
