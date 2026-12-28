//! An effect looks the same in a small viewer as in the export, seen as large as the viewer.

mod common;

use std::sync::Arc;

use common::{CANVAS, Likeness, compositor, frames, layer, likeness, painted, plan};
use serde_json::Value;
use smallvec::smallvec;
use uncut_core::effects::{ClipEffects, Glow, Shake, Vignette};
use uncut_media::Frame;
use uncut_render::{Compositor, Content, Layer, Picture, ShaderUse};
use uncut_scene::{Fonts, Node, NodeContent, Resolver, Shader};

const SHADERS: &str = include_str!("../../uncut-ui/src/values/shaders.json");
const DOTS: &str = "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f {
  let from_middle = fract(uv * size / 9.0) - 0.5;
  return vec4f(vec3f(step(length(from_middle), 0.3)), 1.0);
}";
const VIEWERS: [(u32, u32); 3] = [(1280, 720), (757, 426), (480, 270)];

fn sky_and_rocks() -> Arc<Frame> {
    painted(CANVAS, |x, y| {
        if y < 620 {
            return [(90 + y / 5) as u8, (120 + x / 24) as u8, 200, 255];
        }
        let rock = (x / 90 + y / 70) % 3 == 0;
        let grain = ((x * 7 + y * 13) % 31) as u8;
        if rock {
            [30 + grain, 28, 25, 255]
        } else {
            [150 + grain, 140, 90 + grain, 255]
        }
    })
}

fn shaders() -> Vec<(String, Layer)> {
    let all: Vec<Value> = serde_json::from_str(SHADERS).expect("the shaders");
    all.iter().map(shaded).collect()
}

fn shaded(shader: &Value) -> (String, Layer) {
    let params = shader["params"].as_array().expect("parameters");
    let uses = ShaderUse {
        wgsl: shader["wgsl"].as_str().expect("a program").into(),
        params: params.iter().map(|param| slot(&param["default"])).collect(),
    };
    let layer = Layer {
        shaders: vec![uses],
        seconds: 1.3,
        ..layer("a", Content::Footage)
    };
    (shader["name"].to_string(), layer)
}

fn slot(value: &Value) -> [f32; 4] {
    if let Some(hex) = value.as_str() {
        let part = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).expect("a colour");
        let [r, g, b] = [part(1), part(3), part(5)].map(|part| f32::from(part) / 255.0);
        return [r, g, b, 0.0];
    }
    let number = value
        .as_f64()
        .unwrap_or(f64::from(value == &Value::Bool(true)));
    [number as f32, 0.0, 0.0, 0.0]
}

fn drawn(
    compositor: &mut Compositor,
    layer: &Layer,
    frame: &Arc<Frame>,
    size: (u32, u32),
) -> Picture {
    let plan = plan(CANVAS, vec![layer.clone()]);
    let picture = compositor.read_back(&plan, &frames(&[("a", frame)]), size);
    picture.expect("a picture")
}

fn as_frame(picture: &Picture) -> Arc<Frame> {
    painted(picture.size, |x, y| common::pixel(picture, x, y))
}

#[test]
fn an_effect_looks_the_same_at_every_size() {
    let frame = sky_and_rocks();
    let mut compositor = compositor();
    for (name, layer) in shaders().into_iter().chain(built_in()) {
        let far = farthest(&mut compositor, &layer, &frame);
        assert!(far.mean < 2.0 && far.ssim > 0.97, "{name}: {far:?}");
    }
    let far = farthest(&mut compositor, &dots(), &frame);
    assert!(far.mean < 12.0 && far.ssim > 0.96, "a graphic: {far:?}");
}

/// What a viewer shows against the export, where they are least alike.
fn farthest(compositor: &mut Compositor, layer: &Layer, frame: &Arc<Frame>) -> Likeness {
    let export = as_frame(&drawn(compositor, layer, frame, CANVAS));
    let plain = common::layer("a", Content::Footage);
    let mut far = Likeness {
        ssim: 1.0,
        mean: 0.0,
    };
    for size in VIEWERS {
        let wanted = drawn(compositor, &plain, &export, size);
        let own = drawn(compositor, layer, frame, size);
        let one = likeness(&own, &wanted.rgba, 4);
        far.ssim = far.ssim.min(one.ssim);
        far.mean = far.mean.max(one.mean);
    }
    far
}

/// Dots as a graphic brings them along.
fn dots() -> Layer {
    let dots = Shader {
        wgsl: DOTS.into(),
        params: Vec::new(),
        seconds: 0.0,
    };
    let node = Node::new(NodeContent::Shader(Box::new(dots)));
    let (width, height) = (f64::from(CANVAS.0), f64::from(CANVAS.1));
    let list = Resolver::new(Fonts::load(&[])).resolve(&[node.at(0.0, 0.0, width, height)], CANVAS);
    let content = Content::Nodes(smallvec![list.expect("nodes")]);
    layer("a", content)
}

fn built_in() -> Vec<(String, Layer)> {
    let none = ClipEffects::default;
    let glow = Glow {
        amount: 0.7,
        threshold: 0.3,
        radius: 12.0,
    };
    let shake = Shake {
        amount: 20.0,
        speed: 3.0,
    };
    let vignette = Vignette {
        amount: 0.6,
        size: 0.4,
    };
    let all = [
        ("nothing", none()),
        (
            "pixelate",
            ClipEffects {
                pixelate: Some(14.0),
                ..none()
            },
        ),
        (
            "rgb split",
            ClipEffects {
                rgb_split: Some(5.0),
                ..none()
            },
        ),
        (
            "sharpen",
            ClipEffects {
                sharpen: Some(0.5),
                ..none()
            },
        ),
        (
            "posterize",
            ClipEffects {
                posterize: Some(6.0),
                ..none()
            },
        ),
        (
            "glow",
            ClipEffects {
                glow: Some(glow),
                ..none()
            },
        ),
        (
            "blur",
            ClipEffects {
                blur: Some(3.0),
                ..none()
            },
        ),
        (
            "shake",
            ClipEffects {
                shake: Some(shake),
                ..none()
            },
        ),
        (
            "vignette",
            ClipEffects {
                vignette: Some(vignette),
                ..none()
            },
        ),
        (
            "letterbox",
            ClipEffects {
                letterbox: Some(2.39),
                ..none()
            },
        ),
        (
            "grain",
            ClipEffects {
                grain: Some(0.5),
                ..none()
            },
        ),
    ];
    let clip = |(name, effects): (&str, ClipEffects)| {
        let layer = Layer {
            effects: Some(Arc::new(effects)),
            seconds: 1.3,
            ..layer("a", Content::Footage)
        };
        (name.to_owned(), layer)
    };
    all.into_iter().map(clip).collect()
}
