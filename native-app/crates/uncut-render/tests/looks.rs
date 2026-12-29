//! What nodes do to their content, seen in pixels, and that a picture depends on nothing but its
//! moment.

mod common;

use std::sync::Arc;

use common::{CANVAS, compositor, frames, layer, painted, pixel, plan};
use smallvec::smallvec;
use uncut_render::{Compositor, Content, FrameSet, LayerId, Picture, RenderError, Slot};
use uncut_scene::{
    Blend, Cap, Color, Confetti, Fill, Fit, Fonts, Glow, Node, NodeContent, Outline, Particles,
    PictureRef, Resolver, Sector, Shader, Shadow, Shape, Stroke, Tilt,
};

const WHITE: Color = Color([1.0; 4]);
const RED: Color = Color([1.0, 0.0, 0.0, 1.0]);
const GREY: Color = Color([0.5, 0.5, 0.5, 1.0]);

struct Stage {
    resolver: Resolver,
    compositor: Compositor,
}

impl Stage {
    fn new() -> Self {
        Self {
            resolver: Resolver::new(Fonts::load(&[])),
            compositor: compositor(),
        }
    }

    fn try_draw(&mut self, nodes: &[Node], entries: &FrameSet) -> Result<Picture, RenderError> {
        let list = self.resolver.resolve(nodes, CANVAS).expect("nodes");
        let plan = plan(
            CANVAS,
            vec![layer("drawing", Content::Nodes(smallvec![list]))],
        );
        self.compositor.read_back(&plan, entries, CANVAS)
    }

    fn draw(&mut self, nodes: &[Node]) -> Picture {
        let drawn = self.try_draw(nodes, &FrameSet::default());
        drawn.expect("a picture")
    }
}

fn drawn(nodes: &[Node]) -> Picture {
    Stage::new().draw(nodes)
}

fn block(color: Color, area: [f64; 4]) -> Node {
    let [x, y, w, h] = area;
    Node::rect(Fill::Solid(color)).at(x, y, w, h)
}

fn disc(color: Color, area: [f64; 4]) -> Node {
    let [x, y, w, h] = area;
    Node::shape(Shape::new(Outline::Ellipse).filled(Fill::Solid(color))).at(x, y, w, h)
}

fn grey(picture: &Picture, x: u32, y: u32) -> i32 {
    i32::from(pixel(picture, x, y)[0])
}

fn ink(picture: &Picture) -> f64 {
    let pixels = picture.rgba.as_chunks::<4>().0.iter();
    pixels.map(|pixel| f64::from(pixel[0]) / 255.0).sum()
}

fn close(a: [u8; 4], b: [u8; 4], by: u8) -> bool {
    (0..4).all(|channel| a[channel].abs_diff(b[channel]) <= by)
}

#[test]
fn colours_mix_with_what_is_beneath() {
    let mixes = [
        (Blend::Multiply, 0.25 * 0.6),
        (Blend::Screen, 0.25 + 0.6 - 0.25 * 0.6),
        (Blend::Overlay, 2.0 * 0.25 * 0.6),
        (Blend::Darken, 0.25),
        (Blend::Lighten, 0.6),
        (Blend::Add, 0.85),
        (Blend::Difference, 0.35),
        (Blend::SoftLight, 0.25 + 0.2 * (0.5 - 0.25)),
        (Blend::HardLight, 1.0 - 2.0 * 0.75 * 0.4),
    ];
    let mut stage = Stage::new();
    for (blend, expected) in mixes {
        let below = block(Color([0.25, 0.25, 0.25, 1.0]), [100.0, 100.0, 400.0, 400.0]);
        let mut above = block(Color([0.6, 0.6, 0.6, 1.0]), [300.0, 300.0, 400.0, 400.0]);
        above.blend = blend;
        let picture = stage.draw(&[below, above]);
        let both = f64::from(grey(&picture, 400, 400)) / 255.0;
        assert!((both - expected).abs() < 0.006, "{blend:?}: {both}");
        let alone = f64::from(grey(&picture, 600, 600)) / 255.0;
        assert!((alone - 0.6).abs() < 0.006, "{blend:?} alone: {alone}");
    }
}

#[test]
fn a_mix_stays_inside_the_clip_around_it() {
    let mut above = block(GREY, [0.0, 0.0, 800.0, 800.0]);
    above.blend = Blend::Screen;
    let group = Node::new(NodeContent::Group {
        children: vec![block(GREY, [0.0, 0.0, 800.0, 800.0]), above],
        clip: Some(40.0),
        mask: None,
    });
    let picture = drawn(&[group.at(200.0, 200.0, 300.0, 300.0)]);
    assert!((grey(&picture, 350, 350) - 191).abs() <= 1);
    assert_eq!(grey(&picture, 550, 350), 0);
    assert_eq!(grey(&picture, 202, 202), 0);
}

#[test]
fn a_mask_shows_only_what_it_covers() {
    let ramp = Fill::Linear {
        angle: 90.0,
        stops: vec![(0.0, WHITE.with_opacity(0.0)), (1.0, WHITE)],
    };
    let mask = Node::rect(ramp).at(0.0, 0.0, 400.0, 400.0);
    let group = Node::new(NodeContent::Group {
        children: vec![block(WHITE, [0.0, 0.0, 800.0, 200.0])],
        clip: None,
        mask: Some(Box::new(mask)),
    });
    let picture = drawn(&[group.at(100.0, 100.0, 800.0, 400.0)]);
    assert!((grey(&picture, 300, 200) - 128).abs() <= 2);
    assert_eq!(grey(&picture, 600, 200), 0, "beyond the mask");
    assert_eq!(grey(&picture, 300, 400), 0, "beyond the children");
}

#[test]
fn the_shadow_of_a_box_is_a_gaussian_blur() {
    let shadow = Shadow {
        x: 0.0,
        y: 0.0,
        blur: 60.0,
        color: WHITE,
    };
    let round = |node: Node| Node {
        content: NodeContent::Shape(Shape::rounded(40.0).filled(Fill::Solid(WHITE))),
        ..node
    };
    let area = [600.0, 300.0, 500.0, 300.0];
    let quick = Node {
        shadow: Some(shadow),
        ..round(block(WHITE, area))
    };
    let blurred = Node {
        blur: 30.0,
        ..Node::group(vec![round(block(WHITE, area))])
    };
    let mut stage = Stage::new();
    let (quick, blurred) = (stage.draw(&[quick]), stage.draw(&[blurred]));
    for (x, y) in [(570, 450), (560, 280), (850, 250), (1130, 640), (530, 450)] {
        let (a, b) = (grey(&quick, x, y), grey(&blurred, x, y));
        assert!((a - b).abs() <= 6, "at {x}, {y}: {a} and {b}");
    }
}

#[test]
fn a_shape_casts_a_shadow_of_itself() {
    let shadow = Shadow {
        x: 300.0,
        y: 100.0,
        blur: 8.0,
        color: RED,
    };
    let node = Node {
        shadow: Some(shadow),
        ..disc(WHITE, [200.0, 200.0, 200.0, 200.0])
    };
    let picture = drawn(std::slice::from_ref(&node));
    assert_eq!(pixel(&picture, 300, 300), [255; 4]);
    assert!(close(pixel(&picture, 600, 400), [255, 0, 0, 255], 1));
    assert_eq!(pixel(&picture, 515, 315), [0, 0, 0, 255], "a corner");
    let mut turned = node;
    turned.anchor = [0.5, 0.5];
    turned.x = 700.0;
    turned.y = 500.0;
    turned.rotate = 90.0;
    let picture = drawn(&[turned]);
    assert!(close(pixel(&picture, 600, 800), [255, 0, 0, 255], 1));
}

#[test]
fn a_glow_adds_light_around_a_shape() {
    let ground = block(Color([0.2, 0.2, 0.2, 1.0]), [0.0, 0.0, 1920.0, 1080.0]);
    let node = Node {
        glow: Some(Glow {
            blur: 60.0,
            color: Some(Color([0.0, 0.5, 1.0, 1.0])),
            strength: 1.5,
        }),
        ..disc(WHITE, [800.0, 400.0, 200.0, 200.0])
    };
    let picture = drawn(&[ground, node]);
    let near = pixel(&picture, 900, 390);
    assert!(
        near[2] > near[1] && near[1] > near[0] && near[0] == 51,
        "{near:?}"
    );
    assert_eq!(pixel(&picture, 900, 500), [255; 4]);
    assert_eq!(pixel(&picture, 100, 100), [51, 51, 51, 255]);
}

#[test]
fn a_pane_blurs_what_is_behind_it() {
    let edge = block(WHITE, [0.0, 0.0, 960.0, 1080.0]);
    let mut pane =
        Node::rect(Fill::Solid(Color([0.0, 0.0, 0.0, 0.0]))).at(760.0, 340.0, 400.0, 400.0);
    pane.backdrop_blur = 40.0;
    let picture = drawn(&[edge, pane]);
    assert!((grey(&picture, 960, 540) - 128).abs() <= 3);
    let past = grey(&picture, 1000, 540);
    assert!((30..60).contains(&past), "{past}");
    assert_eq!(grey(&picture, 1000, 300), 0, "above the pane");
    assert_eq!(grey(&picture, 940, 300), 255);
}

#[test]
fn a_tilted_box_is_seen_in_perspective() {
    let mut node = block(WHITE, [960.0, 540.0, 800.0, 400.0]);
    node.anchor = [0.5, 0.5];
    node.tilt = Some(Tilt {
        x: 0.0,
        y: 50.0,
        perspective: 1200.0,
    });
    let picture = drawn(std::slice::from_ref(&node));
    let height = |x: u32| (0..1080).filter(|y| grey(&picture, x, *y) > 128).count();
    let (left, middle, right) = (height(700), height(960), height(1140));
    assert!(left > 440 && right < 360, "{left} {middle} {right}");
    assert!(middle.abs_diff(400) <= 1, "{middle}");
    node.tilt = Some(Tilt {
        x: 0.0,
        y: 0.0,
        perspective: 1200.0,
    });
    let flat = drawn(&[node]);
    assert!((ink(&flat) - 320_000.0).abs() < 50.0);
}

#[test]
fn a_dash_and_its_ends_are_as_long_as_told() {
    let line = |cap| {
        let stroke = Stroke {
            cap,
            dash: vec![40.0, 60.0],
            ..Stroke::new(20.0, Fill::Solid(WHITE))
        };
        let shape = Shape::new(Outline::Path("M100 500H1099".into())).stroked(stroke);
        ink(&drawn(&[Node::shape(shape)]))
    };
    let butt = 10.0 * 40.0 * 20.0;
    assert!((line(Cap::Butt) - butt).abs() < 20.0);
    assert!((line(Cap::Square) - butt - 10.0 * 400.0).abs() < 20.0);
    let round = 10.0 * std::f64::consts::PI * 100.0;
    eprintln!("DASH {} {}", line(Cap::Round) - butt, round);
    assert!((line(Cap::Round) - butt - round).abs() < 40.0);
}

#[test]
fn a_ring_piece_covers_its_share() {
    let sector = Sector {
        inner: Some(100.0),
        from: 0.0,
        to: 90.0,
        radius: 0.0,
    };
    let shape = Shape::new(Outline::Sector(sector)).filled(Fill::Solid(WHITE));
    let picture = drawn(&[Node::shape(shape).at(500.0, 300.0, 400.0, 400.0)]);
    let expected = std::f64::consts::PI * (200.0 * 200.0 - 100.0 * 100.0) / 4.0;
    assert!((ink(&picture) - expected).abs() < 0.003 * expected);
    assert_eq!(grey(&picture, 800, 400), 255, "up and to the right");
}

#[test]
fn dots_are_round_and_as_large_as_told() {
    let points: Vec<[f64; 2]> = (0..100)
        .map(|index| [100.0 + 15.0 * f64::from(index), 400.0])
        .collect();
    let dots = |size| {
        let particles = Particles {
            points: points.clone().into(),
            size,
            colors: vec![WHITE],
        };
        ink(&drawn(&[Node::new(NodeContent::Particles(particles))]))
    };
    for size in [1.0, 2.0, 5.0, 10.0] {
        let expected = 25.0 * std::f64::consts::PI * size * size;
        let own = dots(size);
        assert!((own - expected).abs() < 0.08 * expected, "{size}: {own}");
    }
}

fn shader(wgsl: &str) -> Node {
    Node::new(NodeContent::Shader(Box::new(Shader {
        wgsl: wgsl.into(),
        params: vec![0.25],
        seconds: 0.5,
    })))
}

#[test]
fn a_shader_colours_its_box() {
    let node = shader(
        "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f { return vec4f(uv.x, param(0), t, 1.0); }",
    );
    let picture = drawn(&[node.at(400.0, 200.0, 1000.0, 500.0)]);
    assert!(close(pixel(&picture, 900, 400), [128, 64, 128, 255], 1));
    assert_eq!(pixel(&picture, 399, 400), [0, 0, 0, 255]);
}

#[test]
fn a_wrong_shader_is_an_error_and_no_crash() {
    let mut stage = Stage::new();
    let wrong = shader("fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f { return uv; }");
    let refused = stage.try_draw(&[wrong], &FrameSet::default());
    let message = refused.expect_err("an error").to_string();
    assert!(message.contains("shader is wrong in line 1"), "{message}");
    let picture = stage.draw(&[block(WHITE, [0.0, 0.0, 10.0, 10.0])]);
    assert_eq!(grey(&picture, 5, 5), 255);
}

#[test]
fn a_picture_shows_the_part_in_focus() {
    let photo = painted(
        (200, 100),
        |x, _| if x < 50 { [255; 4] } else { [255, 0, 0, 255] },
    );
    let node = |focus| {
        Node::new(NodeContent::Image {
            picture: PictureRef::File("photo.png".to_owned()),
            fit: Fit::Cover,
            radius: 0.0,
            focus,
        })
        .at(200.0, 200.0, 400.0, 400.0)
    };
    let mut entries = frames(&[]);
    let slot = Slot::Node {
        sample: 0,
        picture: 0,
    };
    let id = LayerId {
        item: "drawing".to_owned(),
        slot,
    };
    entries.0.push((id, photo));
    let mut stage = Stage::new();
    let mut left = |focus| {
        let picture = stage.try_draw(&[node(focus)], &entries);
        pixel(&picture.expect("a picture"), 210, 400)
    };
    assert_eq!(left([0.0, 0.5]), [255; 4]);
    assert_eq!(left([1.0, 0.5]), [255, 0, 0, 255]);
}

/// Everything there is, moving.
fn scene(seconds: f64) -> Vec<Node> {
    let turn = seconds * 40.0;
    let mut card = block(GREY, [500.0, 400.0, 300.0, 200.0]);
    card.tilt = Some(Tilt {
        x: turn,
        y: turn / 2.0,
        perspective: 900.0,
    });
    card.shadow = Some(Shadow {
        x: 0.0,
        y: 20.0,
        blur: 40.0,
        color: RED,
    });
    let mut light = disc(RED, [900.0 + turn, 300.0, 300.0, 300.0]);
    light.blend = Blend::Screen;
    light.glow = Some(Glow {
        blur: 50.0,
        color: None,
        strength: 0.8,
    });
    let mut pane = block(WHITE.with_opacity(0.2), [700.0, 200.0, 500.0, 500.0]);
    pane.backdrop_blur = 12.0 + turn / 10.0;
    let confetti = Node::new(NodeContent::Confetti(Box::new(Confetti {
        seconds,
        seed: 3,
        count: 200,
        origin: [0.5, 0.6],
        angle: 90.0,
        spread: 80.0,
        velocity: 1.5,
        size: 1.4,
        colors: vec![WHITE, RED],
    })));
    let mut faded = Node::group(vec![
        disc(WHITE, [1300.0, 600.0, 200.0, 200.0]),
        disc(RED, [1400.0, 600.0, 200.0, 200.0]),
    ]);
    faded.opacity = 0.3 + seconds / 10.0;
    vec![card, light, pane, confetti, faded]
}

#[test]
fn a_picture_depends_on_nothing_but_its_moment() {
    let moments = [0.0, 0.4, 0.8, 1.2, 1.6, 2.0];
    let mut in_order = Stage::new();
    let expected = moments.map(|seconds| in_order.draw(&scene(seconds)));
    let mut out_of_order = Stage::new();
    for index in [3, 0, 5, 1, 4, 2, 3, 0] {
        let picture = out_of_order.draw(&scene(moments[index]));
        assert!(picture == expected[index], "at {} s", moments[index]);
    }
}

#[test]
fn a_still_drawing_is_kept() {
    let mut stage = Stage::new();
    let list = stage.resolver.resolve(&scene(0.7), CANVAS).expect("nodes");
    let content = Content::Nodes(smallvec![Arc::clone(&list)]);
    let plan = plan(CANVAS, vec![layer("drawing", content)]);
    let mut picture = || {
        let drawn = stage
            .compositor
            .read_back(&plan, &FrameSet::default(), CANVAS);
        drawn.expect("a picture")
    };
    assert!(picture() == picture());
}
