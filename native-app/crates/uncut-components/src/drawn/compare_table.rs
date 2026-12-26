use serde_json::Value;
use uncut_scene::{Flex, Node, Place};

use crate::parts::{
    Css, Draw, Posed, border, border_width, column, ease_out, number_label, row, sheet, text_in,
    white,
};
use crate::words::Words;

const GROUND: Css = Css("#101114");
const TEXT: Css = Css("#ECECEE");
const QUIET: Css = Css("#A9A9B0");
const LINE: f64 = 1.2;
const LABEL: f64 = 300.0;
const NAME: f64 = 130.0;
const VALUE: f64 = 170.0;

/// How far a row is there, its bars have grown and its numbers show.
struct Shares {
    row: f64,
    bars: f64,
    numbers: f64,
}

pub fn draw(draw: &Draw) -> Node {
    let k = draw.against(1400.0, 600.0);
    let edge = k.max(1.0);
    let radius = 22.0 * k;
    let around = [-edge, -edge, draw.w + 2.0 * edge, draw.h + 2.0 * edge];
    let width = draw.w - 112.0 * k;
    let rows = draw.props.list("rows").iter().filter(|row| row.is_object());
    let rows = rows.enumerate().map(|(index, row)| {
        let shares = shares_of(draw, index);
        let content = content(draw, row, &shares, width, k);
        let line = sheet([0.0, 0.0, width, border_width(k)], 0.0, white(0.12));
        let parts = if index > 0 {
            vec![line, content]
        } else {
            vec![content]
        };
        Node::flex(column(0.0, parts))
            .faded(shares.row)
            .shifted(0.0, (1.0 - shares.row) * 18.0 * k)
    });
    let rows = Node::flex(column(0.0, rows.collect()));
    draw.whole(vec![
        border(around, radius + edge, edge, white(0.08)),
        sheet(draw.area(), radius, GROUND.color().with_opacity(0.94)),
        rows.moved(56.0 * k, 34.0 * k),
    ])
}

fn shares_of(draw: &Draw, index: usize) -> Shares {
    let props = draw.props;
    let grow = props.number("grow", 0.7).max(0.0);
    let start = props.number("start", 0.35) + index as f64 * props.number("step", 0.55);
    let seconds = draw.local.max(0.0) / draw.fps;
    let between = |from: f64, to: f64| {
        if to <= from {
            return if seconds >= to { 1.0 } else { 0.0 };
        }
        ease_out((seconds - from) / (to - from))
    };
    let bars = start + 0.15;
    Shares {
        row: between(start, start + 0.35),
        bars: between(bars, bars + grow),
        numbers: between(bars + grow * 0.6, bars + grow),
    }
}

fn content(draw: &Draw, values: &Value, shares: &Shares, width: f64, k: f64) -> Node {
    let label = Words::new(text_in(values, "label"), 28.0 * k, 400.0, QUIET.color());
    let label = label.line_height(LINE).wide(LABEL * k).node();
    let rest = width - (LABEL + 40.0) * k;
    let list = |name: &str| values.get(name).and_then(Value::as_array);
    let numbers: Vec<f64> = list("values")
        .into_iter()
        .flatten()
        .map(|value| value.as_f64().unwrap_or(0.0).max(0.0))
        .collect();
    let most = numbers.iter().copied().fold(0.0, f64::max);
    let most = if most > 0.0 { most } else { 1.0 };
    let bars = draw
        .props
        .list("names")
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let value = numbers.get(index).copied().unwrap_or(0.0);
            let own = list("text").and_then(|texts| texts.get(index));
            let shown = own.map_or_else(
                || number_label(value),
                |text| text.as_str().unwrap_or_default().to_owned(),
            );
            let name = name.as_str().unwrap_or_default();
            bar(draw, name, shown, value / most, shares, rest, k)
        });
    let bars = Node::flex(column(14.0 * k, bars.collect()));
    Node::flex(Flex {
        padding: [22.0 * k, 0.0, 22.0 * k, 0.0],
        align: Place::Center,
        ..row(40.0 * k, vec![label, bars])
    })
}

fn bar(
    draw: &Draw,
    name: &str,
    shown: String,
    share: f64,
    shares: &Shares,
    width: f64,
    k: f64,
) -> Node {
    let size = draw.props.number("size", 24.0) * k;
    let name = Words::new(name, size, 400.0, QUIET.color()).line_height(LINE);
    let name = name.in_a_slot(NAME * k);
    let track = width - (NAME + VALUE + 40.0) * k;
    let height = 14.0 * k;
    let bars = Node::group(vec![
        sheet([0.0, 0.0, track, height], height / 2.0, white(0.06)),
        sheet(
            [0.0, 0.0, track * share * shares.bars, height],
            height / 2.0,
            TEXT.color(),
        ),
    ]);
    let number = Words::new(
        shown,
        40.0 * k,
        500.0,
        TEXT.color().with_opacity(shares.numbers),
    );
    let number = number.line_height(1.0).right_aligned().wide(VALUE * k);
    Node::flex(row(
        20.0 * k,
        vec![name, bars.sized(track, height), number.node()],
    ))
}
