//! The ruler, and the playhead for the times when the window's own layers lie over it.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AccessibleAction, App, Bounds, Context, CursorStyle, DispatchPhase, Hitbox, HitboxBehavior,
    InteractiveElement as _, IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, PathBuilder, Pixels, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, point, px, size,
};

use super::geometry::{Marks, Scale};
use super::heard::beats_at;
use super::lanes::CAP_ABOVE;
use super::paint::{paint_line, shaped};
use super::plan::pull;
use crate::desk::Models;
use crate::menus::{On, ruler_menu};
use crate::number::{clock, timecode_text};
use crate::parts::{Popups, go_home, ring};
use crate::theme;

pub const RULER: f32 = 24.0;

#[derive(Clone, Copy, PartialEq)]
enum Held {
    Playhead,
    /// Marks In to Out from this frame.
    Marks(f64),
}

pub struct Ruler {
    models: Models,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    held: Option<Held>,
    /// The label the playhead's cap hides.
    hidden: Option<i64>,
}

impl Ruler {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.stage, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.transport, |this, _, cx| {
            let hidden = this.hidden_label(cx);
            if hidden != this.hidden {
                this.hidden = hidden;
                cx.notify();
            }
        })
        .detach();
        Self {
            models,
            bounds: Rc::default(),
            held: None,
            hidden: None,
        }
    }

    fn marks(&self, cx: &App) -> (Scale, Marks, f64) {
        let scale = self.models.stage.read(cx).scale();
        let fps = self.models.transport.read(cx).fps();
        (scale, Marks::new(scale.per_frame, fps), fps)
    }

    /// The cap covers what lies up to 34 points right of a mark.
    fn hidden_label(&self, cx: &App) -> Option<i64> {
        let (scale, marks, _) = self.marks(cx);
        let frame = self.models.transport.read(cx).frame();
        let index = (frame / marks.label).floor();
        let inside = (frame - index * marks.label) * scale.per_frame;
        (inside < 34.0).then_some(index as i64)
    }

    fn frame_at(&self, x: Pixels, modifiers: &Modifiers, cx: &App) -> f64 {
        let scale = self.models.stage.read(cx).scale();
        let frame = scale.frame((x - self.bounds.get().left()).into()).round();
        let stage = self.models.stage.read(cx);
        let board = self.models.session.read(cx).kept_board();
        let Some(board) = board.filter(|_| stage.snapping && !modifiers.platform) else {
            return frame;
        };
        let threshold = pull(scale.per_frame);
        let beats = self.models.analyses.read(cx).beats();
        let beats = beats_at(beats, scale.per_frame);
        let desk = board.desk();
        desk.snap_playhead(frame, Some(&beats), threshold).frame
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        go_home(window, cx);
        let frame = self.frame_at(event.position.x, &event.modifiers, cx);
        self.held = Some(match event.modifiers.shift {
            true => Held::Marks(frame),
            false => Held::Playhead,
        });
        self.follow(frame, cx);
    }

    fn follow(&mut self, frame: f64, cx: &mut Context<Self>) {
        match self.held {
            Some(Held::Playhead) => self
                .models
                .transport
                .update(cx, |transport, cx| transport.scrub(frame, cx)),
            Some(Held::Marks(from)) => self
                .models
                .stage
                .update(cx, |stage, cx| stage.set_marks(Some(from), Some(frame), cx)),
            None => {}
        }
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        if self.held.take() == Some(Held::Playhead) {
            let transport = &self.models.transport;
            transport.update(cx, |transport, cx| transport.end_scrub(cx));
        }
    }

    fn open_menu(&self, event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
        let scale = self.models.stage.read(cx).scale();
        let x = event.position.x - self.bounds.get().left();
        let on = On {
            frame: scale.frame(x.into()).round().max(0.0),
            ..On::here(&self.models, cx).at(event.position)
        };
        let entries = ruler_menu(on, &self.models, cx);
        Popups::menu_of("Ruler", event.position, entries, window, cx);
    }

    fn paint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (scale, marks, fps) = self.marks(cx);
        let width = f32::from(area.size.width);
        let first = (scale.frame(0.0) / marks.label).floor() as i64;
        let last = (scale.frame(width) / marks.label).ceil() as i64;
        let tick = |frame: f64, height: f32, alpha: f32, window: &mut Window| {
            let x = scale.x(frame).round();
            if (0.0..=width).contains(&x) {
                let at = point(area.left() + px(x), area.bottom() - px(height));
                let line = Bounds::new(at, size(px(1.0), px(height)));
                window.paint_quad(fill(line, theme::faded(0xffffff, alpha)));
            }
        };
        for index in first..=last {
            let frame = index as f64 * marks.label;
            tick(frame, 8.0, 0.3, window);
            for part in 1..marks.parts {
                let inside = marks.label * f64::from(part) / f64::from(marks.parts);
                tick(frame + inside, 4.0, 0.14, window);
            }
            if self.hidden == Some(index) {
                continue;
            }
            let text = label_text(frame, &marks, fps);
            let left = px(scale.x(frame).round() + 5.0);
            let line = shaped(&text.into(), 11.0, theme::MEDIUM, theme::TEXT_3, window);
            if left + line.width() <= area.size.width {
                paint_line(&line, area.origin + point(left, px(5.0)), window, cx);
            }
        }
        self.paint_marked(area, &scale, window, cx);
    }

    fn paint_marked(&self, area: Bounds<Pixels>, scale: &Scale, window: &mut Window, cx: &App) {
        let stage = self.models.stage.read(cx);
        if stage.mark_in.is_none() && stage.mark_out.is_none() {
            return;
        }
        let end = self.models.transport.read(cx).end();
        let left = scale.x(stage.mark_in.unwrap_or(0.0));
        let right = scale.x(stage.mark_out.unwrap_or(end));
        let bar = Bounds::new(
            point(area.left() + px(left), area.bottom() - px(3.0)),
            size(px((right - left).max(2.0)), px(3.0)),
        );
        window.paint_quad(fill(bar.intersect(&area), theme::ACCENT));
    }

    fn listen(&self, hitbox: Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let view = this.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
            view.update(cx, |this, cx| match event.button {
                MouseButton::Right => this.open_menu(event, window, cx),
                _ => this.press(event, window, cx),
            });
        });
        let view = this.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && view.read(cx).held.is_some() {
                view.update(cx, |this, cx| {
                    let frame = this.frame_at(event.position.x, &event.modifiers, cx);
                    this.follow(frame, cx);
                });
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && this.read(cx).held.is_some() {
                this.update(cx, |this, cx| this.release(cx));
            }
        });
    }
}

fn label_text(frame: f64, marks: &Marks, fps: f64) -> String {
    let whole = fps.round();
    if marks.in_frames && frame % whole != 0.0 {
        return format!("{} f", frame % whole);
    }
    let seconds = match marks.in_frames {
        true => frame / whole,
        false => frame / fps,
    };
    clock(seconds + 0.001)
}

impl Render for Ruler {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let transport = self.models.transport.read(cx);
        let (frame, end) = (transport.frame(), transport.end());
        let time = timecode_text(frame, transport.fps());
        let (view, stepped, back) = (cx.entity(), cx.entity(), cx.entity());
        let drawn = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                view.update(cx, |this, cx| {
                    this.bounds.set(bounds);
                    this.paint(bounds, window, cx);
                    this.listen(hitbox, window, cx);
                });
            },
        );
        div()
            .id("ruler")
            .role(Role::Slider)
            .aria_label("Playhead")
            .aria_value(time)
            .aria_numeric_value(frame)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(end)
            .on_a11y_action(AccessibleAction::Increment, move |_, _, cx| {
                stepped.read(cx).models.clone().step_frames(1.0, cx);
            })
            .on_a11y_action(AccessibleAction::Decrement, move |_, _, cx| {
                back.read(cx).models.clone().step_frames(-1.0, cx);
            })
            .tab_index(0)
            .focus_visible(ring)
            .size_full()
            .overflow_hidden()
            .cursor(CursorStyle::PointingHand)
            .child(drawn.size_full())
    }
}

/// Draws the playhead itself while a menu or a sheet lies over the timeline.
pub struct StillPlayhead {
    models: Models,
    is_drawn: bool,
}

impl StillPlayhead {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.popups, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.transport, |this, _, cx| {
            let is_other = this.models.transport.read(cx).shows_other();
            if this.is_drawn != is_other || is_other || this.models.popups.read(cx).is_open() {
                cx.notify();
            }
        })
        .detach();
        Self {
            models,
            is_drawn: false,
        }
    }
}

impl Render for StillPlayhead {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let transport = self.models.transport.read(cx);
        let skimmed = transport.skimmed();
        let is_drawn = transport.shows_other() || self.models.popups.read(cx).is_open();
        self.is_drawn = is_drawn;
        let scale = self.models.stage.read(cx).scale();
        let x = scale.x(transport.frame());
        let skimmed = skimmed.map(|frame| scale.x(frame));
        let line = canvas(
            |_, _, _| (),
            move |area, (), window, _| {
                if (0.0..=f32::from(area.size.width)).contains(&x) {
                    paint_playhead(area, x, window);
                }
                if let Some(x) = skimmed {
                    paint_skimmer(area, x, window);
                }
            },
        );
        div()
            .size_full()
            .children(is_drawn.then(|| line.size_full()))
    }
}

fn paint_skimmer(area: Bounds<Pixels>, x: f32, window: &mut Window) {
    let at = point(area.left() + px(x), area.top() + px(RULER));
    let line = Bounds::from_corners(at, point(at.x + px(1.0), area.bottom()));
    window.paint_quad(fill(line, theme::faded(0xffffff, 0.45)));
}

/// `area` is the ruler with the lanes below it.
pub fn paint_playhead(area: Bounds<Pixels>, x: f32, window: &mut Window) {
    let top = area.top() + px(RULER - CAP_ABOVE);
    let middle = area.left() + px(x + 0.5);
    let line = Bounds::from_corners(
        point(middle - px(0.5), top + px(9.0)),
        point(middle + px(0.5), area.bottom()),
    );
    window.paint_quad(fill(line, theme::WHITE));
    let mut cap = PathBuilder::fill();
    cap.move_to(point(middle - px(5.5), top));
    cap.line_to(point(middle + px(5.5), top));
    cap.line_to(point(middle + px(5.5), top + px(6.0)));
    cap.line_to(point(middle, top + px(12.0)));
    cap.line_to(point(middle - px(5.5), top + px(6.0)));
    cap.close();
    if let Ok(cap) = cap.build() {
        window.paint_path(cap, theme::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_count_seconds_and_frames_between_them() {
        let far = Marks::new(2.0, 30.0);
        assert_eq!(label_text(300.0, &far, 30.0), "0:10");
        let near = Marks::new(20.0, 30.0);
        assert!(near.in_frames);
        assert_eq!(label_text(35.0, &near, 30.0), "5 f");
        assert_eq!(label_text(60.0, &near, 30.0), "0:02");
        assert_eq!(label_text(299.7, &Marks::new(2.0, 29.97), 29.97), "0:10");
    }
}
