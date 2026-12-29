use serde_json::Value;
use uncut_scene::{Color, Marker, Node};

use crate::parts::{
    Css, Draw, border, border_width, clipped, column, ellipse, in_the_middle_of, sheet, text_in,
};
use crate::words::{Span, Words};

const GROUND: Css = Css("#141416");
const EDGE: Css = Css("#2C2C30");
const BAR: Css = Css("#1D1D20");
const BAR_EDGE: Css = Css("#0E0E10");
const DOT: Css = Css("#3A3A3F");
const TITLE: Css = Css("#8C8C91");
const INPUT: Css = Css("#F2F1EE");
const OUTPUT: Css = Css("#B8B8BE");
const CURSOR: Css = Css("#E6E6E6");
/// Above and below the baseline, in em.
const CURSOR_REACH: [f64; 2] = [0.95, 0.2];
/// As wide as any letter, and never at the end of a line that breaks.
const CURSOR_SPACE: &str = "\u{a0}";
const LINE: f64 = 1.5;
/// In seconds, after a typed line and after a printed one.
const AFTER_INPUT: f64 = 0.25;
const AFTER_OUTPUT: f64 = 0.1;

/// A line as far as it is there.
#[derive(Debug, PartialEq)]
struct Line {
    is_input: bool,
    shown: String,
    is_typing: bool,
}

pub fn draw(draw: &Draw) -> Node {
    let k = draw.against(1000.0, 620.0);
    let edge = border_width(1.5 * k);
    let radius = 18.0 * k;
    let bar = 52.0 * k;
    let inside = [edge, edge, draw.w - 2.0 * edge, draw.h - 2.0 * edge];
    let count = draw.props.list("lines").len() + 1;
    let room = draw.h - bar - 56.0 * k;
    let size = (26.0 * k).min(room / (count as f64 * LINE)).max(4.0);
    let width = inside[2] - 60.0 * k;
    let rows = Node {
        x: 30.0 * k,
        y: bar + 26.0 * k,
        ..Node::flex(column(0.0, rows(draw, size, width)))
    };
    let mut parts = title_bar(draw, k, inside[2], bar);
    parts.push(rows);
    draw.whole(vec![
        sheet(draw.area(), radius, GROUND.color()),
        clipped(inside, radius - edge, parts),
        border(draw.area(), radius, edge, EDGE.color()),
    ])
}

fn title_bar(draw: &Draw, k: f64, width: f64, height: f64) -> Vec<Node> {
    let line = border_width(k);
    let (inner, dot) = (height - line, 14.0 * k);
    let dots = (0..3).map(|index| {
        let x = 20.0 * k + f64::from(index) * 23.0 * k;
        ellipse([x, (inner - dot) / 2.0, dot, dot], DOT.color())
    });
    let title = Words::new(draw.props.text("title"), 21.0 * k, 500.0, TITLE.color());
    let mut parts = vec![
        sheet([0.0, 0.0, width, height], 0.0, BAR.color()),
        sheet([0.0, inner, width, line], 0.0, BAR_EDGE.color()),
    ];
    parts.extend(dots);
    parts.push(in_the_middle_of(
        [0.0, 0.0, width, inner],
        vec![title.node()],
    ));
    parts
}

fn rows(draw: &Draw, size: f64, width: f64) -> Vec<Node> {
    let (lines, is_idle) = state(draw);
    let plain = |color: Color| {
        let words = Words::new("", size, 400.0, color);
        words.mono().line_height(LINE).wide(width)
    };
    let prompt = draw.props.get_text("prompt").unwrap_or("$");
    let accent = Span {
        color: Some(draw.accent().color()),
        ..Span::default()
    };
    let input = |shown: &str, has_cursor: bool| {
        let words = plain(INPUT.color()).with_span(prompt, accent);
        let words = words.with_span(&format!(" {shown}"), Span::default());
        if has_cursor {
            words.with_span(CURSOR_SPACE, cursor())
        } else {
            words
        }
    };
    let mut rows: Vec<Node> = Vec::new();
    for line in &lines {
        let words = if line.is_input {
            input(&line.shown, line.is_typing)
        } else {
            let shown = if line.shown.is_empty() {
                " "
            } else {
                &line.shown
            };
            plain(OUTPUT.color()).with_span(shown, Span::default())
        };
        rows.push(words.node());
    }
    if is_idle {
        rows.push(input("", true).node());
    }
    rows
}

fn cursor() -> Span {
    Span {
        marker: Some(Marker {
            color: CURSOR.color(),
            overhang: 0.0,
            radius: 0.0,
            reach: Some(CURSOR_REACH),
        }),
        ..Span::default()
    }
}

/// The lines so far, and whether an empty prompt waits below them.
fn state(draw: &Draw) -> (Vec<Line>, bool) {
    let speed = draw.props.number("speed", 30.0);
    let speed = if speed > 0.0 { speed } else { 30.0 };
    let mut clock = draw.props.number("typeFrom", 0.0).max(0.0);
    let is_line = |line: &&Value| line.get("text").is_some_and(Value::is_string);
    let known = draw.props.list("lines").iter().filter(is_line);
    let mut lines = Vec::new();
    for line in known {
        if let Some(at) = line.get("at").and_then(Value::as_f64) {
            clock = clock.max(at);
        }
        let is_input = text_in(line, "kind") == "input";
        if draw.local < clock {
            return (lines, is_input);
        }
        let text = text_in(line, "text");
        if !is_input {
            lines.push(Line {
                is_input,
                shown: text.to_owned(),
                is_typing: false,
            });
            clock += (draw.fps * AFTER_OUTPUT).round().max(1.0);
            continue;
        }
        let length = text.chars().count();
        let typed = ((draw.local - clock) * speed / draw.fps).floor() as usize;
        lines.push(Line {
            is_input,
            shown: text.chars().take(typed).collect(),
            is_typing: typed < length,
        });
        if typed < length {
            return (lines, false);
        }
        clock += (length as f64 * draw.fps / speed).ceil() + (draw.fps * AFTER_INPUT).round();
    }
    (lines, true)
}
