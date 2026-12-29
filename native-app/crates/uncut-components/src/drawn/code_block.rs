use uncut_scene::{Flex, Node, Place};

use crate::parts::{Css, Draw, border, border_width, clipped, column, sheet};
use crate::words::{Span, Words, strike_of};

const GROUND: Css = Css("#111113");
const EDGE: Css = Css("#2A2A2E");
/// How wide a letter is, in em.
const ADVANCE: f64 = 0.6;
const LINE: f64 = 1.5;
/// The room around the lines, in em, and that the file's name takes.
const AROUND: f64 = 1.8;
const NAME: f64 = 1.4;
const NAME_SCALE: f64 = 0.8;
const PROMPT: &str = "$ ";

pub fn draw(draw: &Draw) -> Node {
    let file = draw.props.text("file");
    let code = draw.props.text("code").replace('\r', "");
    let has_prompt = draw.props.is("prompt");
    let lines: Vec<&str> = code.split('\n').collect();
    let size = size_of(draw, &lines, file, has_prompt);
    let mut rows: Vec<Node> = Vec::new();
    if !file.is_empty() {
        let name = Words::new(file, size * NAME_SCALE, 400.0, draw.mute().color());
        let name = name.mono().line_height(LINE).node();
        let below = Flex {
            padding: [0.0, 0.0, 0.6 * NAME_SCALE * size, 0.0],
            ..column(0.0, vec![name])
        };
        rows.push(Node::flex(below));
    }
    rows.extend(lines.iter().map(|text| line(draw, text, size, has_prompt)));
    let edge = border_width(size * 0.05);
    let radius = (size * 0.6).min(draw.h / 2.0);
    let side = size * 0.9 + edge;
    let rows = Flex {
        justify: Place::Center,
        padding: [edge, side, edge, side],
        ..column(0.0, rows)
    };
    let rows = Node::flex(rows).at(0.0, 0.0, draw.w, draw.h);
    draw.whole(vec![
        sheet(draw.area(), radius, GROUND.color()),
        clipped(draw.area(), radius, vec![rows]),
        border(draw.area(), radius, edge, EDGE.color()),
    ])
}

/// The largest at which all of it fits.
fn size_of(draw: &Draw, lines: &[&str], file: &str, has_prompt: bool) -> f64 {
    let prompt = if has_prompt { PROMPT.len() } else { 0 };
    let longest = lines.iter().map(|line| line.chars().count() + prompt);
    let longest = longest.max().unwrap_or(0).max(1) as f64;
    let longest = longest.max(file.chars().count() as f64 * NAME_SCALE);
    let name = if file.is_empty() { 0.0 } else { NAME };
    let rows = lines.len() as f64 * LINE + name;
    let most = 64.0 * draw.against(760.0, 120.0).min(1.6);
    let fitting = (draw.h / (rows + AROUND)).min(draw.w / (longest * ADVANCE + AROUND));
    fitting.min(most).max(4.0)
}

/// Lines that start with a plus are new, those with a minus are gone.
fn line(draw: &Draw, text: &str, size: f64, has_prompt: bool) -> Node {
    let (added, removed) = (text.strip_prefix("+ "), text.strip_prefix("- "));
    let shown = added.or(removed).unwrap_or(text);
    let shown = if shown.is_empty() { " " } else { shown };
    let mute = draw.mute().color();
    let color = match (added, removed) {
        (Some(_), _) => draw.accent().color(),
        (_, Some(_)) => mute,
        _ => draw.fg().color(),
    };
    let prompt = Span {
        color: Some(mute),
        ..Span::default()
    };
    let mut words = Words::new("", size, 400.0, color).mono().line_height(LINE);
    if has_prompt {
        words = words.with_span(PROMPT, prompt);
    }
    words = words.with_span(shown, Span::default());
    if removed.is_some() {
        words = words.struck(strike_of(size));
    }
    words.node()
}
