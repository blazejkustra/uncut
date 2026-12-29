//! Texts: their runs, their looks and the parts that move on their own.

use std::ops::Range;
use std::sync::Arc;

use rquickjs::Value;
use uncut_compat::text::is_white_space;
use uncut_scene::{FontName, Panel, TextAlign, TextNode, TextPart, TextSpan, TextStyle, TextWidth};
use unicode_segmentation::UnicodeSegmentation as _;

use super::fields::{Field, Names, Props, described};
use super::value::{
    WHITE, color, fill, flag, number, one_of, padding, positive, share, string, stroke, whole,
};
use crate::error::{Fault, Read, fault};

const SIZE: f64 = 48.0;
const WEIGHT: f64 = 400.0;
const LINE_HEIGHT: f64 = 1.2;
const DEFAULT_FONT: &str = "DM Sans";
const PANEL_PADDING: [f64; 2] = [16.0, 8.0];
const PANEL_RADIUS: f64 = 8.0;
/// A text without a width breaks only here.
const WIDEST: f64 = 100_000.0;

/// What the functions `words` and `chars` gave for each part.
pub(super) struct Moves<'js> {
    pub words: Option<Value<'js>>,
    pub chars: Option<Value<'js>>,
}

impl Moves<'_> {
    pub const STILL: Self = Self {
        words: None,
        chars: None,
    };
}

pub(super) fn text_node<'js>(
    own: &Props<'js>,
    width: Option<f64>,
    moves: &Moves<'js>,
    names: &Names<'js>,
) -> Read<TextNode> {
    let runs = own
        .read(Field::Text, |text| runs(text, names))?
        .unwrap_or_default();
    let panel = own.read(Field::Background, |panel_value| panel(panel_value, names))?;
    let fill = own.read(Field::Color, |color| fill(color, names))?;
    Ok(TextNode {
        parts: parts(&runs.text, moves, names)?,
        text: runs.text.into(),
        spans: runs.spans.into(),
        style: style(own, width)?,
        fill: fill.unwrap_or(uncut_scene::Fill::Solid(WHITE)),
        stroke: own.read(Field::Stroke, |line| stroke(line, names))?,
        shadow: None,
        panel,
    })
}

fn style(own: &Props, width: Option<f64>) -> Read<TextStyle> {
    const ALIGNS: &[(&str, TextAlign)] = &[
        ("start", TextAlign::Left),
        ("center", TextAlign::Center),
        ("end", TextAlign::Right),
        ("left", TextAlign::Left),
        ("right", TextAlign::Right),
    ];
    let font = own.read(Field::Font, string)?;
    let max_lines = own.read(Field::MaxLines, whole)?;
    Ok(TextStyle {
        fonts: fonts(font.as_deref().unwrap_or(DEFAULT_FONT)),
        size: own.read(Field::Size, positive)?.unwrap_or(SIZE),
        weight: own.read(Field::Weight, weight)?.unwrap_or(WEIGHT),
        italic: own.read(Field::Italic, flag)?.unwrap_or(false),
        line_height: own
            .read(Field::LineHeight, line_height)?
            .unwrap_or(LINE_HEIGHT),
        letter_spacing: own
            .read(Field::LetterSpacing, letter_spacing)?
            .unwrap_or(0.0),
        tabular: own.read(Field::Tabular, flag)?.unwrap_or(false),
        align: own
            .read(Field::Align, |align| one_of(align, ALIGNS))?
            .unwrap_or_default(),
        width: width.map_or(TextWidth::UpTo(WIDEST), TextWidth::Fixed),
        max_lines: max_lines.filter(|most| *most > 0),
    })
}

/// The named font, and for letters it lacks those that Uncut brings along.
fn fonts(name: &str) -> Arc<[FontName]> {
    let is_mono = name.to_ascii_lowercase().contains("mono");
    let others = if is_mono {
        ["JetBrains Mono", "Inter"]
    } else {
        [DEFAULT_FONT, "Inter"]
    };
    let named = [name].into_iter().chain(others);
    named.map(FontName::named).collect()
}

fn weight(value: &Value) -> Read<f64> {
    number(value).map(|weight| weight.clamp(1.0, 1000.0))
}

fn line_height(value: &Value) -> Read<f64> {
    const MOST: f64 = 6.0;
    match positive(value)? {
        height if height <= MOST => Ok(height),
        height => fault(format!(
            "is a multiple of the size, such as 1.1, got {height}"
        )),
    }
}

fn letter_spacing(value: &Value) -> Read<f64> {
    match number(value)? {
        spacing if spacing.abs() <= 1.0 => Ok(spacing),
        spacing => fault(format!(
            "is a share of the size (-0.02 is tight, 0.1 is wide), got {spacing}"
        )),
    }
}

fn panel<'js>(value: &Value<'js>, names: &Names<'js>) -> Read<Panel> {
    const FIELDS: &[Field] = &[Field::Fill, Field::Padding, Field::Radius];
    let plain = |fill| Panel {
        fill,
        padding: PANEL_PADDING,
        radius: PANEL_RADIUS,
        around_lines: true,
    };
    if !value.is_object() {
        return color(value).map(|color| plain(uncut_scene::Fill::Solid(color)));
    }
    let own = Props::of(value, names, &[FIELDS])?;
    let fill = own.need(Field::Fill, "\"#000000\"", |own| fill(own, names))?;
    Ok(Panel {
        padding: own.read(Field::Padding, padding)?.unwrap_or(PANEL_PADDING),
        radius: own.read(Field::Radius, positive)?.unwrap_or(PANEL_RADIUS),
        ..plain(fill)
    })
}

#[derive(Default)]
struct Runs {
    text: String,
    spans: Vec<TextSpan>,
}

fn runs<'js>(value: &Value<'js>, names: &Names<'js>) -> Read<Runs> {
    let mut runs = Runs::default();
    let Some(list) = value.as_array() else {
        runs.text = string(value)?.to_string();
        return Ok(runs);
    };
    for index in 0..list.len() {
        let run = list.get(index)?;
        runs.add(&run, names)
            .map_err(|fault| fault.in_entry(index))?;
    }
    Ok(runs)
}

impl Runs {
    fn add<'js>(&mut self, run: &Value<'js>, names: &Names<'js>) -> Read<()> {
        const FIELDS: &[Field] = &[
            Field::Text,
            Field::Color,
            Field::Weight,
            Field::Italic,
            Field::Font,
        ];
        if !run.is_object() || run.is_array() {
            self.text.push_str(&string(run)?);
            return Ok(());
        }
        let own = Props::of(run, names, &[FIELDS])?;
        let start = self.text.len();
        self.text
            .push_str(&own.need(Field::Text, "\"Hello\"", string)?);
        let span = TextSpan {
            range: start..self.text.len(),
            color: own.read(Field::Color, color)?,
            weight: own.read(Field::Weight, weight)?,
            italic: own.read(Field::Italic, flag)?,
            fonts: own.read(Field::Font, string)?.map(|font| fonts(&font)),
            scale: 1.0,
            marker: None,
            strike: None,
        };
        if !span.range.is_empty() {
            self.spans.push(span);
        }
        Ok(())
    }
}

fn parts<'js>(text: &str, moves: &Moves<'js>, names: &Names<'js>) -> Read<Vec<TextPart>> {
    let (made, places, field) = match (&moves.words, &moves.chars) {
        (Some(_), Some(_)) => return fault("takes words or chars, one of them"),
        (Some(made), None) => (made, words(text), "words"),
        (None, Some(made)) => (made, letters(text), "chars"),
        (None, None) => return Ok(Vec::new()),
    };
    let parts = each_part(made, places, field, |value, range| {
        value.map(|value| part(value, range, names)).transpose()
    })?;
    Ok(parts.into_iter().flatten().collect())
}

/// Reads what a function gave for each part, or nothing where it gave nothing.
fn each_part<'js, T>(
    made: &Value<'js>,
    places: Vec<Range<usize>>,
    field: &str,
    read: impl Fn(Option<&Value<'js>>, Range<usize>) -> Read<T>,
) -> Read<Vec<T>> {
    let Some(list) = made.as_array() else {
        return fault(format!("{field} must give a list, got {}", described(made)));
    };
    let mut parts = Vec::with_capacity(places.len());
    for (index, range) in places.into_iter().enumerate().take(list.len()) {
        let value: Value = list.get(index)?;
        let given = Some(&value).filter(|value| !value.is_undefined() && !value.is_null());
        let part = read(given, range);
        parts.push(part.map_err(|fault| fault.in_entry(index).in_field(field))?);
    }
    Ok(parts)
}

/// The letters of a text in three directions, each with how it stands.
pub(super) fn letter_moves<'js, T: Default>(
    text: &str,
    made: &Value<'js>,
    read: impl Fn(&Value<'js>) -> Read<T>,
) -> Read<Vec<(TextPart, T)>> {
    each_part(made, letters(text), "chars", |value, range| {
        let own = value.map(&read).transpose()?.unwrap_or_default();
        Ok((TextPart::still(range), own))
    })
}

fn part<'js>(value: &Value<'js>, range: Range<usize>, names: &Names<'js>) -> Read<TextPart> {
    const FIELDS: &[Field] = &[
        Field::X,
        Field::Y,
        Field::Scale,
        Field::Rotate,
        Field::Opacity,
        Field::Color,
    ];
    let own = Props::of(value, names, &[FIELDS])?;
    let still = TextPart::still(range);
    Ok(TextPart {
        opacity: own.read(Field::Opacity, share)?.unwrap_or(1.0),
        scale: own.read(Field::Scale, number)?.unwrap_or(1.0),
        shift: [
            own.read(Field::X, number)?.unwrap_or(0.0),
            own.read(Field::Y, number)?.unwrap_or(0.0),
        ],
        rotate: own.read(Field::Rotate, number)?.unwrap_or(0.0),
        color: own.read(Field::Color, color)?,
        ..still
    })
}

/// Where the words lie, as `split(/\s+/)` finds them.
fn words(text: &str) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, letter) in text.char_indices() {
        match (is_white_space(letter), start) {
            (false, None) => start = Some(at),
            (true, Some(from)) => {
                words.push(from..at);
                start = None;
            }
            _ => {}
        }
    }
    words.extend(start.map(|from| from..text.len()));
    words
}

fn letters(text: &str) -> Vec<Range<usize>> {
    let letters = text.grapheme_indices(true);
    letters.map(|(at, letter)| at..at + letter.len()).collect()
}

/// The text of a node, for whoever only wants to measure it.
pub(super) fn width(own: &Props) -> Read<Option<f64>> {
    own.read(Field::W, positive)
}

pub(super) fn missing_list(value: &Value) -> Fault {
    Fault::new(format!("must be a text node, got {}", described(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_lie_between_white_space() {
        assert_eq!(words("  one two\u{a0}three\n"), [2..5, 6..9, 11..16]);
        assert!(words(" \n").is_empty());
    }

    #[test]
    fn a_letter_with_its_marks_is_one() {
        assert_eq!(letters("e\u{301}x"), [0..3, 3..4]);
    }
}
