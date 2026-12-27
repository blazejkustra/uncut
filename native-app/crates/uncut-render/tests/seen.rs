//! What was seen in the footage changes only the pixels it is about.

mod common;

use std::sync::Arc;

use common::{CANVAS, boxed, compositor, frames, layer, painted, pixel, plan, rect};
use uncut_core::effects::{ClipEffects, Cutout, FaceBlur, MaskShape};
use uncut_media::{Frame, Matte};
use uncut_render::{Content, Layer, Picture};

const SMALL: (u32, u32) = (480, 270);

/// Stripes that a blur makes grey.
fn stripes() -> Arc<Frame> {
    painted((960, 540), |x, _| match x / 4 % 2 {
        0 => [230, 230, 230, 255],
        _ => [20, 20, 20, 255],
    })
}

fn drawn(change: impl FnOnce(&mut Layer)) -> Picture {
    let area = rect(0.0, 0.0, 1920.0, 1080.0);
    let mut clip = Layer {
        clip_box: Some(boxed(area, area)),
        ..layer("clip", Content::Footage)
    };
    change(&mut clip);
    let picture = compositor().read_back(
        &plan(CANVAS, vec![clip]),
        &frames(&[("clip", &stripes())]),
        SMALL,
    );
    picture.expect("a picture")
}

/// The brightest and the darkest of a few neighbours.
fn contrast(picture: &Picture, x: u32, y: u32) -> u8 {
    let levels = (x..x + 8).map(|x| pixel(picture, x, y)[0]);
    let (least, most) = levels.fold((255, 0), |(least, most), level| {
        (level.min(least), level.max(most))
    });
    most - least
}

#[test]
fn a_face_is_blurred_and_the_rest_stays() {
    let picture = drawn(|clip| {
        clip.effects = Some(Arc::new(ClipEffects {
            face_blur: Some(FaceBlur {
                shape: MaskShape::Rectangle,
                amount: 24.0,
                feather: 12.0,
                padding: 0.0,
                faces: Vec::new(),
            }),
            ..ClipEffects::default()
        }));
        clip.faces = vec![rect(0.25, 0.25, 0.25, 0.5)];
    });
    assert!(contrast(&picture, 170, 135) < 12);
    assert!(contrast(&picture, 380, 135) > 150);
    assert!(contrast(&picture, 170, 20) > 150);
}

fn cut_out(shrink: f64) -> Picture {
    drawn(|clip| {
        clip.effects = Some(Arc::new(ClipEffects {
            cutout: Some(Cutout {
                person: true,
                softness: 1.0,
                shrink,
            }),
            ..ClipEffects::default()
        }));
        let alpha = (0..64 * 36).map(|at| if at % 64 < 32 { 255 } else { 0 });
        clip.matte = Some(Arc::new(Matte {
            size: (64, 36),
            alpha: alpha.collect(),
        }));
    })
}

#[test]
fn a_matte_takes_the_background_away() {
    for shrink in [0.0, 1.0] {
        let picture = cut_out(shrink);
        assert!(contrast(&picture, 100, 135) > 180);
        assert_eq!(pixel(&picture, 400, 135), [0, 0, 0, 255]);
    }
}
