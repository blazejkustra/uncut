//! A picture of the window. GPUI draws its own part, and the two layers it doesn't know, the
//! player's picture and the playhead, are added where macOS shows them.

use gpui::{Context, Window};
use image::{Rgba, RgbaImage};

use crate::host::{Pixels, Rect};
use crate::shell::Shell;
use crate::theme;

pub fn of(
    shell: &Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Result<RgbaImage, String> {
    let drawn = drawn(window)?;
    let scale = f64::from(window.scale_factor());
    let mut whole = ground(&drawn);
    let transport = shell.models.transport.read(cx);
    if shell.is_open(cx)
        && let Some(picture) = transport.player().last_picture()
        && let Some((x, y)) = shell.viewer_corner(cx)
    {
        let (x, y) = ((x * scale).round() as i64, (y * scale).round() as i64);
        lay(&mut whole, picture, x, y);
    }
    over(&mut whole, &drawn, 0, 0);
    let is_covered = shell.models.popups.read(cx).is_open();
    if let Some((origin, per_frame, clip)) = transport.place().filter(|_| !is_covered) {
        let x = origin + transport.frame() * per_frame;
        playhead(&mut whole, x, clip, scale);
    }
    Ok(whole)
}

/// Of a window that GPUI draws alone.
pub fn plain(window: &mut Window) -> Result<RgbaImage, String> {
    let drawn = drawn(window)?;
    let mut whole = ground(&drawn);
    over(&mut whole, &drawn, 0, 0);
    Ok(whole)
}

fn drawn(window: &mut Window) -> Result<RgbaImage, String> {
    window.render_to_image().map_err(|error| error.to_string())
}

fn ground(drawn: &RgbaImage) -> RgbaImage {
    let stage = theme::STAGE;
    let [r, g, b] = [stage.r, stage.g, stage.b].map(|part| (part * 255.0).round() as u8);
    RgbaImage::from_pixel(drawn.width(), drawn.height(), Rgba([r, g, b, 255]))
}

fn lay(whole: &mut RgbaImage, picture: Pixels, x: i64, y: i64) {
    let bytes = std::sync::Arc::unwrap_or_clone(picture.bytes);
    if let Some(picture) = RgbaImage::from_raw(picture.width, picture.height, bytes) {
        over(whole, &picture, x, y);
    }
}

/// Lays a picture whose colours are already multiplied with their alpha. What is below stays
/// opaque.
fn over(whole: &mut RgbaImage, layer: &RgbaImage, x: i64, y: i64) {
    let (width, height) = (i64::from(whole.width()), i64::from(whole.height()));
    for (column, row, above) in layer.enumerate_pixels() {
        let (column, row) = (x + i64::from(column), y + i64::from(row));
        if !(0..width).contains(&column) || !(0..height).contains(&row) {
            continue;
        }
        let under = whole.get_pixel_mut(column as u32, row as u32);
        let rest = 255 - u16::from(above.0[3]);
        for part in 0..3 {
            let below = u16::from(under.0[part]) * rest / 255;
            under.0[part] = (u16::from(above.0[part]) + below).min(255) as u8;
        }
    }
}

/// The same shape as the layer's: a cap 11 points wide on a line of one point.
fn playhead(whole: &mut RgbaImage, x: f64, clip: Rect, scale: f64) {
    if x < clip.x || x > clip.x + clip.w {
        return;
    }
    let middle = x + 0.5;
    let width = whole.width();
    let mut fill = |left: f64, right: f64, row: u32| {
        let columns = (left * scale).round() as u32..(right * scale).round() as u32;
        for column in columns.filter(|column| *column < width) {
            whole.put_pixel(column, row, Rgba([255; 4]));
        }
    };
    let rows = (clip.y * scale) as u32..((clip.y + clip.h) * scale) as u32;
    for row in rows {
        let down = f64::from(row) / scale - clip.y;
        let half = (12.0 - down).clamp(0.0, 6.0) / 6.0 * 5.5;
        let half = half.max(0.5);
        fill(middle - half, middle + half, row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_with_clear_pixels_leaves_the_window_opaque() {
        let mut whole = RgbaImage::from_pixel(3, 1, Rgba([10, 10, 10, 255]));
        let mut layer = RgbaImage::from_pixel(2, 1, Rgba([200, 100, 50, 255]));
        layer.put_pixel(1, 0, Rgba([100, 50, 25, 128]));
        over(&mut whole, &layer, 1, 0);
        let pixels: Vec<_> = whole.pixels().map(|pixel| pixel.0).collect();
        assert_eq!(
            pixels,
            [[10, 10, 10, 255], [200, 100, 50, 255], [104, 54, 29, 255]]
        );
        let sheet = RgbaImage::from_pixel(3, 1, Rgba([22, 22, 22, 255]));
        over(&mut whole, &sheet, 0, 0);
        assert!(whole.pixels().all(|pixel| pixel.0 == [22, 22, 22, 255]));
    }
}
