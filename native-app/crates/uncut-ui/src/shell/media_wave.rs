//! The sound of a media over its tile, when the picture says nothing.

use gpui::{
    App, IntoElement, ParentElement as _, RenderImage, Styled as _, canvas, div, fill, point, px,
    relative, size,
};
use uncut_model::{Media, MediaKind};

use crate::desk::Models;
use crate::host::Peaks;
use crate::theme;

const STEP: f32 = 3.0;
const BAR: f32 = 1.5;
/// How much of the tile the loudest bar takes.
const TALLEST: f32 = 0.5;
/// A picture is looked at in this many places a side.
const PLACES: usize = 9;
const SAME: u8 = 12;

pub fn over(
    models: &Models,
    media: &Media,
    poster: Option<&RenderImage>,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let has_sound = media.kind == MediaKind::Audio
        || media
            .probe
            .as_ref()
            .is_some_and(|it| it.has_audio == Some(true));
    let says_nothing = media.kind == MediaKind::Audio || poster.is_some_and(is_flat);
    if !has_sound || !says_nothing {
        return None;
    }
    let pictures = &models.pictures;
    let peaks = pictures.update(cx, |pictures, cx| pictures.peaks(&media.id, cx))?;
    let drawn = canvas(
        |_, _, _| (),
        move |area, (), window, _| {
            let width = f32::from(area.size.width);
            let tall = f32::from(area.size.height) * TALLEST;
            let bars = heights(&peaks, (width / STEP) as usize);
            for (index, height) in bars.into_iter().enumerate() {
                let height = (height * tall).max(BAR);
                let left = index as f32 * STEP;
                let corner = point(area.left() + px(left), area.center().y - px(height / 2.0));
                let bar = gpui::bounds(corner, size(px(BAR), px(height)));
                window
                    .paint_quad(fill(bar, theme::faded(0xffffff, 0.6)).corner_radii(px(BAR / 2.0)));
            }
        },
    );
    Some(
        div()
            .absolute()
            .inset_0()
            .px(relative(0.08))
            .child(drawn.size_full()),
    )
}

/// How loud each part of the sound is, 1 for the loudest.
fn heights(peaks: &Peaks, count: usize) -> Vec<f32> {
    let values = &peaks.values;
    let part = |index: usize| {
        let from = index * values.len() / count;
        let to = ((index + 1) * values.len() / count).max(from + 1);
        let part = values.get(from..to).unwrap_or_default();
        part.iter().copied().map(f32::from).sum::<f32>() / part.len().max(1) as f32
    };
    let parts: Vec<f32> = (0..count).map(part).collect();
    let top = parts.iter().copied().fold(1.0, f32::max);
    parts.into_iter().map(|part| part / top).collect()
}

fn is_flat(picture: &RenderImage) -> bool {
    let (width, height) = (
        i32::from(picture.size(0).width) as usize,
        i32::from(picture.size(0).height) as usize,
    );
    let Some(bytes) = picture.as_bytes(0) else {
        return false;
    };
    let mut seen = (0..PLACES * PLACES).filter_map(|place| {
        let x = (place % PLACES * 2 + 1) * width / (PLACES * 2);
        let y = (place / PLACES * 2 + 1) * height / (PLACES * 2);
        bytes.get((y * width + x) * 4..)?.first_chunk::<3>()
    });
    let Some(first) = seen.next() else {
        return false;
    };
    seen.all(|colour| {
        let mut parts = colour.iter().zip(first);
        parts.all(|(one, other)| one.abs_diff(*other) <= SAME)
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use image::{Frame, RgbaImage};

    use super::*;

    fn picture(colour_at: impl Fn(u32) -> [u8; 4]) -> RenderImage {
        let image = RgbaImage::from_fn(64, 36, |x, _| image::Rgba(colour_at(x)));
        RenderImage::new(vec![Frame::new(image)])
    }

    #[test]
    fn a_picture_of_one_colour_says_nothing() {
        assert!(is_flat(&picture(|_| [90, 80, 20, 255])));
        assert!(!is_flat(&picture(|x| [x as u8 * 3, 80, 20, 255])));
    }

    #[test]
    fn bars_stand_for_how_loud_their_part_is() {
        let peaks = Peaks {
            per_second: 10.0,
            values: Arc::new(vec![10, 40, 0, 20]),
        };
        assert_eq!(heights(&peaks, 2), [1.0, 0.4]);
        assert_eq!(heights(&peaks, 8).len(), 8);
    }
}
