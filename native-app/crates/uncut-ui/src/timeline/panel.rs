//! The parts of the timeline put together, and its scrollbar.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AppContext as _, Bounds, Context, DispatchPhase, Entity, HitboxBehavior, IntoElement,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Render, Styled as _,
    Window, canvas, div, fill, point, px, size,
};

use super::edit_bar::EditBar;
use super::heads::{HEADS, Heads};
use super::lanes::Lanes;
use super::ruler::{RULER, Ruler, StillPlayhead};
use crate::desk::Models;
use crate::layout::EDIT_BAR;
use crate::parts::{filling, kept};
use crate::theme;

pub struct TimelinePanel {
    models: Models,
    bar: Entity<EditBar>,
    ruler: Entity<Ruler>,
    heads: Entity<Heads>,
    pub lanes: Entity<Lanes>,
    playhead: Entity<StillPlayhead>,
    scroll: Entity<ScrollMap>,
}

impl TimelinePanel {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        Self {
            bar: cx.new(|cx| EditBar::new(models.clone(), cx)),
            ruler: cx.new(|cx| Ruler::new(models.clone(), cx)),
            heads: cx.new(|cx| Heads::new(models.clone(), cx)),
            lanes: cx.new(|cx| Lanes::new(models.clone(), cx)),
            playhead: cx.new(|cx| StillPlayhead::new(models.clone(), cx)),
            scroll: cx.new(|cx| ScrollMap::new(models.clone(), cx)),
            models,
        }
    }

    /// Tells the stage how much of the lanes shows.
    fn measure(&self) -> impl IntoElement + use<> {
        let models = self.models.clone();
        canvas(
            move |bounds: Bounds<Pixels>, _, cx| {
                let (width, height) = (bounds.size.width.into(), bounds.size.height.into());
                let board = models.session.read(cx).kept_board();
                models.stage.update(cx, |stage, cx| {
                    stage.set_size(width, height, cx);
                    if let Some(board) = board {
                        let lanes = stage.rows(&board).total();
                        stage.settle(lanes);
                    }
                });
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

impl Render for TimelinePanel {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let left =
            div()
                .flex_none()
                .w(px(HEADS))
                .flex()
                .flex_col()
                .bg(theme::PANEL)
                .child(
                    div()
                        .flex_none()
                        .h(px(RULER))
                        .border_b_1()
                        .border_r_1()
                        .border_color(theme::HAIRLINE),
                )
                .child(div().relative().flex_1().min_h_0().child(kept(
                    &self.heads,
                    filling(),
                    window,
                )));
        let ruler = div()
            .relative()
            .flex_none()
            .h(px(RULER))
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::HAIRLINE)
            .child(kept(&self.ruler, filling(), window));
        let lanes = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(self.measure())
            .child(kept(&self.lanes, filling(), window))
            .child(kept(&self.scroll, filling().top_auto().h(px(10.0)), window));
        let right = div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(ruler)
            .child(lanes)
            .child(kept(&self.playhead, filling(), window));
        let bar =
            div()
                .relative()
                .flex_none()
                .h(px(EDIT_BAR))
                .child(kept(&self.bar, filling(), window));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(div().flex_1().min_h_0().flex().child(left).child(right))
    }
}

/// The scrollbar along the lower edge, with the main track's clips as marks.
struct ScrollMap {
    models: Models,
    /// Where on the thumb it is held.
    held: Rc<Cell<Option<f32>>>,
}

impl ScrollMap {
    fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.stage, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            held: Rc::default(),
        }
    }
}

impl Render for ScrollMap {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let stage = self.models.stage.read(cx);
        let scale = stage.scale();
        let view = f64::from(stage.width);
        let board = self.models.session.read(cx).kept_board();
        let end = board.as_ref().map_or(0.0, |board| board.end);
        let whole = (end * scale.per_frame).max(scale.scroll + view);
        if whole <= view + 1.0 || view <= 0.0 {
            return div().into_any_element();
        }
        let marks: Vec<(f64, f64)> = board
            .iter()
            .flat_map(|board| board.main().map(|main| &board.lanes[main].clips))
            .flatten()
            .map(|clip| {
                (
                    clip.start * scale.per_frame / whole,
                    clip.duration * scale.per_frame / whole,
                )
            })
            .collect();
        let (from, part) = (scale.scroll / whole, view / whole);
        let (held, stage) = (self.held.clone(), self.models.stage.clone());
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::BlockMouse),
            move |area, hitbox, window, _| {
                let width = area.size.width;
                let bar = |x: f64, w: f64, top: f32, height: f32| {
                    Bounds::new(
                        point(area.left() + width * x as f32, area.top() + px(top)),
                        size(width * w as f32, px(height)),
                    )
                };
                for (x, w) in &marks {
                    let mark = bar(*x, *w * 0.94, 5.0, 2.0);
                    window.paint_quad(fill(mark, theme::faded(0xffffff, 0.08)));
                }
                let thumb = bar(from, part, 3.0, 6.0);
                window.paint_quad(fill(thumb, theme::faded(0xffffff, 0.22)).corner_radii(px(3.0)));
                let (pressed, moved) = (held.clone(), held.clone());
                let here = hitbox.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && here.is_hovered(window) {
                        window.prevent_default();
                        cx.stop_propagation();
                        let inside = f32::from(event.position.x - thumb.left());
                        let middle = f32::from(thumb.size.width) / 2.0;
                        let on_it = (0.0..=middle * 2.0).contains(&inside);
                        pressed.set(Some(if on_it { inside } else { middle }));
                    }
                });
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if let (DispatchPhase::Capture, Some(inside)) = (phase, moved.get()) {
                        let x = f32::from(event.position.x - area.left()) - inside;
                        let scroll = f64::from(x) / f64::from(f32::from(width)) * whole;
                        stage.update(cx, |stage, cx| stage.scroll_to(scroll, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| held.set(None));
            },
        )
        .size_full()
        .into_any_element()
    }
}
