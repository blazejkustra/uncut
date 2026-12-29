use uncut_scene::{Flex, Node, Place};

use crate::glyphs::svg_color;
use crate::parts::{
    Css, DARK, Draw, Posed, WHITE, back_out, column, drawing, ease_out, evenly, ink_on, row,
    shadow, sheet,
};
use crate::words::{Words, baseline, natural_line};

const STYLES: [&str; 3] = ["card", "bold", "minimal"];
const MARKS: &str = "M0 56V34C0 14 10 3 28 0l3 8c-9 3-14 9-15 18h13v30zM39 56V34C39 14 49 3 67 0l3 8c-9 3-14 9-15 18h13v30z";
const LINE: f64 = 1.25;
const ADVANCE: f64 = 0.5;
/// How often the size is made smaller until the quote fits, and by how much.
const TRIES: usize = 40;
const SMALLER: f64 = 0.92;

pub fn draw(draw: &Draw) -> Node {
    let style = draw.props.one_of("style", &STYLES);
    let k = draw.against(960.0, 440.0);
    let accent = draw.color("accent", draw.accent());
    let ground = match style {
        "card" => Some(draw.color("background", WHITE)),
        "bold" => Some(draw.color("background", accent)),
        _ => None,
    };
    let ink = match (style, ground) {
        ("card", _) => DARK,
        ("bold", Some(ground)) => ink_on(ground),
        _ => WHITE,
    };
    let ink = draw.color("text", ink);
    let rise = ease_out(draw.share(0.0, 0.5));
    let mut parts = Vec::new();
    if let Some(ground) = ground {
        let card = sheet(draw.area(), 30.0 * k, ground.color());
        parts.push(card.shaded(shadow(18.0 * k, 48.0 * k, 0.28)));
    } else {
        let bar = [0.0, 48.0 * k, 8.0 * k, draw.h - 96.0 * k];
        let bar = sheet(bar, 4.0 * k, accent.color());
        parts.push(bar.posed_there([0.5, 0.0], [1.0, rise], 0.0));
    }
    let marks = if style == "bold" { ink } else { accent };
    parts.push(content(draw, style, k, ink, marks));
    let card = draw.whole(parts);
    draw.whole(vec![card.faded(rise).shifted(0.0, (1.0 - rise) * 30.0 * k)])
}

fn content(draw: &Draw, style: &str, k: f64, ink: Css, marks: Css) -> Node {
    let props = draw.props;
    let quote = props.text("quote");
    let (author, role) = (props.text("author"), props.text("role"));
    let side = if style == "minimal" { 48.0 } else { 64.0 } * k;
    let down = 48.0 * k;
    let has_source = !(author.is_empty() && role.is_empty());
    let source_room = if has_source { 64.0 * k } else { 0.0 };
    let width = draw.w - 2.0 * side;
    let (most, weight) = if style == "bold" {
        (66.0, 800.0)
    } else {
        (58.0, 600.0)
    };
    let room = draw.h - 2.0 * down - source_room - 30.0 * k;
    let size = size_of(quote, most * k, width, room);
    let dark = (style == "minimal").then(|| shadow(2.0, 12.0, 0.45));
    let words = Words::new(quote, size, weight, ink.color());
    let words = words.line_height(LINE).spaced(-0.01).shaded(dark);
    let pop = back_out(draw.share(0.1, 0.4)).max(0.0);
    let markup = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 70 56"><path d="{MARKS}" fill="{}"/></svg>"#,
        svg_color(marks.color())
    );
    let marks = drawing(markup, [0.0, 0.0, 70.0 * k, 56.0 * k]);
    let marks = marks.posed_there([0.0, 1.0], evenly(pop), 0.0);
    let mut parts = vec![
        Node::group(vec![marks]).sized(70.0 * k, 66.0 * k),
        words.wide(width).node(),
    ];
    if has_source {
        let source = |text: &str, size: f64, weight: f64, opacity: f64| {
            let ink = ink.color().with_opacity(opacity);
            Words::new(text, size * k, weight, ink).shaded(dark).node()
        };
        let lower = |size: f64| baseline(size, natural_line(size) / size);
        let mut names = vec![source(author, 32.0, 700.0, 1.0)];
        if !role.is_empty() {
            let role = source(role, 28.0, 500.0, 0.65);
            names.push(role.moved(0.0, lower(32.0 * k) - lower(28.0 * k)));
        }
        parts.push(Node::flex(Flex {
            align: Place::Start,
            padding: [22.0 * k, 0.0, 0.0, 0.0],
            ..row(14.0 * k, names)
        }));
    }
    let parts = Flex {
        justify: Place::Center,
        ..column(0.0, parts)
    };
    let arrived = ease_out(draw.share(0.15, 0.5));
    Node::flex(parts)
        .at(side, down, width, draw.h - 2.0 * down)
        .faded(arrived)
        .shifted(0.0, (1.0 - arrived) * 14.0 * k)
}

/// The largest size at which the quote is likely to fit.
fn size_of(quote: &str, most: f64, width: f64, height: f64) -> f64 {
    let mut size = most;
    for _ in 0..TRIES {
        let room = (width / (size * ADVANCE)).floor().max(1.0) as usize;
        if lines_of(quote, room) as f64 * size * LINE <= height {
            return size;
        }
        size *= SMALLER;
    }
    size
}

/// How many lines of this many letters a text takes.
fn lines_of(text: &str, room: usize) -> usize {
    let (mut lines, mut used) = (1, 0);
    for word in text.split_whitespace() {
        let letters = word.chars().count();
        if used > 0 && used + 1 + letters > room {
            lines += 1;
            used = letters;
        } else {
            used += letters + usize::from(used > 0);
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_words_get_a_line_of_their_own() {
        assert_eq!(lines_of("a bb ccc", 4), 2);
        assert_eq!(lines_of("a bb ccc", 8), 1);
        assert_eq!(lines_of("aaaaaa b", 4), 2);
        assert_eq!(lines_of("", 4), 1);
    }
}
