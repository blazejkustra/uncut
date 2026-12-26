use serde_json::Value;
use uncut_scene::{Color, Fill, Flex, Node, NodeContent, Place, Shape};

use crate::parts::{
    Css, Draw, Posed, border, border_width, clipped, column, ellipse, in_the_middle_of, row, sheet,
    text_in, white,
};
use crate::words::{Span, Words, baseline};

const GROUND: Css = Css("#101114");
const BAR: Css = Css("#1D1E22");
const TEXT: Css = Css("#ECECEE");
const QUIET: Css = Css("#8D8D94");
const TOOL: Css = Css("#7D7D85");
const TOOL_TEXT: Css = Css("#B9B9C0");
const RULE: Css = Css("#26262B");
const BLACK: Css = Css("#000000");
const DOTS: [Css; 3] = [Css("#FF5F57"), Css("#FEBC2E"), Css("#28C840")];
const LINE: f64 = 1.45;
/// How wide figures and other signs are in a number that changes, in em.
const FIGURE: f64 = 0.57;
const SIGN: f64 = 0.27;
const CLOCK_SIZE: f64 = 64.0;
const COUNT_SIZE: f64 = 22.0;
const COUNT_LINE: f64 = 1.2;

/// Where the run is.
struct State {
    /// Seconds of the log.
    at: f64,
    /// Seconds of the run.
    clock: f64,
    tokens: f64,
    is_done: bool,
}

pub fn draw(draw: &Draw) -> Node {
    let k = draw.against(470.0, 739.0);
    let state = state_of(draw);
    let radius = 18.0 * k;
    let bar = 44.0 * k;
    let (header, header_height) = header(draw, &state, k);
    let top = bar + header_height;
    let log = [0.0, top, draw.w, (draw.h - top).max(0.0)];
    let inside = vec![
        title_bar(draw, k, bar),
        header.moved(0.0, bar),
        lines(draw, &state, k, log),
    ];
    let edge = k.max(1.0);
    let around = [-edge, -edge, draw.w + 2.0 * edge, draw.h + 2.0 * edge];
    draw.whole(vec![
        border(around, radius + edge, edge, white(0.08)),
        sheet(draw.area(), radius, GROUND.color().with_opacity(0.94)),
        clipped(draw.area(), radius, inside),
    ])
}

fn state_of(draw: &Draw) -> State {
    let props = draw.props;
    let speed = props.number("speed", 1.0);
    let speed = if speed > 0.0 { speed } else { 1.0 };
    let at = props.number("srcAt", 0.0).max(0.0) + draw.local.max(0.0) / draw.fps * speed;
    let start = props.number("runStart", 0.0);
    let length = props.number("durationMs", f64::INFINITY).max(0.0) / 1000.0;
    let mut reached = props.list("tokens").iter().filter_map(|step| {
        let time = step.get("t")?.as_f64()?;
        let sum = step.get("cum")?.as_f64()?;
        (time <= at).then_some(sum)
    });
    State {
        at,
        clock: (at - start).clamp(0.0, length),
        tokens: reached.next_back().unwrap_or(0.0),
        is_done: length.is_finite() && at >= start + length,
    }
}

fn title_bar(draw: &Draw, k: f64, height: f64) -> Node {
    let line = border_width(k);
    let (inner, dot) = (height - line, 12.0 * k);
    let mut parts = vec![
        sheet([0.0, 0.0, draw.w, height], 0.0, BAR.color()),
        sheet([0.0, inner, draw.w, line], 0.0, BLACK.color()),
    ];
    for (index, color) in DOTS.iter().enumerate() {
        let x = 16.0 * k + index as f64 * (dot + 8.0 * k);
        parts.push(ellipse([x, (inner - dot) / 2.0, dot, dot], color.color()));
    }
    let left = 16.0 * k + 3.0 * (dot + 8.0 * k);
    let area = [left, 0.0, (draw.w - left - 68.0 * k).max(0.0), inner];
    let title = Words::new(draw.props.text("title"), 15.0 * k, 500.0, QUIET.color());
    let title = title.mono().line_height(LINE).node();
    let title = in_the_middle_of([0.0, 0.0, area[2], area[3]], vec![title]);
    parts.push(clipped(area, 0.0, vec![title]));
    Node::group(parts)
}

/// The model, the clock and the tokens, and how high all that is.
fn header(draw: &Draw, state: &State, k: f64) -> (Node, f64) {
    let left = 30.0 * k;
    let text = TEXT.color();
    let model = Words::new(draw.props.text("model"), 40.0 * k, 600.0, text);
    let model = model.line_height(1.0).spaced(-0.01);
    let clock_top = (26.0 + 40.0 + 20.0) * k;
    let clock = cells(&clock_label(state.clock), CLOCK_SIZE * k, 500.0, 1.0, text);
    let (count, count_height) = count(draw, state, k);
    let below = baseline(CLOCK_SIZE * k, 1.0) - baseline(COUNT_SIZE * k, COUNT_LINE);
    let numbers = Flex {
        align: Place::Start,
        ..row(28.0 * k, vec![clock, count.moved(0.0, below)])
    };
    let done_top = clock_top + (CLOCK_SIZE * k).max(below + count_height) + 14.0 * k;
    let done = if state.is_done {
        draw.props.text("doneLabel")
    } else {
        ""
    };
    let done = Words::new(done, 22.0 * k, 500.0, draw.accent().color());
    let line = border_width(k);
    let height = done_top + 48.0 * k + line;
    let parts = vec![
        model.at(left, 26.0 * k),
        Node::flex(numbers).moved(left, clock_top),
        done.line_height(1.25).at(left, done_top),
        sheet([0.0, height - line, draw.w, line], 0.0, RULE.color()),
    ];
    (Node::group(parts), height)
}

/// The tokens over what they are called.
fn count(draw: &Draw, state: &State, k: f64) -> (Node, f64) {
    let size = COUNT_SIZE * k;
    let number = cells(
        &grouped(state.tokens),
        size,
        400.0,
        COUNT_LINE,
        TEXT.color(),
    );
    let label = draw.props.text("tokenLabel");
    let words = Words::new(label, size, 400.0, QUIET.color());
    let lines = 1 + label.split('\n').count();
    let both = column(0.0, vec![number, words.line_height(COUNT_LINE).node()]);
    (Node::flex(both), lines as f64 * size * COUNT_LINE)
}

/// Each sign in a cell of its own, so that a changing number never moves its neighbours.
fn cells(text: &str, size: f64, weight: f64, line_height: f64, color: Color) -> Node {
    let cell = |sign: char| {
        let width = if sign.is_ascii_digit() { FIGURE } else { SIGN };
        let words = Words::new(sign, size, weight, color).line_height(line_height);
        words.centred().wide(width * size).node()
    };
    Node::flex(row(0.0, text.chars().map(cell).collect()))
}

/// Minutes and whole seconds.
fn clock_label(seconds: f64) -> String {
    let seconds = uncut_compat::number::round(seconds) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn grouped(number: f64) -> String {
    let digits = uncut_compat::number::round(number.max(0.0)).to_string();
    let groups: Vec<&str> = digits
        .as_bytes()
        .rchunks(3)
        .rev()
        .filter_map(|group| std::str::from_utf8(group).ok())
        .collect();
    groups.join(",")
}

/// The lines so far, the last at the bottom, fading out towards the top.
fn lines(draw: &Draw, state: &State, k: f64, area: [f64; 4]) -> Node {
    let size = draw.props.number("size", 19.0) * k;
    let side = 30.0 * k;
    let width = area[2] - 2.0 * side;
    let gap = 12.0 * k;
    let room = (draw.h - 256.0 * k).max(0.0);
    let most = (room / (size * LINE + gap)).ceil() as usize + 1;
    let reached: Vec<&Value> = draw
        .props
        .list("lines")
        .iter()
        .filter(|line| {
            let time = line.get("t").and_then(Value::as_f64);
            line.get("text").is_some_and(Value::is_string) && time.is_some_and(|t| t <= state.at)
        })
        .collect();
    let shown = &reached[reached.len().saturating_sub(most)..];
    let rows = shown.iter().map(|line| line_of(line, size, width, k));
    let rows = Node {
        x: side,
        y: area[3] - 22.0 * k,
        anchor: [0.0, 1.0],
        ..Node::flex(column(gap, rows.collect()))
    };
    let [x, y, w, h] = area;
    Node::new(NodeContent::Group {
        children: vec![rows],
        clip: Some(0.0),
        mask: Some(Box::new(fade_in(w, h, 70.0 * k))),
    })
    .at(x, y, w, h)
}

fn line_of(line: &Value, size: f64, width: f64, k: f64) -> Node {
    let tool = text_in(line, "tool");
    let text = text_in(line, "text");
    let words = if tool.is_empty() {
        Words::new(text, size, 400.0, TEXT.color())
    } else {
        let name = Span {
            color: Some(TOOL.color()),
            is_mono: true,
            scale: (size - 2.0 * k) / size,
            ..Span::default()
        };
        let words = Words::new("", size, 400.0, TOOL_TEXT.color()).with_span(tool, name);
        words.with_span(&format!(" {text}"), Span::default())
    };
    words.line_height(LINE).wide(width).node()
}

/// Clear at the top and whole from `depth` on.
fn fade_in(w: f64, h: f64, depth: f64) -> Node {
    let black = BLACK.color();
    let share = (depth / h.max(1.0)).min(1.0) as f32;
    let fade = Fill::Linear {
        angle: 180.0,
        stops: vec![(0.0, black.with_opacity(0.0)), (share, black)],
    };
    Node::shape(Shape::rounded(0.0).filled(fade)).at(0.0, 0.0, w, h)
}
