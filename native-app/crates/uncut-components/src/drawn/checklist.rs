use serde_json::Value;
use uncut_scene::{Color, Flex, Node, Place};

use crate::glyphs::svg_color;
use crate::parts::{Css, Draw, Posed, WHITE, column, drawing, ease_out, row, sheet, text_in};
use crate::words::{Words, fit_all, fit_size};

const GROUND: Css = Css("#0A0A0BCC");
const GREEN: Css = Css("#3DDC84");
const MOST: usize = 10;
const TITLE_ADVANCE: f64 = 0.55;
const TEXT_ADVANCE: f64 = 0.52;
const BOX: &str = r#"x="1.5" y="1.5" width="21" height="21" rx="6" stroke-width="2.4""#;
/// Of the tick's line, in the units of its drawing.
const TICK_LENGTH: f64 = 15.989;

struct Look {
    k: f64,
    row: f64,
    size: f64,
    ink: Color,
    tick: Color,
    is_struck: bool,
}

pub fn draw(draw: &Draw) -> Node {
    let props = draw.props;
    let k = draw.against(760.0, 480.0);
    let items = props.list("items");
    let items = &items[..items.len().min(MOST)];
    let pad = 44.0 * k;
    let room = draw.w - 2.0 * pad;
    let ink = draw.color("text", WHITE).color();
    let title = props.text("title");
    let title_size = fit_size(title, 46.0 * k, room, TITLE_ADVANCE);
    let title_room = if title.is_empty() {
        0.0
    } else {
        title_size * 1.5
    };
    let count = items.len().max(1) as f64;
    let row_height = (78.0 * k).min((draw.h - 2.0 * pad - title_room) / count);
    let texts = items.iter().map(|item| text_in(item, "text"));
    let fitting = fit_all(texts, 36.0 * k, room - row_height, TEXT_ADVANCE);
    let look = Look {
        k,
        row: row_height,
        size: fitting.min(row_height * 0.5),
        ink,
        tick: draw.color("color", GREEN).color(),
        is_struck: props.is("strike"),
    };
    let mut rows = Vec::new();
    if !title.is_empty() {
        let words = Words::new(title, title_size, 800.0, ink);
        let words = words.line_height(1.1).spaced(-0.01).node();
        rows.push(Node::flex(Flex {
            padding: [0.0, 0.0, title_size * 0.4, 0.0],
            ..column(0.0, vec![words])
        }));
    }
    let start = props.number("start", 0.3).clamp(0.0, 30.0);
    let pace = props.number("step", 0.6).clamp(0.1, 10.0);
    for (index, item) in items.iter().enumerate() {
        let at = start + index as f64 * pace;
        let shown = ease_out(draw.share(at - 0.35, 0.35));
        let is_open = item.get("todo") == Some(&Value::Bool(true));
        let ticked = if is_open {
            0.0
        } else {
            ease_out(draw.share(at, 0.3))
        };
        rows.push(look.row(text_in(item, "text"), shown, ticked));
    }
    let rows = Flex {
        justify: Place::Center,
        ..column(0.0, rows)
    };
    draw.whole(vec![
        sheet(
            draw.area(),
            28.0 * k,
            draw.color("background", GROUND).color(),
        ),
        Node::flex(rows).at(pad, pad, room, draw.h - 2.0 * pad),
    ])
}

impl Look {
    fn row(&self, text: &str, shown: f64, ticked: f64) -> Node {
        let words = Words::new(text, self.size, 600.0, self.ink).line_height(1.15);
        let words = if self.is_struck && ticked > 0.0 {
            let struck = words.struck((self.size * 0.08).max(1.0)).node();
            struck.faded(1.0 - 0.35 * ticked)
        } else {
            words.node()
        };
        let parts = row(self.row * 0.3, vec![self.box_to_tick(ticked), words]);
        Node {
            h: Some(self.row),
            ..Node::flex(parts)
        }
        .faded(shown)
        .shifted((1.0 - shown) * -24.0 * self.k, 0.0)
    }

    fn box_to_tick(&self, ticked: f64) -> Node {
        let size = self.row * 0.56;
        let [ink, tick] = [self.ink, self.tick].map(svg_color);
        let markup = if ticked > 0.0 {
            let left = TICK_LENGTH * (1.0 - ticked);
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect {BOX} fill="{tick}" fill-opacity="{ticked}" stroke="{tick}"/><path d="M6.5 12.5l3.6 3.6 7.4-8" fill="none" stroke="#FFFFFF" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" stroke-dasharray="{TICK_LENGTH}" stroke-dashoffset="{left}"/></svg>"##
            )
        } else {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect {BOX} fill="none" stroke="{ink}" stroke-opacity="0.5"/></svg>"#
            )
        };
        drawing(markup, [0.0, 0.0, size, size])
    }
}
