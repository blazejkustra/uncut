//! Where texts and boxes lie. The width of letters is an estimate here: an average share of the
//! text's size. So only `off_centre` and `round_text_box` are certain without a look at the frames.

use uncut_compat::number::{round, to_text};
use uncut_compat::text::{is_white_space, trim, utf16_len};
use uncut_core::text::{Align, look_of};
use uncut_model::{Item, ItemType, Object, TrackKind};

use super::Findings;
use super::text::{align_of, line_height_of, named};
use crate::check::Finding;
use crate::context::{Context, ShownText};
use crate::text::unmarked;

const LOWER_WIDTH: f64 = 0.56;
const UPPER_WIDTH: f64 = 0.68;
/// Shares of the canvas's width. Between them a text looks centred by mistake, beyond on purpose.
const OFF_CENTRE: std::ops::RangeInclusive<f64> = 0.015..=0.12;
const LOOSE: f64 = 2.0;
const BADGE_LETTERS: usize = 3;

struct TextBox {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    has_own_width: bool,
}

fn letter_width(text: &ShownText) -> f64 {
    let style = text.item.style.as_ref();
    let own = |key: &str| style.and_then(|style| style.get(key));
    let is_upper = own("uppercase").is_some_and(|upper| *upper == true);
    let width = if is_upper || look_of(style).uppercase {
        UPPER_WIDTH
    } else {
        LOWER_WIDTH
    };
    let tracking = own("tracking").and_then(|tracking| tracking.as_f64());
    width + tracking.unwrap_or(0.0).max(0.0)
}

fn box_of(context: &Context, text: &ShownText) -> TextBox {
    let place = text.placement;
    let words = unmarked(text.item.text.as_deref());
    let letter = letter_width(text);
    let widths: Vec<_> = words
        .split('\n')
        .map(|line| utf16_len(line) as f64 * place.size * letter)
        .collect();
    let longest = widths.iter().copied().fold(0.0, f64::max);
    let room = context.project.canvas.width - place.x;
    let wrapped = |width: f64| {
        let rows = widths.iter().map(|line| (line / width.max(1.0)).ceil());
        rows.map(|rows| rows.max(1.0)).sum()
    };
    let rows = match place.w {
        Some(width) if width != 0.0 => wrapped(width),
        _ => widths.len() as f64,
    };
    TextBox {
        x: place.x,
        y: place.y,
        w: place.w.unwrap_or(longest.min(room)),
        h: rows * place.size * line_height_of(text),
        has_own_width: place.w.is_some(),
    }
}

/// The sides on which a box runs off the canvas. None for a box that is wholly outside: that is
/// where something comes from or goes to.
fn cut_sides(context: &Context, area: &TextBox) -> Vec<&'static str> {
    let canvas = &context.project.canvas;
    let (right, bottom) = (area.x + area.w, area.y + area.h);
    let is_outside =
        area.x >= canvas.width || area.y >= canvas.height || right <= 0.0 || bottom <= 0.0;
    if is_outside {
        return Vec::new();
    }
    named(&[
        ("left", area.x < -LOOSE),
        ("top", area.y < -LOOSE),
        ("right", area.has_own_width && right > canvas.width + LOOSE),
        ("bottom", bottom > canvas.height + LOOSE),
    ])
}

fn texts<'a, 'b>(context: &'b Context<'a>) -> impl Iterator<Item = (&'b ShownText<'a>, TextBox)> {
    let texts = context.texts.iter().filter(|text| !text.label.is_empty());
    texts.map(|text| (text, box_of(context, text)))
}

fn finding_on(rule: &str, text: &ShownText, message: String) -> Finding {
    Finding::new(format!("{rule}:{}", text.item.id), message)
        .item(&text.item.id)
        .at(text.start)
}

pub(crate) fn off_canvas(context: &Context, findings: &mut Findings) {
    for (text, area) in texts(context) {
        let sides = cut_sides(context, &area);
        if sides.is_empty() {
            continue;
        }
        let message = format!(
            "\"{}\" runs off the {} edge of the frame.",
            text.label,
            sides.join(" and ")
        );
        findings.add(
            finding_on("layout-off-canvas", text, message)
                .hint("Move or shrink the text box so all of it is inside the canvas."),
        );
    }
    let shown = context.shown_items();
    for (_, item, start) in shown.filter(|(track, ..)| track.kind != TrackKind::Text) {
        let sides = still_box(item).map(|area| cut_sides(context, &area));
        let Some(sides) = sides.filter(|sides| !sides.is_empty()) else {
            continue;
        };
        let message = format!(
            "{}'s box runs off the {} edge of the frame.",
            item.name.as_deref().unwrap_or(&item.id),
            sides.join(" and ")
        );
        findings.add(
            Finding::new(format!("layout-off-canvas:{}", item.id), message)
                .item(&item.id)
                .at(start)
                .hint("Keep the box inside the canvas, or crop it with fit cover."),
        );
    }
}

/// The box of a clip or graphic that has all of one and no keys.
fn still_box(item: &Item) -> Option<TextBox> {
    let has_keys = item.keys.as_ref().is_some_and(|keys| !keys.is_empty());
    if has_keys || !matches!(item.item_type, ItemType::Clip | ItemType::Graphic) {
        return None;
    }
    let own = item.transform.as_ref()?;
    Some(TextBox {
        x: own.x?,
        y: own.y?,
        w: own.w?,
        h: own.h?,
        has_own_width: true,
    })
}

pub(crate) fn off_centre(context: &Context, findings: &mut Findings) {
    let width = context.project.canvas.width;
    for (text, area) in texts(context) {
        if align_of(text) != Align::Center || !area.has_own_width {
            continue;
        }
        let offset = area.x + area.w / 2.0 - width / 2.0;
        if !OFF_CENTRE.contains(&(offset.abs() / width)) {
            continue;
        }
        let message = format!(
            "\"{}\" is centred in a box {} px {} of the frame's centre.",
            text.label,
            to_text(round(offset.abs())),
            if offset > 0.0 { "right" } else { "left" }
        );
        let centred = to_text(round((width - area.w) / 2.0));
        let hint = format!("Set x to {centred} (the box centred) or move it clearly off-centre.");
        findings.add(finding_on("layout-off-centre", text, message).hint(hint));
    }
}

pub(crate) fn word_overflow(context: &Context, findings: &mut Findings) {
    for (text, area) in texts(context) {
        let words = unmarked(text.item.text.as_deref());
        let word = longest_word(&words);
        let needed = utf16_len(word) as f64 * text.placement.size * letter_width(text);
        if !area.has_own_width || needed <= area.w * 1.05 {
            continue;
        }
        let message = format!(
            "\"{word}\" in \"{}\" is about {} px wide, in a {} px box.",
            text.label,
            to_text(round(needed)),
            to_text(round(area.w))
        );
        findings.add(
            finding_on("layout-word-overflow", text, message)
                .hint("Widen the box or make the text smaller."),
        );
    }
}

/// The first of the longest.
fn longest_word(text: &str) -> &str {
    text.split(is_white_space).fold("", |longest, word| {
        if utf16_len(word) > utf16_len(longest) {
            word
        } else {
            longest
        }
    })
}

pub(crate) fn round_text_box(context: &Context, findings: &mut Findings) {
    for text in &context.texts {
        let style = text.item.style.as_ref();
        let background = style.and_then(|style| style.get("background")?.as_object());
        let Some(background) = background else {
            continue;
        };
        let Some(radius) = number_in(background, "radius") else {
            continue;
        };
        let words = unmarked(text.item.text.as_deref());
        let words = trim(&words);
        if words.is_empty() || utf16_len(words) > BADGE_LETTERS {
            continue;
        }
        let size = text.placement.size;
        let padding = number_in(background, "padding").unwrap_or(0.0);
        let height = size * line_height_of(text) + padding;
        let own_width = text.placement.w;
        let width = own_width.unwrap_or(utf16_len(words) as f64 * size * letter_width(text))
            + 2.0 * padding;
        let is_circle = (width - height).abs() < height * 0.1;
        if radius < height / 2.0 - 1.0 || is_circle {
            continue;
        }
        let message = format!(
            "\"{words}\" sits in a {}×{} px text background with radius {}: it draws as an oval, and the glyph isn't centred in a circle.",
            to_text(round(width)),
            to_text(round(height)),
            to_text(round(radius))
        );
        findings.add(finding_on("layout-round-text-box", text, message).hint(
            "Draw a round button as a graphic (an SVG circle with the glyph centred in it).",
        ));
    }
}

fn number_in(object: &Object, key: &str) -> Option<f64> {
    object.get(key)?.as_f64()
}
