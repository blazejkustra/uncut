//! A sound drawn as bars, the part that was heard in the accent.

use gpui::{IntoElement, Styled as _, bounds, canvas, fill, point, px, size};

use crate::sounds::Outline;
use crate::theme;

pub const HEIGHT: f32 = 16.0;
const LEAST: f32 = 0.1;
const GAP: f32 = 1.0;

pub fn wave(outline: Outline, heard: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |area, (), window, _| {
            let count = outline.len().max(1) as f32;
            let step = f32::from(area.size.width) / count;
            for (index, loud) in outline.iter().enumerate() {
                let is_heard = (index as f32) / count < heard;
                let colour = match is_heard {
                    true => theme::ACCENT,
                    false => theme::faded(0xffffff, 0.22),
                };
                let height = loud.clamp(LEAST, 1.0) * HEIGHT;
                let place = bounds(
                    area.origin + point(px(index as f32 * step), px((HEIGHT - height) / 2.0)),
                    size(px((step - GAP).max(1.0)), px(height)),
                );
                window.paint_quad(fill(place, colour).corner_radii(px(1.0)));
            }
        },
    )
    .w_full()
    .h(px(HEIGHT))
}
