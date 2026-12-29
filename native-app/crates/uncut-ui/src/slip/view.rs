//! The slip view as it lies in the viewer: what it is about, the two frames, the strip and Done.

use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{Place, Slip};
use crate::assets::Icon;
use crate::number;
use crate::parts::{Button, Look as _, words};
use crate::theme;

const ZOOM_STEP: f64 = 1.6;
/// The hint about the keys shows from this width.
const HINT_FROM: f32 = 640.0;

impl Slip {
    fn head(&self, place: &Place, fps: f64) -> impl IntoElement + use<> {
        let opened = self.opened.as_ref();
        let name = opened.map(|opened| opened.name.clone()).unwrap_or_default();
        let offset = opened.map_or(0.0, |opened| opened.moves.offset);
        let at = |frame: f64| number::timecode_text(frame, fps);
        let span = place.span;
        let times = format!("{} to {}", at(span.start), at(span.start + span.length));
        let moved = match offset {
            0.0 => "As on the timeline".to_string(),
            by if by.abs() == 1.0 => format!("{} frame", number::whole_change(by)),
            by => format!("{} frames", number::whole_change(by)),
        };
        let told = format!("{times}, {moved}");
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .child(
                words(format!("Slip {name}"), theme::BODY, theme::TEXT)
                    .font_weight(theme::MEDIUM)
                    .min_w_0()
                    .truncate(),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("slip-times")
                    .role(Role::Status)
                    .aria_label(told)
                    .flex()
                    .flex_none()
                    .gap(px(12.0))
                    .figures()
                    .child(words(times, theme::SMALL, theme::TEXT_2))
                    .child(words(moved, theme::SMALL, theme::TEXT)),
            )
    }

    fn zooms(&self, place: &Place, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.opened.as_ref().and_then(|opened| opened.look);
        let shows_all = look.is_none_or(|look| look.visible >= place.span.total);
        let whole = shows_all.then_some("All of it shows");
        let zoom = |factor: f64| {
            let this = cx.entity();
            move |_: &crate::parts::Press, _: &mut Window, cx: &mut gpui::App| {
                this.update(cx, |this, cx| {
                    this.change_look(|look, place| look.zoom_window(place.span, factor), cx);
                });
            }
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.0))
            .child(
                Button::icon("slip-zoom-out", Icon::Minus, "Zoom out")
                    .disabled(whole)
                    .on_press(zoom(ZOOM_STEP)),
            )
            .child(
                Button::icon("slip-zoom-in", Icon::Plus, "Zoom in").on_press(zoom(1.0 / ZOOM_STEP)),
            )
            .child(
                Button::quiet("slip-fit", "Fit")
                    .named("Show all of the media")
                    .size(theme::SMALL)
                    .colour(theme::TEXT_2)
                    .disabled(whole)
                    .on_press(zoom(f64::INFINITY)),
            )
    }

    fn foot(&self, place: &Place, room: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let hint = match &place.problem {
            Some(problem) => Some((problem.clone(), theme::WARNING)),
            None => (room >= HINT_FROM).then_some((
                "Drag the window, or press ← and → for one frame".into(),
                theme::TEXT_3,
            )),
        };
        let hint = hint.map(|(text, colour)| {
            words(text.clone(), theme::SMALL, colour)
                .id("slip-hint")
                .role(Role::Status)
                .aria_label(text)
                .min_w_0()
                .truncate()
        });
        let has_moves = self.opened.as_ref().is_some_and(|it| it.moves.has_any());
        let (left, done) = (cx.entity(), cx.entity());
        let nothing_new = match &place.problem {
            Some(_) => Some("This clip can't slip"),
            None => (!has_moves).then_some("Nothing moved yet"),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .child(self.zooms(place, cx))
            .child(div().flex().flex_1().min_w_0().px(px(6.0)).children(hint))
            .child(
                Button::secondary("slip-cancel", "Cancel")
                    .key("Esc")
                    .on_press(move |_, _, cx| left.update(cx, |this, cx| this.close(cx))),
            )
            .child(
                Button::primary("slip-done", "Done")
                    .key("↩")
                    .disabled(nothing_new)
                    .on_press(move |_, window, cx| {
                        done.update(cx, |this, cx| this.done(window, cx));
                    }),
            )
    }
}

impl Render for Slip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (Some(place), Some(board)) = (self.place(cx), self.board(cx)) else {
            return div().into_any_element();
        };
        let room = f32::from(window.viewport_size().width) * 0.5;
        let stills = self.stills.read(cx).shown().map(|shown| shown.pair());
        let head = self.head(&place, board.fps);
        let strip = self.strip(&place, cx);
        let foot = self.foot(&place, room, cx);
        div()
            .id("slip-view")
            .role(Role::Dialog)
            .aria_label("Slip")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .bg(theme::STAGE)
            .child(head)
            .child(div().flex().flex_1().min_h_0().children(stills))
            .child(strip)
            .child(foot)
            .into_any_element()
    }
}
