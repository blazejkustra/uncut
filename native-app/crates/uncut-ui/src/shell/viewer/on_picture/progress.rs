//! On the box of a clip: how far looking at its footage is, while its picture lacks what comes of
//! it.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, point, px,
};

use super::OnPicture;
use super::shape::Shape;
use crate::assets::Icon;
use crate::parts::{Look as _, icon, words};
use crate::seen::Told;
use crate::theme;

/// From the corner of the box, and between two lines of one.
const INSIDE: f32 = 8.0;
const LINE: f32 = 26.0;

impl OnPicture {
    pub(super) fn progress(&mut self, cx: &App) -> Vec<AnyElement> {
        if self.is_off(cx) || self.models.transport.read(cx).is_playing() {
            return Vec::new();
        }
        let board = self.models.session.read(cx).kept_board();
        let Some((sight, board)) = self.sight(cx).zip(board) else {
            return Vec::new();
        };
        let seen = self.models.seen.read(cx);
        let viewer = self.viewer.get();
        let mut lines = Vec::new();
        for outline in self.outlines(cx) {
            let Some(clip) = board.clip(&outline.item) else {
                continue;
            };
            let corner = Shape::from(outline).bounds();
            let corner = sight.in_window((corner.x.max(0.0), corner.y.max(0.0))) - viewer.origin;
            for (row, told) in seen.told_of(&clip.item).into_iter().enumerate() {
                let down = INSIDE + LINE * row as f32;
                let at = corner + point(px(INSIDE), px(down));
                lines.push(line(&told).left(at.x).top(at.y).into_any_element());
            }
        }
        lines
    }
}

fn line(told: &Told) -> gpui::Stateful<gpui::Div> {
    let sign = told
        .has_failed
        .then(|| icon(Icon::Warning, 12.0, theme::WARNING));
    div()
        .id(told.text.clone())
        .role(Role::Status)
        .aria_label(told.text.clone())
        .absolute()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::faded(0x000000, 0.72))
        .flex()
        .items_center()
        .gap(px(4.0))
        .children(sign)
        .child(words(told.text.clone(), theme::SMALL, theme::TEXT).figures())
}
