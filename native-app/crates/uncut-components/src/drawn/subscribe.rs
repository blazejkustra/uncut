use uncut_scene::{Flex, Node};

use crate::glyphs::{outlines, pointer};
use crate::parts::{
    Css, Draw, MIDDLE, Posed, WHITE, back_out, dip, evenly, on_a_sheet, row, shadow,
};
use crate::words::Words;

const RED: Css = Css("#FF0033");
const PRESSED: Css = Css("#3A3A3F");
const BELL: &str = r#"<path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/>"#;

pub fn draw(draw: &Draw) -> Node {
    let props = draw.props;
    let at = props.number("pressAt", 1.0).max(0.0);
    let is_pressed = draw.local >= at * draw.fps;
    let height = draw.h * 0.8;
    let size = (height * 0.38).min(46.0 * draw.against(560.0, 140.0));
    let (label, ground) = if is_pressed {
        ("done", PRESSED)
    } else {
        ("label", draw.color("color", RED))
    };
    let mut inside = Vec::new();
    if is_pressed && !props.is_off("bell") {
        let bell = size * 1.1;
        inside.push(outlines(BELL, WHITE.color(), 2.0, [0.0, 0.0, bell, bell]));
    }
    let words = Words::new(props.text(label), size, 700.0, WHITE.color());
    inside.push(words.spaced(0.01).node());
    let side = height * 0.45;
    let button = Flex {
        padding: [0.0, side, 0.0, side],
        ..row(size * 0.5, inside)
    };
    let pop = 0.6 + 0.4 * back_out(draw.share(0.0, 0.3));
    let press = dip(draw.share(at, 0.25), 0.08);
    let button = Node {
        h: Some(height),
        ..on_a_sheet(button, height / 2.0, ground.color())
    };
    let button = button
        .shaded(shadow(height * 0.08, height * 0.28, 0.25))
        .posed(MIDDLE, evenly(pop * press), 0.0);
    let mut parts = vec![draw.in_the_middle(button)];
    if props.is("cursor") {
        let target = [draw.w / 2.0 + size, draw.h / 2.0];
        parts.extend(pointer(draw, at * draw.fps, target, height * 0.55));
    }
    draw.whole(parts)
}
