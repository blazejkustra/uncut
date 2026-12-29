use uncut_scene::{Flex, Node, Place};

use crate::parts::{
    Css, DARK, Draw, MIDDLE, Posed, WHITE, ease_out, evenly, ink_on, on_a_sheet, row, shadow, sheet,
};
use crate::words::{Words, fit_size};

const GREEN: Css = Css("#3DDC84");
const STYLES: [&str; 3] = ["pill", "tape", "plain"];
/// How far a strip of tape is turned, in degrees.
const TILT: f64 = 3.0;

/// One of the two names.
struct Tag<'a> {
    text: &'a str,
    fill: Css<'a>,
    /// -1 on the left and 1 on the right.
    side: f64,
}

pub fn draw(draw: &Draw) -> Node {
    let k = draw.against(1720.0, 900.0);
    let is_low = draw.props.text("position") == "bottom";
    let after = draw.color("color", GREEN);
    let tags = [
        Tag {
            text: draw.props.text("before"),
            fill: WHITE,
            side: -1.0,
        },
        Tag {
            text: draw.props.text("after"),
            fill: after,
            side: 1.0,
        },
    ];
    let mut parts = Vec::new();
    if !draw.props.is_off("divider") {
        parts.push(divider(draw, k, is_low));
    }
    let shown = tags.iter().filter(|tag| !tag.text.is_empty());
    parts.extend(shown.map(|tag| tag.node(draw, k, is_low)));
    draw.whole(parts)
}

fn divider(draw: &Draw, k: f64, is_low: bool) -> Node {
    let grown = ease_out(draw.share(0.0, 0.45));
    let area = [draw.w / 2.0 - 3.0 * k, 0.0, 6.0 * k, draw.h];
    let from = if is_low { 1.0 } else { 0.0 };
    sheet(area, 3.0 * k, WHITE.color())
        .shaded(shadow(0.0, 16.0 * k, 0.4))
        .posed_there([0.5, from], [1.0, grown], 0.0)
}

impl Tag<'_> {
    fn node(&self, draw: &Draw, k: f64, is_low: bool) -> Node {
        let style = draw.props.one_of("style", &STYLES);
        let pad = 40.0 * k;
        let size = fit_size(self.text, 54.0 * k, draw.w / 2.0 - 3.0 * pad, 0.62);
        let is_left = self.side < 0.0;
        let ink = match style {
            "plain" => WHITE,
            _ if is_left => DARK,
            _ => ink_on(self.fill),
        };
        let dark = (style == "plain").then(|| shadow(2.0, 12.0, 0.45));
        let words = Words::new(self.text.to_uppercase(), size, 800.0, ink.color());
        let words = words.line_height(1.1).spaced(0.06).shaded(dark).node();
        let sheet = |[down, across]: [f64; 2], radius: f64| {
            let around = Flex {
                padding: [down * k, across * k, down * k, across * k],
                ..row(0.0, vec![words.clone()])
            };
            let sheet = on_a_sheet(around, radius * k, self.fill.color());
            sheet.shaded(shadow(6.0 * k, 18.0 * k, 0.25))
        };
        let tag = match style {
            "tape" => {
                let turned = self.side * TILT;
                sheet([10.0, 26.0], 0.0).posed(MIDDLE, evenly(1.0), turned)
            }
            "pill" => sheet([12.0, 30.0], 40.0),
            _ => words,
        };
        let slide = ease_out(draw.share(0.15, 0.45));
        let place = Flex {
            align: if is_low { Place::End } else { Place::Start },
            justify: if is_left { Place::Start } else { Place::End },
            ..row(0.0, vec![tag])
        };
        Node::flex(place)
            .at(pad, pad, draw.w - 2.0 * pad, draw.h - 2.0 * pad)
            .faded(slide)
            .shifted((1.0 - slide) * self.side * 40.0 * k, 0.0)
    }
}
