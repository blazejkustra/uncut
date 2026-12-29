//! Boxes, layers and the pixels around them, on frames of plain colours.

mod common;

use std::sync::Arc;

use common::{
    CANVAS, alone, boxed, compositor, flat, frames, layer, likeness, painted, pixel, plan, rect,
};
use uncut_core::clip_box::ClipBox;
use uncut_core::transition::TransitionEffect;
use uncut_media::{Alpha, Frame};
use uncut_model::Fit;
use uncut_render::{Compositor, Content, FramePlan, Gpu, Layer, Picture, Target, upload_importer};
use wgpu::{TextureFormat, TextureUsages};

const RED: [u8; 4] = [200, 40, 20, 255];
const BLUE: [u8; 4] = [10, 60, 220, 255];

fn drawn(plan: &FramePlan, entries: &[(&str, &Arc<Frame>)], size: (u32, u32)) -> Picture {
    let picture = compositor().read_back(plan, &frames(entries), size);
    picture.expect("a picture")
}

fn close(a: [u8; 4], b: [u8; 4], most: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= most)
}

fn clip(item: &str, area: [f64; 4]) -> Layer {
    let [x, y, w, h] = area;
    Layer {
        clip_box: Some(boxed(rect(x, y, w, h), rect(x, y, w, h))),
        ..layer(item, Content::Footage)
    }
}

#[test]
fn a_box_covers_its_pixels_and_no_others() {
    let red = flat((64, 36), RED);
    let plan = plan(CANVAS, vec![clip("a", [480.0, 270.0, 960.0, 540.0])]);
    let picture = drawn(&plan, &[("a", &red)], CANVAS);
    for (x, y) in [(480, 270), (1439, 809), (960, 540)] {
        assert!(close(pixel(&picture, x, y), RED, 1), "{x}, {y}");
    }
    for (x, y) in [(479, 270), (480, 269), (1440, 809), (1439, 810)] {
        assert_eq!(pixel(&picture, x, y), [0, 0, 0, 255], "{x}, {y}");
    }
}

#[test]
fn an_edge_between_two_pixels_covers_its_share() {
    let solid = Layer {
        content: Content::Solid([1.0; 4]),
        ..clip("a", [100.25, 100.0, 200.0, 200.0])
    };
    let picture = drawn(&plan(CANVAS, vec![solid]), &[], CANVAS);
    assert!(close(pixel(&picture, 100, 150), [191, 191, 191, 255], 1));
    assert!(close(pixel(&picture, 300, 150), [64, 64, 64, 255], 1));
}

#[test]
fn footage_lies_on_whole_pixels_and_keeps_its_size() {
    let white = flat((64, 36), [255; 4]);
    for (left, first) in [(100.25, 100), (100.5, 101), (103.75, 104)] {
        let resting_area = clip("a", [100.25, 100.0, 200.0, 200.0])
            .clip_box
            .map(|clip_box| clip_box.area);
        let layer = Layer {
            resting_area,
            ..clip("a", [left, 100.0, 200.0, 200.0])
        };
        let picture = drawn(&plan(CANVAS, vec![layer]), &[("a", &white)], CANVAS);
        let levels = [first - 1, first, first + 199, first + 200];
        let levels = levels.map(|x| pixel(&picture, x, 150)[0]);
        assert_eq!(levels, [0, 255, 255, 0], "from {left}");
    }
}

#[test]
fn a_clip_without_a_box_has_even_sides() {
    let white = flat((600, 800), [255; 4]);
    let whole = clip("a", [0.0, 0.0, 960.0, 540.0]);
    let clip_box = whole.clip_box.map(|clip_box| ClipBox {
        fit: Fit::Contain,
        content: rect(277.5, 0.0, 405.0, 540.0),
        ..clip_box
    });
    let layer = Layer { clip_box, ..whole };
    let picture = drawn(&plan((960, 540), vec![layer]), &[("a", &white)], (960, 540));
    let levels = [276, 277, 682, 683].map(|x| pixel(&picture, x, 100)[0]);
    assert_eq!(levels, [0, 255, 255, 0]);
}

#[test]
fn a_warm_compositor_draws_the_same() {
    let (plan, first, second) = scene();
    let entries = [("a", &first), ("b", &second)];
    let mut warm = compositor();
    warm.warm_up(wgpu::TextureFormat::Bgra8Unorm).expect("warm");
    let picture = warm
        .read_back(&plan, &frames(&entries), CANVAS)
        .expect("a picture");
    assert_eq!(picture, drawn(&plan, &entries, CANVAS));
}

#[test]
fn a_box_cuts_its_picture_off() {
    let halves = painted((200, 100), |x, _| if x < 100 { RED } else { BLUE });
    let mut layer = clip("a", [0.0, 0.0, 500.0, 500.0]);
    layer.clip_box = Some(boxed(
        rect(0.0, 0.0, 500.0, 500.0),
        rect(-250.0, 0.0, 1000.0, 500.0),
    ));
    let picture = drawn(&plan(CANVAS, vec![layer]), &[("a", &halves)], CANVAS);
    assert!(close(pixel(&picture, 100, 250), RED, 1));
    assert!(close(pixel(&picture, 400, 250), BLUE, 1));
    assert_eq!(pixel(&picture, 500, 250), [0, 0, 0, 255]);
}

#[test]
fn round_corners_follow_a_circle() {
    let white = flat((64, 36), [255; 4]);
    let mut layer = clip("a", [100.0, 100.0, 400.0, 400.0]);
    let radius = 80.0;
    layer.clip_box.as_mut().expect("a box").radius = radius;
    let picture = drawn(&plan(CANVAS, vec![layer]), &[("a", &white)], CANVAS);
    let mut covered = 0.0;
    for y in 100..180 {
        for x in 100..180 {
            covered += f64::from(pixel(&picture, x, y)[0]) / 255.0;
        }
    }
    let quarter = std::f64::consts::PI * radius * radius / 4.0;
    assert!((covered - quarter).abs() < 0.005 * quarter, "{covered}");
    assert_eq!(pixel(&picture, 100, 300)[0], 255);
}

#[test]
fn layers_blend_as_encoded_values() {
    let (red, blue) = (flat((64, 36), RED), flat((64, 36), BLUE));
    let below = clip("a", [0.0, 0.0, 1920.0, 1080.0]);
    let above = Layer {
        opacity: 0.25,
        ..clip("b", [0.0, 0.0, 960.0, 1080.0])
    };
    let entries = [("a", &red), ("b", &blue)];
    let picture = drawn(&plan(CANVAS, vec![below, above]), &entries, CANVAS);
    let mixed =
        [0, 1, 2, 3].map(|c| (f64::from(RED[c]) * 0.75 + f64::from(BLUE[c]) * 0.25).round() as u8);
    assert!(close(pixel(&picture, 100, 500), mixed, 1));
    assert!(close(pixel(&picture, 1800, 500), RED, 1));
}

#[test]
fn both_kinds_of_alpha_look_the_same() {
    let straight = flat((64, 36), [200, 100, 50, 128]);
    let premultiplied = Arc::new(Frame {
        alpha: Alpha::Premultiplied,
        ..Frame::clone(&flat((64, 36), [100, 50, 25, 128]))
    });
    let ground = Layer {
        ..layer("ground", Content::Solid([1.0, 1.0, 1.0, 1.0]))
    };
    let plan = plan(CANVAS, vec![ground, clip("a", [0.0, 0.0, 1920.0, 1080.0])]);
    let expected = [227, 177, 152, 255];
    for frame in [&straight, &premultiplied] {
        let picture = drawn(&plan, &[("a", frame)], (192, 108));
        let found = pixel(&picture, 90, 50);
        assert!(close(found, expected, 2), "{found:?}");
    }
}

#[test]
fn a_see_through_canvas_keeps_its_alpha() {
    let red = flat((64, 36), RED);
    let mut plan = plan(CANVAS, vec![clip("a", [0.0, 0.0, 960.0, 1080.0])]);
    plan.background = [0.0; 4];
    plan.layers[0].opacity = 0.5;
    let picture = drawn(&plan, &[("a", &red)], (192, 108));
    assert_eq!(pixel(&picture, 150, 50), [0; 4]);
    let found = pixel(&picture, 40, 50);
    assert!(close(found, [RED[0], RED[1], RED[2], 128], 2), "{found:?}");
}

#[test]
fn a_canvas_without_layers_is_its_background() {
    let mut plan = plan(CANVAS, Vec::new());
    plan.background = [0.2, 0.4, 0.6, 1.0];
    let picture = drawn(&plan, &[], (64, 36));
    assert!(
        picture
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [51, 102, 153, 255])
    );
}

#[test]
fn a_layer_without_its_picture_is_left_out() {
    let red = flat((64, 36), RED);
    let whole = [0.0, 0.0, 1920.0, 1080.0];
    let plan = plan(CANVAS, vec![clip("a", whole), clip("late", whole)]);
    let picture = drawn(&plan, &[("a", &red)], (64, 36));
    assert!(close(pixel(&picture, 30, 18), RED, 1));
}

#[test]
fn a_blurred_cut_softens_a_box_and_stays_in_it() {
    let white = flat((64, 36), [255; 4]);
    let layer = Layer {
        cut: TransitionEffect {
            blur: 20.0,
            ..TransitionEffect::default()
        },
        ..clip("a", [600.0, 200.0, 600.0, 600.0])
    };
    let picture = drawn(&plan(CANVAS, vec![layer]), &[("a", &white)], CANVAS);
    let at = |x| i32::from(pixel(&picture, x, 500)[0]);
    assert!((at(600) - 128).abs() <= 3, "{}", at(600));
    // One sigma from an edge 0.8413 of a Gaussian is covered, two sigmas 0.9772.
    assert!((at(620) - 215).abs() <= 3, "{}", at(620));
    assert_eq!(at(599), 0);
    assert_eq!(at(900), 255);
}

#[test]
fn the_picture_sits_inside_its_letterbox() {
    let gpu = Gpu::new().expect("a graphics processor");
    let mut compositor = Compositor::new(Arc::clone(&gpu), upload_importer()).expect("one");
    let size = (400, 400);
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TextureFormat::Bgra8Unorm,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let target = Target {
        view: &view,
        format: TextureFormat::Bgra8Unorm,
        size,
        picture: rect(40.0, 110.0, 320.0, 180.0),
        letterbox: [0.0, 1.0, 0.0, 1.0],
    };
    let red = flat((64, 36), RED);
    let plan = plan(CANVAS, vec![clip("a", [0.0, 0.0, 1920.0, 1080.0])]);
    let drawn = compositor.compose(&plan, &frames(&[("a", &red)]), &target);
    gpu.wait(Some(drawn.expect("a picture"))).expect("a device");
    let bgra = common::texture_bytes(&gpu, &texture, size);
    let at = |x: usize, y: usize| {
        let at = (y * size.0 as usize + x) * 4;
        [bgra[at + 2], bgra[at + 1], bgra[at], bgra[at + 3]]
    };
    assert!(close(at(40, 110), RED, 1) && close(at(359, 289), RED, 1));
    for (x, y) in [(39, 200), (360, 200), (200, 109), (200, 290)] {
        assert_eq!(at(x, y), [0, 255, 0, 255], "{x}, {y}");
    }
}

/// Large shapes, a fine grid and soft shades.
fn scene() -> (FramePlan, Arc<Frame>, Arc<Frame>) {
    let shades = painted((1920, 1080), |x, y| {
        let wave = (f64::from(x) / 90.0).sin() + (f64::from(y) / 70.0).cos();
        let grey = (127.0 + 60.0 * wave) as u8;
        [grey, (x / 8) as u8, (y / 5) as u8, 255]
    });
    let small = painted((320, 180), |x, y| {
        [(x * 3 % 256) as u8, (y % 256) as u8, 90, 255]
    });
    let mut above = clip("b", [1200.0, 600.0, 533.0, 300.0]);
    above.clip_box.as_mut().expect("a box").radius = 40.0;
    let below = clip("a", [0.0, 0.0, 1920.0, 1080.0]);
    (plan(CANVAS, vec![below, above]), shades, small)
}

#[test]
fn two_preview_sizes_show_the_same_picture() {
    let (plan, shades, small) = scene();
    let entries = [("a", &shades), ("b", &small)];
    let large = drawn(&plan, &entries, (1280, 720));
    let half = drawn(&plan, &entries, (640, 360));
    let wide = 1280 * 4;
    let mut halved = Vec::with_capacity(half.rgba.len());
    for y in 0..360 {
        for x in 0..640 {
            for colour in 0..4 {
                let at = y * 2 * wide + x * 8 + colour;
                let four = [at, at + 4, at + wide, at + wide + 4];
                let sum: u32 = four.iter().map(|at| u32::from(large.rgba[*at])).sum();
                halved.push(((sum + 2) / 4) as u8);
            }
        }
    }
    let likeness = likeness(&half, &halved, 4);
    println!(
        "SSIM {:.4}, mean difference {:.2}",
        likeness.ssim, likeness.mean
    );
    assert!(likeness.ssim > 0.99 && likeness.mean < 0.8);
}

#[test]
fn the_same_plan_gives_the_same_bytes() {
    let (plan, shades, small) = scene();
    let frames = frames(&[("a", &shades), ("b", &small)]);
    let pictures = |offset: f64| {
        let mut compositor = compositor();
        (0..200)
            .map(|frame| {
                let mut plan = plan.clone();
                let clip_box = plan.layers[1].clip_box.as_mut().expect("a box");
                clip_box.area.x += offset + f64::from(frame) * 1.7;
                clip_box.content.x += offset + f64::from(frame) * 1.7;
                plan.layers[1].opacity = f64::from(frame) / 200.0;
                compositor
                    .read_back(&plan, &frames, (480, 270))
                    .expect("a picture")
                    .rgba
            })
            .collect::<Vec<_>>()
    };
    let (first, second) = (pictures(0.0), pictures(0.0));
    assert!(first == second);
    assert!(first[0] != first[199]);
}

#[test]
fn a_picture_of_its_own_size_is_untouched() {
    let (_, shades, _) = scene();
    let picture = alone(&shades, CANVAS);
    let likeness = likeness(&picture, &common::packed(&shades), 4);
    assert!(likeness.mean < 0.01, "{}", likeness.mean);
}

#[test]
fn a_turned_box_lies_turned_about_its_middle() {
    let red = flat((64, 36), RED);
    let mut turned = clip("a", [760.0, 440.0, 400.0, 200.0]);
    turned.motion.rotate = Some(90.0);
    let picture = drawn(&plan(CANVAS, vec![turned]), &[("a", &red)], CANVAS);
    for (x, y) in [(960, 540), (870, 540), (960, 350), (960, 730)] {
        assert!(close(pixel(&picture, x, y), RED, 2), "{x}, {y}");
    }
    for (x, y) in [(850, 540), (1070, 540), (960, 330), (960, 750)] {
        assert_eq!(pixel(&picture, x, y), [0, 0, 0, 255], "{x}, {y}");
    }
}
