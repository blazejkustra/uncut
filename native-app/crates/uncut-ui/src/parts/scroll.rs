use gpui::{
    Bounds, InteractiveElement as _, IntoElement, ListState, ParentElement as _, Pixels,
    ScrollHandle, Styled as _, Window, canvas, div, fill, linear_color_stop, linear_gradient,
    point, px, size,
};

use crate::theme;

/// The name of the group whose hover shows the thumb.
pub const SCROLLS: &str = "scrolls";
const FADE: f32 = 28.0;

fn paint_thumb(bounds: Bounds<Pixels>, rest: Pixels, down: Pixels, window: &mut Window) {
    if rest <= px(0.0) {
        return;
    }
    let view = bounds.size.height;
    let length = (view * (view / (view + rest))).max(px(24.0));
    let top = (view - length) * (down / rest).clamp(0.0, 1.0);
    let thumb = Bounds::new(
        point(bounds.right() - px(8.0), bounds.top() + top),
        size(px(6.0), length),
    );
    window.paint_quad(fill(thumb, theme::faded(0xffffff, 0.18)).corner_radii(px(3.0)));
}

/// Shows while the pointer is over the element with the group `SCROLLS`, as scrolling needs it
/// there.
fn over(thumb: impl IntoElement) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .opacity(0.0)
        .group_hover(SCROLLS, |style| style.opacity(1.0))
        .child(thumb)
}

/// A thin thumb over the right edge of a view that doesn't fit.
pub fn scrollbar(handle: &ScrollHandle) -> impl IntoElement + use<> {
    let handle = handle.clone();
    let paint = move |bounds, (), window: &mut Window, _: &mut gpui::App| {
        paint_thumb(bounds, handle.max_offset().y, -handle.offset().y, window);
    };
    over(canvas(|_, _, _| (), paint).size_full())
}

pub fn list_scrollbar(list: &ListState) -> impl IntoElement + use<> {
    let list = list.clone();
    let paint = move |bounds, (), window: &mut Window, _: &mut gpui::App| {
        let rest = list.max_offset_for_scrollbar().y;
        paint_thumb(
            bounds,
            rest,
            -list.scroll_px_offset_for_scrollbar().y,
            window,
        );
    };
    over(canvas(|_, _, _| (), paint).size_full())
}

/// What goes on under the lower edge fades into the ground.
pub fn bottom_fade(handle: &ScrollHandle, ground: gpui::Rgba) -> impl IntoElement + use<> {
    let handle = handle.clone();
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            let rest = handle.max_offset().y + handle.offset().y;
            if rest <= px(1.0) {
                return;
            }
            let height = px(FADE).min(rest);
            let place = Bounds::new(
                point(bounds.left(), bounds.bottom() - height),
                size(bounds.size.width, height),
            );
            let clear = gpui::Rgba { a: 0.0, ..ground };
            let fade = linear_gradient(
                180.0,
                linear_color_stop(clear, 0.0),
                linear_color_stop(ground, 1.0),
            );
            window.paint_quad(fill(place, fade));
        },
    )
    .absolute()
    .inset_0()
}
