//! WGSL effects on clips.

mod common;

use common::{CANVAS, boxed, compositor, flat, frames, layer, pixel, plan, rect};
use uncut_core::transition::TransitionEffect;
use uncut_render::{Content, Layer, Picture, ShaderUse};

const TINT: &str = "struct Params { much: f32, tint: vec3f }
fn effect(uv: vec2f, t: f32, size: vec2f, p: Params) -> vec4f {
  let own = frame(uv);
  return vec4f(mix(own.rgb, p.tint, p.much), own.a);
}";
const SEEN: &str = "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f {
  return vec4f(uv.x, t / 10.0, size.x / 1920.0, 1.0);
}";
const TWICE: &str =
    "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f { return frame(uv) * 2.0; }";
const GREY: [u8; 4] = [60, 60, 60, 255];

fn used(wgsl: &str, params: &[[f32; 4]]) -> ShaderUse {
    ShaderUse {
        wgsl: wgsl.into(),
        params: params.to_vec(),
    }
}

fn clip(shaders: Vec<ShaderUse>) -> Layer {
    let area = rect(480.0, 270.0, 960.0, 540.0);
    Layer {
        clip_box: Some(boxed(area, area)),
        shaders,
        seconds: 5.0,
        ..layer("a", Content::Footage)
    }
}

fn drawn(layer: Layer, size: (u32, u32)) -> Picture {
    let frame = flat((64, 36), GREY);
    let picture =
        compositor().read_back(&plan(CANVAS, vec![layer]), &frames(&[("a", &frame)]), size);
    picture.expect("a picture")
}

fn is_close(picture: &Picture, (x, y): (u32, u32), wanted: [u8; 3]) {
    let own = pixel(picture, x, y);
    let is_near = own
        .iter()
        .zip(wanted)
        .all(|(own, wanted)| own.abs_diff(wanted) <= 2);
    assert!(is_near, "{own:?} at {x}, {y} and not {wanted:?}");
}

#[test]
fn an_effect_gets_its_parameters() {
    let tint = used(TINT, &[[0.5, 0.0, 0.0, 0.0], [1.0, 0.0, 0.5, 0.0]]);
    let picture = drawn(clip(vec![tint]), CANVAS);
    is_close(&picture, (960, 540), [158, 30, 94]);
    assert_eq!(pixel(&picture, 470, 540), [0, 0, 0, 255]);
}

#[test]
fn effects_follow_each_other() {
    let red = || used(TINT, &[[0.5, 0.0, 0.0, 0.0], [0.4, 0.0, 0.0, 0.0]]);
    let first = drawn(clip(vec![red(), used(TWICE, &[])]), CANVAS);
    is_close(&first, (960, 540), [162, 60, 60]);
    let last = drawn(clip(vec![used(TWICE, &[]), red()]), CANVAS);
    is_close(&last, (960, 540), [111, 60, 60]);
}

#[test]
fn an_effect_sees_the_whole_picture_and_canvas_pixels() {
    let mut cropped = clip(vec![used(SEEN, &[])]);
    let own = cropped.clip_box.as_mut().expect("a box");
    own.content = rect(0.0, 270.0, 1920.0, 540.0);
    for size in [CANVAS, (960, 540)] {
        let picture = drawn(cropped.clone(), size);
        let at = |x: u32, y: u32| (x * size.0 / 1920, y * size.1 / 1080);
        is_close(&picture, at(480, 540), [64, 128, 255]);
        is_close(&picture, at(1438, 540), [191, 128, 255]);
        assert_eq!(
            pixel(&picture, at(470, 540).0, at(470, 540).1),
            [0, 0, 0, 255]
        );
    }
}

#[test]
fn a_cut_blurs_what_the_effect_made() {
    let mut soft = clip(vec![used(TWICE, &[])]);
    soft.cut = TransitionEffect {
        blur: 20.0,
        ..TransitionEffect::default()
    };
    let picture = drawn(soft, CANVAS);
    is_close(&picture, (960, 540), [120, 120, 120]);
    let edge = pixel(&picture, 480, 540)[0];
    assert!((50..70).contains(&edge), "{edge}");
}

#[test]
fn an_effect_that_cannot_be_used_leaves_the_picture_alone() {
    let picture = drawn(clip(vec![used("fn effect() {}", &[])]), CANVAS);
    is_close(&picture, (960, 540), [60, 60, 60]);
}

#[test]
fn the_same_effect_is_kept_from_frame_to_frame() {
    let mut compositor = compositor();
    let frame = flat((64, 36), GREY);
    let shown = frames(&[("a", &frame)]);
    for much in [0.0, 1.0] {
        let tint = used(TINT, &[[much, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 0.0]]);
        let plan = plan(CANVAS, vec![clip(vec![tint])]);
        let picture = compositor
            .read_back(&plan, &shown, CANVAS)
            .expect("a picture");
        let grey = if much == 0.0 { 60 } else { 255 };
        is_close(&picture, (960, 540), [grey; 3]);
    }
}
