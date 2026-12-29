use serde_json::Value;
use uncut_scene::{Color, Flex, Node, Place};

use crate::parts::{
    Css, Draw, MIDDLE, Posed, WHITE, back_out, column, ease_out, ellipse, evenly, in_the_middle_of,
    ink_on, sheet, text_in,
};
use crate::words::{Words, fit_all, fit_size};

const GROUND: Css = Css("#0A0A0BCC");
const MOST: usize = 8;
const TEXT_ADVANCE: f64 = 0.55;
const DETAIL_ADVANCE: f64 = 0.52;

struct Step<'a> {
    text: &'a str,
    detail: &'a str,
    /// How far it is there, and faded back behind the next one.
    shown: f64,
    dimmed: f64,
}

/// Where the rows are and how large their words.
struct Rows {
    k: f64,
    left: f64,
    top: f64,
    height: f64,
    /// Of the number's dot.
    dot: f64,
    text_size: f64,
    detail_size: f64,
}

pub fn draw(draw: &Draw) -> Node {
    let k = draw.against(820.0, 560.0);
    let steps = steps(draw);
    let title = draw.props.text("title");
    let accent = draw.color("color", draw.accent());
    let ink = draw.color("text", WHITE).color();
    let pad = 44.0 * k;
    let room = draw.w - 2.0 * pad;
    let title_size = fit_size(title, 46.0 * k, room, TEXT_ADVANCE);
    let title_height = if title.is_empty() {
        0.0
    } else {
        title_size * 1.1 + 22.0 * k
    };
    let rows = Rows::new(draw, &steps, title_height, k);
    let title_words = Words::new(title, title_size, 800.0, ink);
    let title_words = title_words.line_height(1.1).spaced(-0.01);
    let mut parts = vec![
        sheet(
            draw.area(),
            28.0 * k,
            draw.color("background", GROUND).color(),
        ),
        title_words.at(pad, rows.top - title_height),
    ];
    parts.extend(rows.line(&steps, ink, accent.color()));
    for (index, step) in steps.iter().enumerate() {
        parts.push(rows.number(index, step, accent));
        parts.push(rows.words(index, step, ink));
    }
    let card = ease_out(draw.share(0.0, 0.35));
    let card = draw
        .whole(parts)
        .faded(card)
        .shifted(0.0, (1.0 - card) * 18.0 * k);
    draw.whole(vec![card])
}

fn steps<'a>(draw: &Draw<'a>) -> Vec<Step<'a>> {
    let props = draw.props;
    let list = props.list("steps");
    let list = &list[..list.len().min(MOST)];
    let start = props.number("start", 0.4).clamp(0.0, 30.0);
    let pace = props.number("step", 0.8).clamp(0.1, 10.0);
    let at = |index: usize| start + index as f64 * pace;
    let step = |(index, step): (usize, &'a Value)| {
        let is_followed = !props.is_off("focus") && index + 1 < list.len();
        Step {
            text: step.as_str().unwrap_or_else(|| text_in(step, "text")),
            detail: text_in(step, "detail"),
            shown: ease_out(draw.share(at(index), 0.4)),
            dimmed: if is_followed {
                ease_out(draw.share(at(index + 1), 0.3))
            } else {
                0.0
            },
        }
    };
    list.iter().enumerate().map(step).collect()
}

impl Rows {
    fn new(draw: &Draw, steps: &[Step], title_height: f64, k: f64) -> Self {
        let pad = 44.0 * k;
        let count = steps.len().max(1) as f64;
        let room = draw.h - 2.0 * pad - title_height;
        let height = (112.0 * k).min(room / count).max(1.0);
        let dot = (height * 0.6).min(62.0 * k);
        let width = (draw.w - 2.0 * pad - dot - 28.0 * k).max(1.0);
        let has_details = steps.iter().any(|step| !step.detail.is_empty());
        let texts = steps.iter().map(|step| step.text);
        let details = steps.iter().map(|step| step.detail);
        let fitting = fit_all(texts, 38.0 * k, width, TEXT_ADVANCE);
        let fitting_detail = fit_all(details, 27.0 * k, width, DETAIL_ADVANCE);
        let own = title_height + steps.len() as f64 * height;
        Self {
            k,
            left: pad,
            top: (draw.h - own) / 2.0 + title_height,
            height,
            dot,
            text_size: fitting.min(height * if has_details { 0.32 } else { 0.4 }),
            detail_size: fitting_detail.min(height * 0.23),
        }
    }

    fn middle(&self, index: usize) -> f64 {
        self.top + (index as f64 + 0.5) * self.height
    }

    /// Between the numbers, growing with the steps.
    fn line(&self, steps: &[Step], ink: Color, accent: Color) -> Vec<Node> {
        let Some(last) = steps.len().checked_sub(1).filter(|last| *last > 0) else {
            return Vec::new();
        };
        let width = (4.0 * self.k).max(1.0);
        let grown: f64 = steps[1..].iter().map(|step| step.shown).sum();
        let line = |rows: f64, color: Color| {
            let x = self.left + (self.dot - width) / 2.0;
            let area = [x, self.middle(0), width, rows * self.height];
            sheet(area, width / 2.0, color)
        };
        vec![
            line(last as f64, ink.with_opacity(0.16)),
            line(grown, accent),
        ]
    }

    fn number(&self, index: usize, step: &Step, accent: Css) -> Node {
        let size = self.dot;
        let whole = [0.0, 0.0, size, size];
        let number = (index + 1).to_string();
        let number = Words::new(number, size * 0.46, 800.0, ink_on(accent).color());
        Node::group(vec![
            ellipse(whole, accent.color()),
            in_the_middle_of(whole, vec![number.node()]),
        ])
        .at(self.left, self.middle(index) - size / 2.0, size, size)
        .posed_there(MIDDLE, evenly(back_out(step.shown).max(0.0)), 0.0)
        .faded(step.shown)
    }

    fn words(&self, index: usize, step: &Step, ink: Color) -> Node {
        let text = Words::new(step.text, self.text_size, 700.0, ink);
        let mut lines = vec![text.line_height(1.15).node()];
        if !step.detail.is_empty() {
            let detail = Words::new(step.detail, self.detail_size, 500.0, ink.with_opacity(0.6));
            lines.push(detail.line_height(1.2).node());
        }
        let lines = Flex {
            justify: Place::Center,
            ..column(4.0 * self.k, lines)
        };
        let left = self.left + self.dot + 28.0 * self.k;
        Node {
            h: Some(self.height),
            ..Node::flex(lines)
        }
        .moved(left, self.middle(index) - self.height / 2.0)
        .shifted((1.0 - step.shown) * -22.0 * self.k, 0.0)
        .faded(step.shown * (1.0 - 0.5 * step.dimmed))
    }
}
