use std::fmt::Write as _;

use uncut_scene::{Cap, Color, Fill, Flex, Node, Stroke};

use crate::glyphs::{button_glyph, pointer};
use crate::parts::{
    Css, DARK, Draw, MIDDLE, Posed, WHITE, back_out, border_width, dip, evenly, ink_on, on_a_sheet,
    path, row, shadow, sheet,
};
use crate::words::{Words, natural_line};

const BLUE: Css = Css("#2F80FF");
/// Each kind with what it says before and after the press.
const KINDS: [(&str, [&str; 2]); 6] = [
    ("like", ["Like", "Liked"]),
    ("bell", ["Notify me", "Notifications on"]),
    ("follow", ["Follow", "Following"]),
    ("share", ["Share", "Shared"]),
    ("comment", ["Comment", "Comment"]),
    ("save", ["Save", "Saved"]),
];
const ADVANCE: f64 = 0.56;
const RAYS: u32 = 6;
/// The longest number that a press adds one to.
const MOST_DIGITS: usize = 9;

pub fn draw(draw: &Draw) -> Node {
    let props = draw.props;
    let kind = KINDS.iter().find(|(name, _)| *name == props.text("kind"));
    let (kind, words) = kind.unwrap_or(&KINDS[0]);
    let own = props.text("label");
    let labels = words.map(|word| if own.is_empty() { word } else { own });
    let tint = draw.color("color", BLUE);
    let at = props.number("pressAt", 1.0).max(0.0);
    let is_pressed = draw.local >= at * draw.fps;
    let count = counted(props.text("count"), is_pressed);
    let height = (draw.h * 0.82).min(draw.w * 0.4);
    let icon = height * 0.46;
    let size = size_of(draw, labels, &count, height, icon);
    let (ground, ink) = if is_pressed {
        (tint, ink_on(tint))
    } else {
        (WHITE, DARK)
    };
    let burst = draw.share(at, 0.35);
    let is_bursting = (0.0..1.0).contains(&burst);
    let beat = if is_bursting {
        2.0 - dip(burst, 0.25)
    } else {
        1.0
    };
    let glyph = button_glyph(kind, is_pressed, ink, [0.0, 0.0, icon, icon]);
    let mut icon_parts = vec![glyph.posed_there(MIDDLE, evenly(beat), 0.0)];
    if is_bursting {
        icon_parts.insert(0, rays(icon, burst, tint.color()));
    }
    let label = labels[usize::from(is_pressed)];
    let mut inside = vec![
        Node::group(icon_parts).sized(icon, icon),
        Words::new(label, size, 700.0, ink.color()).node(),
    ];
    if !count.is_empty() {
        inside.push(count_node(count, size, height, ink.color()));
    }
    let button = Flex {
        padding: [0.0, height * 0.42, 0.0, height * 0.3],
        ..row(size * 0.45, inside)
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
        let target = [draw.w / 2.0 - height * 0.2, draw.h / 2.0];
        parts.extend(pointer(draw, at * draw.fps, target, height * 0.5));
    }
    draw.whole(parts)
}

/// A plain number goes up by one with the press.
fn counted(count: &str, is_pressed: bool) -> String {
    let is_number = !count.is_empty() && count.chars().all(|sign| sign.is_ascii_digit());
    match count.parse::<u64>() {
        Ok(number) if is_pressed && is_number && count.len() <= MOST_DIGITS => {
            (number + 1).to_string()
        }
        _ => count.to_owned(),
    }
}

/// So that the longer label fits as well as the one that shows.
fn size_of(draw: &Draw, labels: [&str; 2], count: &str, height: f64, icon: f64) -> f64 {
    let gap = if count.is_empty() { 0.0 } else { height * 0.3 };
    let room = draw.w * 0.96 - height * 0.72 - icon - gap;
    let [before, after] = labels.map(|label| label.chars().count());
    let letters = before.max(after) + count.chars().count();
    (height * 0.34).min(room / (letters as f64 * ADVANCE).max(1.0))
}

/// Behind a thin line.
fn count_node(count: String, size: f64, height: f64, ink: Color) -> Node {
    let ink = ink.with_opacity(0.7);
    let line = [0.0, 0.0, border_width(height * 0.02), natural_line(size)];
    let parts = vec![
        sheet(line, 0.0, ink),
        Words::new(count, size, 600.0, ink).node(),
    ];
    Node::flex(Flex {
        padding: [0.0, 0.0, 0.0, size * 0.1],
        ..row(size * 0.5, parts)
    })
}

/// Short lines that fly out from the icon.
fn rays(icon: f64, burst: f64, color: Color) -> Node {
    let unit = icon * 0.1;
    let middle = icon / 2.0;
    let [near, far] = [6.0 + 4.0 * burst, 8.5 + 3.0 * burst].map(|reach| reach * unit);
    let mut data = String::new();
    for index in 0..RAYS {
        let (sin, cos) = libm::sincos(f64::from(index * 360 / RAYS).to_radians());
        let at = |reach: f64| format!("{} {}", middle + reach * sin, middle - reach * cos);
        let _ = write!(data, "M{}L{}", at(near), at(far));
    }
    let line = Stroke {
        cap: Cap::Round,
        ..Stroke::new(1.6 * unit, Fill::Solid(color.with_opacity(1.0 - burst)))
    };
    path(data, None, Some(line))
}
