//! Nodes through the painter: shapes, texts, SVG files and pictures.

mod common;

use std::sync::Arc;

use common::{CANVAS, compositor, frames, layer, packed, painted, pixel, plan};
use smallvec::smallvec;
use uncut_core::moves::Motion;
use uncut_media::test_support::{open, tools};
use uncut_media::{MediaTime, first_able, pipe_decoders};
use uncut_render::{Content, FramePlan, FrameSet, Layer, LayerId, Picture, Slot, drawing_decoders};
use uncut_scene::{
    Color, Fill, Fit, FontName, Fonts, Node, NodeContent, Outline, PictureRef, Resolver, Shape,
    Stroke, TextAlign, TextNode, TextStyle, TextWidth,
};

const WHITE: Color = Color([1.0; 4]);

fn resolved(nodes: &[Node]) -> Layer {
    let list = Resolver::new(Fonts::load(&[])).resolve(nodes, CANVAS);
    layer(
        "drawing",
        Content::Nodes(smallvec![list.expect("nodes that can be drawn")]),
    )
}

fn on_black(layer: Layer) -> FramePlan {
    plan(CANVAS, vec![layer])
}

fn drawn(nodes: &[Node]) -> Picture {
    let picture = compositor().read_back(&on_black(resolved(nodes)), &FrameSet::default(), CANVAS);
    picture.expect("a picture")
}

fn grey(picture: &Picture, x: u32, y: u32) -> i32 {
    i32::from(pixel(picture, x, y)[0])
}

/// How many pixels are covered, counting parts.
fn ink(picture: &Picture) -> f64 {
    let pixels = picture.rgba.as_chunks::<4>().0.iter();
    pixels.map(|pixel| f64::from(pixel[0]) / 255.0).sum()
}

fn ellipse(x: f64, y: f64, w: f64, h: f64) -> Node {
    let shape = Shape::new(Outline::Ellipse).filled(Fill::Solid(WHITE));
    Node::shape(shape).at(x, y, w, h)
}

fn svg(markup: &str) -> Node {
    Node::new(NodeContent::Svg {
        markup: markup.into(),
    })
}

fn letters(text: &str, size: f64) -> TextNode {
    TextNode {
        text: text.into(),
        style: TextStyle {
            fonts: Arc::new([
                FontName::named("DM Sans"),
                FontName::System,
                FontName::AnySans,
            ]),
            size,
            weight: 700.0,
            italic: false,
            line_height: 1.2,
            letter_spacing: 0.0,
            tabular: false,
            align: TextAlign::Left,
            width: TextWidth::UpTo(1800.0),
            max_lines: None,
        },
        spans: Arc::new([]),
        fill: Fill::Solid(WHITE),
        stroke: None,
        shadow: None,
        panel: None,
        parts: Vec::new(),
    }
}

fn text(node: TextNode) -> Node {
    Node::new(NodeContent::Text(Box::new(node)))
}

#[test]
fn letters_without_an_italic_font_lean_to_the_right() {
    let mut node = letters("l", 400.0);
    node.style.italic = true;
    let picture = drawn(&[text(node).at(200.0, 200.0, 0.0, 0.0)]);
    let middle = |rows: std::ops::Range<u32>| {
        let places = rows.flat_map(|y| (0..CANVAS.0).map(move |x| (x, y)));
        let lit: Vec<_> = places
            .filter(|(x, y)| pixel(&picture, *x, *y)[0] > 128)
            .map(|(x, _)| f64::from(x))
            .collect();
        lit.iter().sum::<f64>() / lit.len() as f64
    };
    let (top, bottom) = (middle(320..340), middle(540..560));
    assert!(top - bottom > 30.0, "{top} above {bottom}");
}

#[test]
fn shapes_cover_their_area() {
    let picture = drawn(&[ellipse(200.0, 100.0, 600.0, 400.0)]);
    let expected = std::f64::consts::PI * 300.0 * 200.0;
    assert!((ink(&picture) - expected).abs() < 0.002 * expected);
    let ring = Shape::new(Outline::Ellipse).stroked(Stroke::new(10.0, Fill::Solid(WHITE)));
    let ring = Node::shape(ring).at(200.0, 100.0, 400.0, 400.0);
    let expected = std::f64::consts::TAU * 200.0 * 10.0;
    assert!((ink(&drawn(&[ring])) - expected).abs() < 0.005 * expected);
}

#[test]
fn a_linear_gradient_touches_the_corners() {
    let stops = vec![(0.0, Color([0.0, 0.0, 0.0, 1.0])), (1.0, WHITE)];
    let ground = Node::rect(Fill::Linear { angle: 90.0, stops }).at(0.0, 0.0, 1920.0, 1080.0);
    let picture = drawn(&[ground]);
    assert!(grey(&picture, 0, 500) <= 1 && grey(&picture, 1919, 500) >= 254);
    assert!((grey(&picture, 960, 500) - 128).abs() <= 1);
    assert_eq!(grey(&picture, 700, 0), grey(&picture, 700, 1079));
}

#[test]
fn a_group_fades_as_one() {
    let mut group = Node::group(vec![
        ellipse(100.0, 100.0, 400.0, 400.0),
        ellipse(200.0, 100.0, 400.0, 400.0),
    ]);
    group.opacity = 0.5;
    let picture = drawn(&[group]);
    assert!((grey(&picture, 150, 300) - 128).abs() <= 1);
    assert!(
        (grey(&picture, 350, 300) - 128).abs() <= 1,
        "where the two overlap"
    );
}

#[test]
fn a_blur_spreads_and_keeps_the_amount() {
    let mut soft = Node::rect(Fill::Solid(WHITE)).at(600.0, 300.0, 400.0, 400.0);
    let sharp = ink(&drawn(&[soft.clone()]));
    soft.blur = 16.0;
    let picture = drawn(&[soft]);
    assert!((ink(&picture) - sharp).abs() < 0.01 * sharp);
    assert!((grey(&picture, 600, 500) - 128).abs() <= 3);
    assert!((grey(&picture, 584, 500) - 40).abs() <= 3);
}

#[test]
fn letters_are_drawn_where_they_were_laid() {
    let node = text(letters("Hamburg", 200.0)).at(300.0, 200.0, 1200.0, 240.0);
    let picture = drawn(&[node]);
    let covered = ink(&picture);
    assert!((15_000.0..60_000.0).contains(&covered), "{covered}");
    let rows = (0..1080).filter(|y| (0..1920).any(|x| grey(&picture, x, *y) > 128));
    let rows: Vec<u32> = rows.collect();
    let (first, last) = (rows[0], rows[rows.len() - 1]);
    assert!(
        (200..320).contains(&first) && (380..440).contains(&last),
        "{first} to {last}"
    );
}

#[test]
fn an_emoji_keeps_its_colours() {
    let picture = drawn(&[text(letters("🍎", 300.0)).at(300.0, 200.0, 500.0, 360.0)]);
    let pixels = picture.rgba.as_chunks::<4>().0;
    let red = pixels
        .iter()
        .filter(|p| p[0] > 180 && p[1] < 90 && p[2] < 90)
        .count();
    assert!(red > 5000, "{red}");
}

#[test]
fn an_svg_is_sharp_at_the_size_it_is_shown() {
    let markup = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
        <rect width="5" height="10" fill="white"/></svg>"#;
    let picture = drawn(&[svg(markup).at(100.0, 100.0, 800.0, 800.0)]);
    assert_eq!(grey(&picture, 498, 500), 255);
    assert_eq!(grey(&picture, 502, 500), 0);
    assert!((ink(&picture) - 400.0 * 800.0).abs() < 900.0);
}

#[test]
fn an_svg_that_reaches_for_a_file_is_refused() {
    for href in [
        "/etc/passwd",
        "file:///tmp/a.png",
        "http://example.com/a.png",
        "../a.png",
    ] {
        let markup = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><image href="{href}" width="9" height="9"/></svg>"#
        );
        let nodes = [svg(&markup).at(0.0, 0.0, 90.0, 90.0)];
        let resolved = Resolver::new(Fonts::load(&[])).resolve(&nodes, CANVAS);
        assert!(resolved.is_err(), "{href}");
    }
}

fn picture_node(fit: Fit, radius: f64) -> Node {
    Node::new(NodeContent::Image {
        picture: PictureRef::File("photo.png".to_owned()),
        fit,
        radius,
        focus: [0.5; 2],
    })
    .at(200.0, 200.0, 400.0, 400.0)
}

fn with_photo(node: Node) -> Picture {
    let photo = painted((200, 100), |x, _| {
        if !(50..150).contains(&x) {
            [255, 0, 0, 255]
        } else {
            [255; 4]
        }
    });
    let mut entries = frames(&[]);
    let id = LayerId {
        item: "drawing".to_owned(),
        slot: Slot::Node {
            sample: 0,
            picture: 0,
        },
    };
    entries.0.push((id, photo));
    let picture = compositor().read_back(&on_black(resolved(&[node])), &entries, CANVAS);
    picture.expect("a picture")
}

#[test]
fn a_picture_fits_its_box_in_three_ways() {
    let cover = with_photo(picture_node(Fit::Cover, 0.0));
    assert_eq!(pixel(&cover, 210, 400), [255; 4]);
    let contain = with_photo(picture_node(Fit::Contain, 0.0));
    assert_eq!(pixel(&contain, 210, 400), [255, 0, 0, 255]);
    assert_eq!(pixel(&contain, 400, 250), [0, 0, 0, 255]);
    let fill = with_photo(picture_node(Fit::Fill, 0.0));
    assert_eq!(pixel(&fill, 210, 210), [255, 0, 0, 255]);
    assert_eq!(pixel(&fill, 400, 590), [255; 4]);
    let round = with_photo(picture_node(Fit::Fill, 100.0));
    assert_eq!(pixel(&round, 203, 203), [0, 0, 0, 255]);
}

#[test]
fn a_move_turns_and_grows_about_the_middle() {
    let bar = Node::rect(Fill::Solid(WHITE)).at(860.0, 530.0, 200.0, 20.0);
    let mut layer = resolved(&[bar]);
    layer.motion = Motion {
        rotate: Some(90.0),
        scale: 2.0,
        dx: 100.0,
        ..Motion::default()
    };
    let picture = compositor().read_back(&on_black(layer), &FrameSet::default(), CANVAS);
    let picture = picture.expect("a picture");
    assert!((ink(&picture) - 16_000.0).abs() < 50.0);
    assert_eq!(grey(&picture, 1060, 345), 255);
    assert_eq!(grey(&picture, 1060, 735), 255);
    assert_eq!(grey(&picture, 1035, 540), 0);
}

#[test]
fn a_kept_drawing_looks_like_a_fresh_one() {
    let node = text(letters("Kept", 160.0)).at(300.0, 200.0, 1200.0, 200.0);
    let mut layer = resolved(&[node]);
    let mut compositor = compositor();
    let mut picture = |layer: &Layer| {
        let plan = on_black(layer.clone());
        compositor
            .read_back(&plan, &FrameSet::default(), CANVAS)
            .expect("a picture")
    };
    let first = picture(&layer);
    assert!(first == picture(&layer));
    layer.motion.dx = 40.0;
    let moved = picture(&layer);
    assert!(first != moved);
    layer.motion.dx = 0.0;
    assert!(first == picture(&layer));
}

#[test]
fn sub_frames_are_averaged() {
    let bar = |x| resolved(&[Node::rect(Fill::Solid(WHITE)).at(x, 100.0, 100.0, 100.0)]);
    let lists = [bar(100.0), bar(200.0), bar(300.0), bar(300.0)].map(|layer| match layer.content {
        Content::Nodes(lists) => lists[0].clone(),
        _ => unreachable!("nodes were resolved"),
    });
    let layer = layer("drawing", Content::Nodes(lists.into_iter().collect()));
    let picture = compositor().read_back(&on_black(layer), &FrameSet::default(), CANVAS);
    let picture = picture.expect("a picture");
    for (x, expected) in [(150, 64), (250, 64), (350, 128), (450, 0)] {
        assert!((grey(&picture, x, 150) - expected).abs() <= 1, "{x}");
    }
}

#[test]
fn an_svg_file_is_a_picture_for_whoever_asks_a_decoder() {
    let file = open("drawing.svg");
    let decoders = first_able(vec![
        pipe_decoders(&tools()),
        drawing_decoders(Fonts::load(&[])),
    ]);
    let picture = decoders
        .picture(&file, MediaTime::ZERO, Some((30, 30)))
        .expect("a picture");
    assert_eq!(Some(picture.source_size), file.info().map(|info| info.size));
    assert_eq!(picture.size.0.max(picture.size.1), 30);
    assert!(packed(&picture).iter().any(|byte| *byte > 0));
}
