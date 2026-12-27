//! What the effects of a clip do to its pixels, in the preview and in an export.

mod common;

use std::sync::Arc;

use common::{CANVAS, boxed, compositor, flat, frames, layer, painted, pixel, plan, rect};
use uncut_core::effects::{
    BlendMode, ChromaKey, ClipEffects, ClipMask, Glow, MaskShape, Pulse, Shake, Vignette,
};
use uncut_core::transition::{Reveal, RevealShape, TransitionEffect};
use uncut_media::{Frame, PixelLayout, Pixels};
use uncut_render::{Compositor, Content, FramePlan, Layer, Picture, Target, readback_pool};
use wgpu::{TextureFormat, TextureUsages};

const SMALL: (u32, u32) = (480, 270);
const WHOLE: [f64; 4] = [0.0, 0.0, 1920.0, 1080.0];
const BELOW: [u8; 4] = [90, 160, 220, 255];
const ABOVE: [u8; 4] = [200, 120, 40, 255];

fn clip(item: &str, [x, y, w, h]: [f64; 4], effects: ClipEffects) -> Layer {
    Layer {
        clip_box: Some(boxed(rect(x, y, w, h), rect(x, y, w, h))),
        effects: Some(Arc::new(effects)),
        ..layer(item, Content::Footage)
    }
}

fn drawn(plan: &FramePlan, entries: &[(&str, &Arc<Frame>)], size: (u32, u32)) -> Picture {
    let picture = compositor().read_back(plan, &frames(entries), size);
    picture.expect("a picture")
}

fn is_close(a: [u8; 4], b: [u8; 4], most: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= most)
}

/// Shades, thin lines and a green field.
fn motif() -> Arc<Frame> {
    painted((960, 540), |x, y| {
        if x > 640 && y > 300 {
            return [20, 200, 40, 255];
        }
        let line = if (x / 6 + y / 9) % 7 == 0 { 90 } else { 0 };
        [(x / 4) as u8, (y / 3) as u8 + line / 2, 120 + line, 255]
    })
}

fn everything() -> ClipEffects {
    ClipEffects {
        posterize: Some(12.0),
        mirror: true,
        shake: Some(Shake {
            amount: 20.0,
            speed: 3.0,
        }),
        pixelate: Some(6.0),
        rgb_split: Some(5.0),
        sharpen: Some(0.25),
        glow: Some(Glow {
            amount: 0.7,
            threshold: 0.3,
            radius: 12.0,
        }),
        blur: Some(1.5),
        vignette: Some(Vignette {
            amount: 0.6,
            size: 0.4,
        }),
        grain: Some(0.8),
        letterbox: Some(2.39),
        ..ClipEffects::default()
    }
}

fn mixes() -> [BlendMode; 7] {
    [
        BlendMode::Normal,
        BlendMode::Screen,
        BlendMode::Multiply,
        BlendMode::Overlay,
        BlendMode::Add,
        BlendMode::Lighten,
        BlendMode::Darken,
    ]
}

/// Plans that together take every way through the compositor.
fn plans() -> Vec<FramePlan> {
    let ground = || clip("ground", WHOLE, ClipEffects::default());
    let over = [240.0, 135.0, 1280.0, 720.0];
    let mut plans: Vec<_> = mixes()
        .map(|blend| {
            let effects = ClipEffects {
                blend,
                ..everything()
            };
            plan(CANVAS, vec![ground(), clip("a", over, effects)])
        })
        .into();
    let mut leaving = clip("a", over, everything());
    leaving.cut = TransitionEffect {
        blur: 9.0,
        reveal: Some(Reveal {
            shape: RevealShape::Diamond,
            share: 0.6,
        }),
        ..TransitionEffect::default()
    };
    plans.push(plan(CANVAS, vec![ground(), leaving]));
    let pulsing = ClipEffects {
        pulse: Some(Pulse {
            amount: 0.2,
            period: 1.0,
        }),
        ..everything()
    };
    let mut zoomed = clip("a", over, pulsing);
    let clip_box = zoomed.clip_box.as_mut().expect("a box");
    clip_box.scale = 1.25;
    clip_box.content = rect(80.0, 45.0, 1600.0, 900.0);
    plans.push(plan(CANVAS, vec![ground(), zoomed]));
    plans
}

fn on_a_screen(
    compositor: &mut Compositor,
    plan: &FramePlan,
    frames: &[(&str, &Arc<Frame>)],
) -> Vec<u8> {
    let gpu = Arc::clone(compositor.gpu());
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: SMALL.0,
            height: SMALL.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let target = Target {
        view: &view,
        format: TextureFormat::Rgba8Unorm,
        size: SMALL,
        picture: rect(0.0, 0.0, SMALL.0.into(), SMALL.1.into()),
        letterbox: [0.0, 0.0, 0.0, 1.0],
    };
    let submission = compositor.compose(plan, &common::frames(frames), &target);
    gpu.wait(Some(submission.expect("a picture")))
        .expect("a device");
    common::texture_bytes(&gpu, &texture, SMALL)
}

fn exported(
    compositor: &mut Compositor,
    plan: &FramePlan,
    frames: &[(&str, &Arc<Frame>)],
    layout: PixelLayout,
) -> Vec<u8> {
    let gpu = Arc::clone(compositor.gpu());
    let mut pool = readback_pool(&gpu, SMALL, layout).expect("buffers");
    let planes = pool.acquire(&gpu).expect("a buffer");
    let submission = compositor.compose_planes(plan, &common::frames(frames), &planes);
    let frame = pool.finish(&gpu, planes, submission.expect("a picture"));
    let frame = frame.expect("a frame");
    let Pixels::Memory(planes) = &frame.pixels else {
        panic!("the pixels aren't in memory");
    };
    planes[0].bytes.to_vec()
}

#[test]
fn an_export_shows_what_the_preview_shows() {
    let motif = motif();
    let entries = [("ground", &motif), ("a", &motif)];
    for (index, plan) in plans().iter().enumerate() {
        let seen = on_a_screen(&mut compositor(), plan, &entries);
        let colours = exported(&mut compositor(), plan, &entries, PixelLayout::Rgba8);
        assert!(seen == colours, "plan {index} in colours");
        let luma = exported(&mut compositor(), plan, &entries, PixelLayout::I420);
        for (rgba, luma) in seen.as_chunks::<4>().0.iter().zip(luma) {
            let [r, g, b, _] = rgba.map(|value| f64::from(value) / 255.0);
            let wanted = 16.0 + 219.0 * (0.2126 * r + 0.7152 * g + 0.0722 * b);
            assert!(
                (wanted - f64::from(luma)).abs() < 1.5,
                "plan {index}: {rgba:?}, {luma}"
            );
        }
    }
}

#[test]
fn a_picture_that_stays_is_the_same_again() {
    let motif = motif();
    let entries = [("ground", &motif), ("a", &motif)];
    let mut busy = compositor();
    for (index, plan) in plans().iter().enumerate() {
        let mut picture = || busy.read_back(plan, &frames(&entries), SMALL).expect("one");
        let first = picture();
        assert!(first == picture(), "plan {index}");
        assert!(
            first == drawn(plan, &entries, SMALL),
            "plan {index} in a new compositor"
        );
    }
}

fn mixed(mode: BlendMode, below: f64, above: f64) -> f64 {
    match mode {
        BlendMode::Normal => above,
        BlendMode::Screen => 1.0 - (1.0 - below) * (1.0 - above),
        BlendMode::Multiply => below * above,
        BlendMode::Overlay if below < 0.5 => 2.0 * below * above,
        BlendMode::Overlay => 1.0 - 2.0 * (1.0 - below) * (1.0 - above),
        BlendMode::Add => (below + above).min(1.0),
        BlendMode::Lighten => below.max(above),
        BlendMode::Darken => below.min(above),
    }
}

#[test]
fn a_blend_mode_mixes_with_what_lies_beneath() {
    let (below, above) = (flat((64, 36), BELOW), flat((64, 36), ABOVE));
    let entries = [("ground", &below), ("a", &above)];
    for blend in mixes() {
        for opacity in [1.0, 0.4] {
            let effects = ClipEffects {
                blend,
                ..ClipEffects::default()
            };
            let top = Layer {
                opacity,
                ..clip("a", [0.0, 0.0, 960.0, 1080.0], effects)
            };
            let ground = clip("ground", WHOLE, ClipEffects::default());
            let picture = drawn(&plan(CANVAS, vec![ground, top]), &entries, SMALL);
            let mut wanted = BELOW;
            for (channel, wanted) in wanted.iter_mut().enumerate().take(3) {
                let own = f64::from(BELOW[channel]) / 255.0;
                let mix = mixed(blend, own, f64::from(ABOVE[channel]) / 255.0);
                *wanted = ((own + (mix - own) * opacity) * 255.0).round() as u8;
            }
            let found = pixel(&picture, 100, 100);
            assert!(
                is_close(found, wanted, 1),
                "{blend:?} {opacity}: {found:?}, not {wanted:?}"
            );
            assert!(
                is_close(pixel(&picture, 400, 100), BELOW, 1),
                "{blend:?} beside it"
            );
        }
    }
}

#[test]
fn a_clip_on_a_see_through_canvas_mixes_with_nothing() {
    let above = flat((64, 36), ABOVE);
    for blend in mixes() {
        let effects = ClipEffects {
            blend,
            ..ClipEffects::default()
        };
        let mut plan = plan(CANVAS, vec![clip("a", WHOLE, effects)]);
        plan.background = [0.0; 4];
        let found = pixel(&drawn(&plan, &[("a", &above)], SMALL), 100, 100);
        assert!(is_close(found, ABOVE, 1), "{blend:?}: {found:?}");
    }
}

/// The mean of the greens of a flat colour under grain, and their deviation from it.
fn speckled(grey: u8, amount: f64, local: f64, size: (u32, u32)) -> (Picture, f64, f64) {
    let effects = ClipEffects {
        grain: Some(amount),
        ..ClipEffects::default()
    };
    let layer = Layer {
        local,
        ..clip("a", WHOLE, effects)
    };
    let ground = flat((64, 36), [grey, grey, grey, 255]);
    let picture = drawn(&plan(CANVAS, vec![layer]), &[("a", &ground)], size);
    let greens = || {
        picture
            .rgba
            .iter()
            .skip(1)
            .step_by(4)
            .map(|g| f64::from(*g))
    };
    let count = greens().count() as f64;
    let mean = greens().sum::<f64>() / count;
    let spread = greens().map(|green| (green - mean).powi(2)).sum::<f64>() / count;
    (picture, mean, spread.sqrt())
}

#[test]
fn film_grain_speckles_colours_and_leaves_them_as_light_as_they_are() {
    let usual = 0.35;
    for size in [CANVAS, (960, 540)] {
        let (_, black, none) = speckled(0, 1.0, 0.0, size);
        assert_eq!((black, none), (0.0, 0.0), "black stays black");
        let spreads = [30, 110, 235].map(|grey| {
            let (_, mean, spread) = speckled(grey, usual, 0.0, size);
            assert!((mean - f64::from(grey)).abs() < 1.0, "{grey} became {mean}");
            spread
        });
        let [dark, middle, light] = spreads;
        assert!(middle > 6.0, "it shows: {spreads:?}");
        assert!(
            dark < middle && light < middle,
            "most in the middle: {spreads:?}"
        );
    }
    let [first, next] = [0.0, 1.0].map(|local| speckled(110, usual, local, SMALL).0);
    assert!(first != next, "every frame has its own");
}

#[test]
fn a_blur_leaves_no_dark_edge() {
    let grey = flat((64, 36), BELOW);
    let effects = ClipEffects {
        blur: Some(20.0),
        ..ClipEffects::default()
    };
    let picture = drawn(
        &plan(CANVAS, vec![clip("a", WHOLE, effects)]),
        &[("a", &grey)],
        SMALL,
    );
    assert!(is_close(pixel(&picture, 0, 0), BELOW, 1));
}

#[test]
fn a_mask_shows_its_shape_or_all_but_it() {
    let white = flat((64, 36), [255; 4]);
    for (shape, corner) in [(MaskShape::Rectangle, 255), (MaskShape::Ellipse, 0)] {
        for invert in [false, true] {
            let mask = ClipMask {
                shape,
                invert,
                x: 200.0,
                y: 100.0,
                w: 400.0,
                h: 300.0,
                radius: 0.0,
                feather: 0.0,
            };
            let effects = ClipEffects {
                mask: Some(mask),
                ..ClipEffects::default()
            };
            let layer = clip("a", [100.0, 100.0, 1200.0, 800.0], effects);
            let picture = drawn(&plan(CANVAS, vec![layer]), &[("a", &white)], CANVAS);
            let shown = |inside: u8| if invert { 255 - inside } else { inside };
            for (x, y, inside) in [
                (500, 350, 255),
                (303, 203, corner),
                (295, 350, 0),
                (705, 350, 0),
            ] {
                let found = pixel(&picture, x, y)[0];
                assert_eq!(found, shown(inside), "{shape:?} {invert} at {x}, {y}");
            }
            assert_eq!(pixel(&picture, 50, 350)[0], 0, "outside of the clip");
        }
    }
}

#[test]
fn a_key_takes_its_colour_out() {
    let halves = painted(
        (200, 100),
        |x, _| if x < 100 { [0, 200, 0, 255] } else { ABOVE },
    );
    let effects = ClipEffects {
        key: Some(ChromaKey {
            colour: [0.0, 200.0 / 255.0, 0.0],
            tolerance: 0.2,
            softness: 0.1,
            spill: 0.0,
        }),
        ..ClipEffects::default()
    };
    let below = flat((64, 36), BELOW);
    let layers = vec![
        clip("ground", WHOLE, ClipEffects::default()),
        clip("a", WHOLE, effects),
    ];
    let picture = drawn(
        &plan(CANVAS, layers),
        &[("ground", &below), ("a", &halves)],
        SMALL,
    );
    assert!(is_close(pixel(&picture, 100, 100), BELOW, 1));
    assert!(is_close(pixel(&picture, 400, 100), ABOVE, 1));
}

#[test]
fn a_reveal_shows_its_share_of_the_canvas() {
    let white = flat((64, 36), [255; 4]);
    let shapes = [
        (RevealShape::Wipe, (30, 135), (450, 135)),
        (RevealShape::WipeLeft, (450, 135), (30, 135)),
        (RevealShape::WipeUp, (240, 250), (240, 20)),
        (RevealShape::WipeDown, (240, 20), (240, 250)),
        (RevealShape::Iris, (240, 135), (5, 5)),
        (RevealShape::CircleClose, (5, 5), (240, 135)),
        (RevealShape::Split, (240, 5), (5, 135)),
        (RevealShape::SplitHorizontal, (5, 135), (240, 5)),
        (RevealShape::Box, (240, 135), (5, 5)),
        (RevealShape::Diamond, (240, 135), (5, 5)),
        (RevealShape::Diagonal, (5, 5), (470, 265)),
        (RevealShape::Clock, (400, 135), (100, 135)),
    ];
    let revealed = |shape, share, size| {
        let layer = Layer {
            cut: TransitionEffect {
                reveal: Some(Reveal { shape, share }),
                ..TransitionEffect::default()
            },
            ..clip("a", WHOLE, ClipEffects::default())
        };
        drawn(&plan(CANVAS, vec![layer]), &[("a", &white)], size)
    };
    for (shape, shown, hidden) in shapes {
        let at = |share: f64| revealed(shape, share, SMALL);
        let half = at(0.4);
        assert_eq!(pixel(&half, shown.0, shown.1)[0], 255, "{shape:?}");
        assert_eq!(pixel(&half, hidden.0, hidden.1)[0], 0, "{shape:?}");
        let (nothing, everything) = (at(0.0), at(1.0));
        for (x, y) in [shown, hidden, (100, 60), (333, 222)] {
            assert_eq!(pixel(&nothing, x, y)[0], 0, "{shape:?} at its start");
            assert_eq!(pixel(&everything, x, y)[0], 255, "{shape:?} at its end");
        }
    }
    let odd = revealed(RevealShape::Clock, 0.4, (480, 271));
    let row = [100, 400].map(|x| pixel(&odd, x, 135)[0]);
    assert_eq!(row, [0, 255], "a clock in the row through its middle");
}
