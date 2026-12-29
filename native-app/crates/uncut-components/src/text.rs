//! Text items: their letters with marks, moves and case, and what is drawn around them.

use std::ops::Range;

use uncut_compat::text::is_white_space;
use uncut_core::Visual;
use uncut_core::moves::{WordMotion, WordStyle};
use uncut_core::text::{Align, TextDecor, TextLook, TextPlacement, look_of};
use uncut_model::{Item, Object, Project};
use uncut_scene::{
    Fill, Marker, Node, NodeContent, Panel, Shadow, Stroke, TextAlign, TextNode, TextPart,
    TextSpan, TextStyle, TextWidth,
};

use crate::markup::{Marks, pieces};
use crate::theme::ThemeStyle;

const BOLD: f64 = 800.0;
const MONO_SCALE: f64 = 0.9;
/// Of the mark behind accented words, in em.
const MARKER_OVERHANG: f64 = 0.14;
const MARKER_RADIUS: f64 = 0.18;
/// A text without a width is at least allowed this share of the canvas.
const NARROWEST: f64 = 0.05;
/// How far below its line a word starts to rise, in em.
const RISE: f64 = 0.4;
/// The shadow every text once had: down, blur and opacity.
const OLD_SHADOW: (f64, f64, f64) = (2.0, 18.0, 0.45);

/// What fades a text beside its moves: its own opacity.
pub fn text_opacity(visual: &Visual) -> f64 {
    let transform = visual.item.transform.as_ref();
    let own = transform.and_then(|transform| transform.opacity);
    let keyed = visual.motion.keyed_opacity;
    keyed.or(own).unwrap_or(1.0).clamp(0.0, 1.0)
}

/// Its turn about the middle of its box, in degrees clockwise.
pub fn text_rotation(item: &Item) -> f64 {
    let own = item
        .transform
        .as_ref()
        .and_then(|transform| transform.rotate);
    own.unwrap_or(0.0) % 360.0
}

pub fn text_node(visual: &Visual, project: &Project, theme: &ThemeStyle) -> Node {
    let item = &visual.item;
    let style = item.style.as_ref();
    let look = look_of(style);
    let canvas = &project.canvas;
    let placement = TextPlacement::new(
        item.transform.as_ref(),
        style,
        canvas,
        project.theme.as_ref(),
    );
    let decor = TextDecor::new(style, look, placement.size);
    let styled = Styled { style, theme };
    let letters = Letters::of(visual, &styled, placement.size, decor.background.is_some());
    let node = TextNode {
        text: letters.text.into(),
        spans: letters.spans.into(),
        parts: letters.parts,
        fill: Fill::Solid(
            theme.token_or_default(Some(styled.text("color").unwrap_or(&look.color)), "fg"),
        ),
        stroke: decor.stroke.as_ref().map(|stroke| {
            let color = theme.color(stroke.color.as_deref(), "#000000");
            Stroke::new(stroke.width, Fill::Solid(color))
        }),
        shadow: shadow_of(&decor, project, theme),
        panel: decor.background.as_ref().map(|background| {
            let padding = background.padding.unwrap_or(0.0).max(0.0);
            let color = theme.color(Some(&background.color), "#000000");
            Panel {
                fill: Fill::Solid(color.with_opacity(background.opacity.unwrap_or(1.0))),
                padding: [padding, padding / 2.0],
                radius: background.radius.unwrap_or(0.0).max(0.0),
                around_lines: background.around_lines,
            }
        }),
        style: text_style(&styled, look, &placement, canvas.width),
    };
    let x = visual.motion.keyed_x.unwrap_or(placement.x);
    // A resting text is sharpest on whole pixels. One that keys move would jump from one to the next.
    let is_resting = visual.motion.keyed_x.is_none() && visual.motion.keyed_y.is_none();
    let y = visual.motion.keyed_y.unwrap_or(placement.y.round());
    let is_at_bottom = item.anchor.as_deref() == Some("bottom");
    Node {
        x,
        y,
        anchor: [0.0, if is_at_bottom { 1.0 } else { 0.0 }],
        is_on_pixels: is_resting,
        ..Node::new(NodeContent::Text(Box::new(node)))
    }
}

/// An item's own style, with the theme that gives its names a meaning.
struct Styled<'a> {
    style: Option<&'a Object>,
    theme: &'a ThemeStyle<'a>,
}

impl Styled<'_> {
    fn text(&self, name: &str) -> Option<&str> {
        self.style?.get(name)?.as_str()
    }

    fn number(&self, name: &str) -> Option<f64> {
        self.style?.get(name)?.as_f64()
    }

    fn flag(&self, name: &str) -> Option<bool> {
        self.style?.get(name)?.as_bool()
    }
}

fn text_style(
    styled: &Styled,
    look: &TextLook,
    placement: &TextPlacement,
    canvas_width: f64,
) -> TextStyle {
    let own_align = match styled.text("align") {
        Some("left") => Some(Align::Left),
        Some("center") => Some(Align::Center),
        Some("right") => Some(Align::Right),
        _ => None,
    };
    let width = placement.w.filter(|width| *width > 0.0);
    TextStyle {
        fonts: match styled.text("font") {
            Some(own) => styled.theme.fonts(Some(own)),
            None => styled.theme.fonts_of_look(&look.font),
        },
        size: placement.size,
        weight: styled.number("weight").unwrap_or(look.weight),
        italic: styled.flag("italic").unwrap_or(false),
        line_height: styled.number("lineHeight").unwrap_or(look.line_height),
        letter_spacing: styled.number("tracking").unwrap_or(look.tracking),
        tabular: false,
        align: match own_align.or(look.align) {
            Some(Align::Center) => TextAlign::Center,
            Some(Align::Right) => TextAlign::Right,
            Some(Align::Left) | None => TextAlign::Left,
        },
        width: width.map_or_else(
            || TextWidth::UpTo((canvas_width - placement.x).max(NARROWEST * canvas_width)),
            TextWidth::Fixed,
        ),
        max_lines: None,
    }
}

fn shadow_of(decor: &TextDecor, project: &Project, theme: &ThemeStyle) -> Option<Shadow> {
    if let Some(shadow) = &decor.shadow {
        let color = theme.color(shadow.color.as_deref(), "#000000");
        return Some(Shadow {
            x: shadow.x.unwrap_or(0.0),
            y: shadow.y.unwrap_or(0.0),
            blur: shadow.blur.unwrap_or(0.0).max(0.0),
            color: color.with_opacity(shadow.opacity.unwrap_or(1.0)),
        });
    }
    let has_old_one = decor.legacy_shadow && project.text_looks.is_none_or(|looks| looks == 0.0);
    has_old_one.then(|| Shadow {
        x: 0.0,
        y: OLD_SHADOW.0,
        blur: OLD_SHADOW.1,
        color: theme.color(None, "#000000").with_opacity(OLD_SHADOW.2),
    })
}

/// A text without its markup.
#[derive(Default)]
struct Letters {
    text: String,
    spans: Vec<TextSpan>,
    parts: Vec<TextPart>,
}

/// Letters up to the next change of marks or of a word.
struct Bit<'a> {
    text: &'a str,
    marks: Marks,
    /// None for white space.
    word: Option<usize>,
}

impl Letters {
    fn of(visual: &Visual, styled: &Styled, em: f64, has_background: bool) -> Self {
        let source = visual.item.text.as_deref().unwrap_or_default();
        let pieces = pieces(source);
        let bits = bits_of(
            pieces
                .iter()
                .map(|piece| (piece.text.as_str(), piece.marks)),
        );
        let motion = &visual.motion;
        let words = motion.words.as_ref();
        // A panel grows with the words instead of standing there empty.
        let leaves_out = has_background
            && words.is_some_and(|words| words.progress.iter().any(|share| *share <= 0.0));
        let bits = if leaves_out {
            without_missing(bits, words)
        } else {
            bits
        };
        let mut letters = Self::default();
        let mut case = Case::of(styled, look_of(styled.style));
        let mut left = motion.characters.unwrap_or(usize::MAX);
        for bit in bits {
            let shown = split_after(bit.text, left);
            left = left.saturating_sub(bit.text.chars().count());
            let range = letters.push(&case.apply(shown.0), bit.marks, styled);
            if let Some(part) = words
                .zip(bit.word)
                .and_then(|(words, word)| word_part(words, word, em, range))
            {
                letters.parts.push(part);
            }
            if !has_background && !shown.1.is_empty() {
                let range = letters.push(&case.apply(shown.1), bit.marks, styled);
                letters.parts.push(TextPart {
                    opacity: 0.0,
                    ..TextPart::still(range)
                });
            }
        }
        letters
    }

    fn push(&mut self, text: &str, marks: Marks, styled: &Styled) -> Range<usize> {
        let start = self.text.len();
        self.text.push_str(text);
        let range = start..self.text.len();
        if marks == Marks::default() || range.is_empty() {
            return range;
        }
        let span = span_of(range.clone(), marks, styled);
        match self.spans.last_mut() {
            Some(last)
                if last.range.end == start
                    && (TextSpan {
                        range: last.range.clone(),
                        ..span.clone()
                    }) == *last =>
            {
                last.range.end = range.end;
            }
            _ => self.spans.push(span),
        }
        range
    }
}

fn span_of(range: Range<usize>, marks: Marks, styled: &Styled) -> TextSpan {
    let accent = Some(styled.text("accent").unwrap_or("accent"));
    let marker = styled.text("accentBox").filter(|color| !color.is_empty());
    TextSpan {
        range,
        color: marks
            .accent
            .then(|| styled.theme.token_or_default(accent, "accent")),
        weight: marks.bold.then_some(BOLD),
        italic: None,
        fonts: marks.mono.then(|| styled.theme.fonts(Some("mono"))),
        scale: if marks.mono { MONO_SCALE } else { 1.0 },
        marker: marker.filter(|_| marks.accent).map(|color| Marker {
            color: styled.theme.token_or_default(Some(color), "accent"),
            overhang: MARKER_OVERHANG,
            radius: MARKER_RADIUS,
            reach: None,
        }),
        strike: None,
    }
}

/// Cuts pieces into words and the white space between them. A mark inside a word doesn't end it.
fn bits_of<'a>(pieces: impl Iterator<Item = (&'a str, Marks)>) -> Vec<Bit<'a>> {
    let mut bits = Vec::new();
    let mut words = 0;
    let mut is_in_word = false;
    for (text, marks) in pieces {
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let is_space = is_white_space(first);
            let end = rest.find(|letter| is_white_space(letter) != is_space);
            let (bit, after) = rest.split_at(end.unwrap_or(rest.len()));
            if !is_space && !is_in_word {
                words += 1;
            }
            is_in_word = !is_space;
            bits.push(Bit {
                text: bit,
                marks,
                word: is_in_word.then(|| words - 1),
            });
            rest = after;
        }
    }
    bits
}

/// Leaves out the words that aren't there, with the white space that would part them.
fn without_missing<'a>(bits: Vec<Bit<'a>>, words: Option<&WordMotion>) -> Vec<Bit<'a>> {
    let is_there = |word: usize| {
        let share = words.and_then(|words| words.progress.get(word));
        share.is_none_or(|share| *share > 0.0)
    };
    let mut kept = Vec::new();
    let mut space = Vec::new();
    for bit in bits {
        match bit.word {
            None => space.push(bit),
            Some(word) => {
                let gap = std::mem::take(&mut space);
                if is_there(word) {
                    if !kept.is_empty() {
                        kept.extend(gap);
                    }
                    kept.push(bit);
                }
            }
        }
    }
    kept
}

fn word_part(words: &WordMotion, word: usize, em: f64, range: Range<usize>) -> Option<TextPart> {
    let share = *words.progress.get(word)?;
    if share >= 1.0 {
        return None;
    }
    let share = share.max(0.0);
    let still = TextPart {
        opacity: share,
        is_on_pixels: true,
        ..TextPart::still(range)
    };
    Some(match words.style {
        WordStyle::Fade => still,
        WordStyle::Rise => TextPart {
            shift: [0.0, (1.0 - share).powi(3) * RISE * em],
            ..still
        },
        WordStyle::Pop => TextPart {
            opacity: (2.0 * share).min(1.0),
            scale: 0.6 + 0.4 * back_out(share),
            ..still
        },
    })
}

/// Shoots a little past its end and comes back.
fn back_out(share: f64) -> f64 {
    const OVERSHOOT: f64 = 1.70158;
    let left = share - 1.0;
    1.0 + (OVERSHOOT + 1.0) * left.powi(3) + OVERSHOOT * left.powi(2)
}

fn split_after(text: &str, letters: usize) -> (&str, &str) {
    let at = text.char_indices().nth(letters).map(|(at, _)| at);
    text.split_at(at.unwrap_or(text.len()))
}

enum Case {
    AsWritten,
    Upper,
    Lower,
    /// Whether the last letter was part of a word.
    Title(bool),
}

impl Case {
    fn of(styled: &Styled, look: &TextLook) -> Self {
        match styled.text("case") {
            Some("lower") => Self::Lower,
            Some("title") => Self::Title(false),
            _ if styled.flag("uppercase").unwrap_or(look.uppercase) => Self::Upper,
            _ => Self::AsWritten,
        }
    }

    fn apply(&mut self, text: &str) -> String {
        match self {
            Self::AsWritten => text.to_owned(),
            Self::Upper => text.to_uppercase(),
            Self::Lower => text.to_lowercase(),
            Self::Title(is_in_word) => {
                let mut titled = String::with_capacity(text.len());
                for letter in text.chars() {
                    if !*is_in_word && letter.is_alphanumeric() {
                        titled.extend(letter.to_uppercase());
                    } else {
                        titled.push(letter);
                    }
                    let is_apostrophe = matches!(letter, '\'' | '\u{2019}');
                    *is_in_word = letter.is_alphanumeric() || *is_in_word && is_apostrophe;
                }
                titled
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};
    use uncut_core::Timeline;

    use super::*;
    use crate::nodes;

    pub fn project(extra: Value) -> Project {
        let mut project = json!({
            "format": "uncut/0",
            "name": "Test",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [],
            "tracks": [],
        });
        for (key, value) in extra.as_object().expect("an object") {
            project[key] = value.clone();
        }
        let text = project.to_string();
        Project::from_file_text(&text).unwrap_or_else(|error| panic!("{error:?}"))
    }

    fn drawn(item: Value, frame: f64) -> TextNode {
        let mut whole = json!({ "id": "t", "type": "text", "start": 0, "duration": 100 });
        for (key, value) in item.as_object().expect("an object") {
            whole[key] = value.clone();
        }
        let track = json!({ "id": "v", "kind": "text", "name": "T", "items": [whole] });
        let project = Arc::new(project(json!({ "tracks": [track], "textLooks": 1 })));
        let visuals = Timeline::new(&project).visuals_at(frame);
        let node = nodes(&visuals[0], &project).remove(0);
        match node.content {
            NodeContent::Text(text) => *text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn marks_become_spans_of_the_plain_text() {
        let text = drawn(json!({ "text": "A [[big]] **cut** `now`" }), 50.0);
        assert_eq!(&*text.text, "A big cut now");
        let ranges: Vec<_> = text.spans.iter().map(|span| span.range.clone()).collect();
        assert_eq!(ranges, [2..5, 6..9, 10..13]);
        assert!(text.spans[0].color.is_some());
        assert_eq!(text.spans[1].weight, Some(BOLD));
        assert_eq!(text.spans[2].scale, MONO_SCALE);
    }

    #[test]
    fn letters_change_their_case_and_the_spans_follow() {
        let cased = |case: &str| {
            let style = json!({ "case": case });
            drawn(
                json!({ "text": "it's [[strasse]] one", "style": style }),
                50.0,
            )
            .text
        };
        assert_eq!(&*cased("title"), "It's Strasse One");
        assert_eq!(&*cased("lower"), "it's strasse one");
        let upper = drawn(
            json!({ "text": "ß [[b]]", "style": { "uppercase": true } }),
            50.0,
        );
        assert_eq!(&*upper.text, "SS B");
        assert_eq!(upper.spans[0].range, 3..4);
    }

    #[test]
    fn words_on_their_way_are_parts() {
        let animation = json!({ "in": { "module": "move.word-by-word", "duration": 30 } });
        let early = drawn(
            json!({ "text": "one t[[w]]o three", "animation": animation }),
            5.0,
        );
        assert_eq!(&*early.text, "one two three");
        assert!(early.parts.len() >= 4, "{:?}", early.parts);
        assert!(early.parts[1..].iter().all(|part| part.opacity == 0.0));
        let late = drawn(json!({ "text": "one two three" }), 50.0);
        assert!(late.parts.is_empty());
    }

    #[test]
    fn a_panel_grows_with_its_words() {
        let animation = json!({ "in": { "module": "move.word-by-word", "duration": 60 } });
        let style = json!({ "background": { "color": "#000" } });
        let item = json!({ "text": "one two three", "animation": animation, "style": style });
        let early = drawn(item, 6.0);
        assert!(!early.text.contains("three"), "{}", early.text);
        assert!(!early.text.ends_with(' '));
    }

    #[test]
    fn letters_not_typed_yet_keep_their_place() {
        let animation = json!({ "in": { "module": "move.typewriter", "duration": 40 } });
        let typed = drawn(
            json!({ "text": "typed letters", "animation": animation }),
            10.0,
        );
        assert_eq!(&*typed.text, "typed letters");
        assert!(typed.parts.iter().all(|part| part.opacity == 0.0));
        assert!(!typed.parts.is_empty());
    }
}
