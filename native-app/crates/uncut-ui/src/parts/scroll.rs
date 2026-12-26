use gpui::{Bounds, IntoElement, ScrollHandle, Styled as _, canvas, fill, point, px, size};

use crate::theme;

/// A thin thumb over the right edge of a list that doesn't fit.
pub fn scrollbar(handle: &ScrollHandle) -> impl IntoElement + use<> {
    let handle = handle.clone();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let rest = handle.max_offset().y;
            if rest <= px(0.0) {
                return;
            }
            let view = bounds.size.height;
            let length = (view * (view / (view + rest))).max(px(24.0));
            let top = (view - length) * (-handle.offset().y / rest);
            let thumb = Bounds::new(
                point(bounds.right() - px(8.0), bounds.top() + top),
                size(px(6.0), length),
            );
            window.paint_quad(fill(thumb, theme::faded(0xffffff, 0.14)).corner_radii(px(3.0)));
        },
    )
    .absolute()
    .inset_0()
}
