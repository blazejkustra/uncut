use std::fmt::Write as _;

use uncut_scene::{Color, Fill, Flex, Node, Place, Shape};

use crate::parts::{
    Css, Draw, MIDDLE, Posed, WHITE, back_out, column, drop_shadow, ease_out, evenly, on_a_sheet,
    path, row, shadow, white,
};
use crate::words::{Words, fit_size, strike_of};

const RED: Css = Css("#FF3B30");
const STYLES: [&str; 3] = ["tag", "pill", "burst"];
const PRICE_ADVANCE: f64 = 0.58;
const LABEL_ADVANCE: f64 = 0.66;
const SPIKES: u32 = 36;
/// When the tag hangs still, in seconds.
const STILL: f64 = 1.4;

struct Tag<'a> {
    draw: &'a Draw<'a>,
    price: &'a str,
    was: &'a str,
    label: &'a str,
    color: Color,
    ink: Color,
}

pub fn draw(draw: &Draw) -> Node {
    let tag = Tag {
        draw,
        price: draw.props.text("price"),
        was: draw.props.text("was"),
        label: draw.props.text("label"),
        color: draw.color("color", RED).color(),
        ink: draw.color("text", WHITE).color(),
    };
    let node = match draw.props.one_of("style", &STYLES) {
        "burst" => tag.burst(),
        "pill" => tag.pill(),
        _ => tag.hanging(),
    };
    draw.whole(vec![node])
}

impl Tag<'_> {
    fn words(&self, text: &str, size: f64, weight: f64, opacity: f64) -> Words {
        Words::new(text, size, weight, self.ink.with_opacity(opacity))
    }

    /// The price before, struck through.
    fn before(&self, size: f64, opacity: f64) -> Option<Node> {
        let words = self.words(self.was, size, 600.0, 1.0);
        let words = words.struck(strike_of(size)).node().faded(opacity);
        (!self.was.is_empty()).then_some(words)
    }

    fn label(&self, words: impl FnOnce() -> Words) -> Option<Node> {
        (!self.label.is_empty()).then(|| words().node())
    }

    fn burst(&self) -> Node {
        let side = self.draw.w.min(self.draw.h);
        let pop = back_out(self.draw.share(0.0, 0.45)).max(0.0);
        let label = self.label(|| {
            let size = fit_size(self.label, side * 0.11, side * 0.6, LABEL_ADVANCE);
            self.words(self.label, size, 800.0, 1.0).spaced(0.08)
        });
        let size = fit_size(self.price, side * 0.3, side * 0.66, PRICE_ADVANCE);
        let price = self.words(self.price, size, 900.0, 1.0).line_height(1.0);
        let lines = [label, Some(price.node()), self.before(side * 0.1, 0.8)];
        let lines = centred(0.0, lines).at(0.0, 0.0, side, side);
        let star = path(spikes(side), Some(self.color), None);
        let [x, y] = [(self.draw.w - side) / 2.0, (self.draw.h - side) / 2.0];
        Node::group(vec![star, lines])
            .at(x, y, side, side)
            .posed_there(MIDDLE, evenly(pop), -10.0 * pop)
    }

    fn pill(&self) -> Node {
        let height = (self.draw.h * 0.6).min(self.draw.w * 0.34);
        let label = self.label(|| {
            let words = self.words(self.label, height * 0.24, 800.0, 1.0);
            words.spaced(0.08)
        });
        let left = height * if label.is_some() { 0.14 } else { 0.42 };
        let label = label.map(|label| {
            let [down, across] = [height * 0.12, height * 0.22];
            let around = Flex {
                padding: [down, across, down, across],
                panel: Some(Shape::rounded(height / 2.0).filled(Fill::Solid(white(0.22)))),
                ..row(0.0, vec![label])
            };
            Node::flex(around)
        });
        let price = self.words(self.price, height * 0.5, 900.0, 1.0).node();
        let parts = [label, self.before(height * 0.3, 0.75), Some(price)];
        let parts = Flex {
            padding: [0.0, height * 0.42, 0.0, left],
            ..row(height * 0.22, parts.into_iter().flatten().collect())
        };
        let pop = 0.6 + 0.4 * back_out(self.draw.share(0.0, 0.35));
        let pill = Node {
            h: Some(height),
            ..on_a_sheet(parts, height / 2.0, self.color)
        };
        let pill = pill.shaded(shadow(height * 0.08, height * 0.3, 0.25));
        let pill = pill.posed(MIDDLE, evenly(pop), 0.0);
        self.draw.in_the_middle(pill)
    }

    /// A card with a pointed end that swings from its hole.
    fn hanging(&self) -> Node {
        let height = self.draw.h.min(self.draw.w * 0.6);
        let width = self.draw.w.min(height * 1.75);
        let tip = height * 0.36;
        let hole = [tip * 0.62, height / 2.0];
        let room = width - tip - height * 0.22;
        let label = self.label(|| {
            let size = fit_size(self.label, height * 0.15, room, LABEL_ADVANCE);
            self.words(self.label, size, 800.0, 0.9).spaced(0.1)
        });
        let is_alone = self.was.is_empty() && self.label.is_empty();
        let most = height * if is_alone { 0.48 } else { 0.4 };
        let size = fit_size(self.price, most, room, PRICE_ADVANCE);
        let price = self.words(self.price, size, 900.0, 1.0);
        let price = price.line_height(1.0).spaced(-0.02).node();
        let lines = [label, Some(price), self.before(height * 0.15, 0.75)];
        let left = tip + height * 0.06;
        let lines = centred(height * 0.01, lines);
        let radius = height * 0.065;
        let [x, y] = [hole[0] - radius, hole[1]];
        let across = 2.0 * radius;
        let circle = format!(
            "M{x} {y}a{radius} {radius} 0 1 1 {across} 0a{radius} {radius} 0 1 1 {} 0Z",
            -across
        );
        let arrived = ease_out(self.draw.share(0.0, 0.3));
        let [x, y] = [(self.draw.w - width) / 2.0, (self.draw.h - height) / 2.0];
        Node::group(vec![
            path(outline(width, height, tip), Some(self.color), None),
            path(circle, Some(WHITE.color()), None),
            lines.at(left, 0.0, width - left - height * 0.16, height),
        ])
        .at(x, y, width, height)
        .posed_there([hole[0] / width, 0.5], evenly(1.0), swing(self.draw))
        .shifted(0.0, (1.0 - arrived) * -height * 0.2)
        .shaded(drop_shadow(height * 0.05, height * 0.12, 0.3))
        .faded(arrived)
    }
}

fn centred(gap: f64, lines: [Option<Node>; 3]) -> Node {
    Node::flex(Flex {
        align: Place::Center,
        justify: Place::Center,
        ..column(gap, lines.into_iter().flatten().collect())
    })
}

/// Degrees, less with every swing.
fn swing(draw: &Draw) -> f64 {
    let seconds = draw.local / draw.fps;
    if seconds >= STILL {
        return 0.0;
    }
    -16.0 * libm::exp(-3.6 * seconds) * libm::cos(8.0 * seconds)
}

fn spikes(side: f64) -> String {
    let mut data = String::new();
    for index in 0..SPIKES {
        let (sin, cos) = libm::sincos((f64::from(index) * 10.0 - 90.0).to_radians());
        let reach = side * if index % 2 == 1 { 0.41 } else { 0.5 };
        let step = if index == 0 { 'M' } else { 'L' };
        let _ = write!(
            data,
            "{step}{} {}",
            side / 2.0 + reach * cos,
            side / 2.0 + reach * sin
        );
    }
    data.push('Z');
    data
}

fn outline(w: f64, h: f64, tip: f64) -> String {
    let r = h * 0.12;
    format!(
        "M{tip} 0H{}A{r} {r} 0 0 1 {w} {r}V{}A{r} {r} 0 0 1 {} {h}H{tip}L0 {}Z",
        w - r,
        h - r,
        w - r,
        h / 2.0
    )
}
