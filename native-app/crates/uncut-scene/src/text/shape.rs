//! Styles handed to parley so that it breaks and spaces lines as Chromium does.

use std::borrow::Cow;
use std::ops::Range;

use parley::style::{
    FontFeatures, FontStyle, FontVariations, FontWeight, OverflowWrap, StyleProperty,
};
use parley::{
    BaseDirection, CHROMIUM_LINE_BREAK_OVERRIDE, FontContext, Layout, LayoutContext, RangedBuilder,
};

use super::interface::{family_list, fonts_for};
use super::{TextNode, TextSpan, TextStyle, emoji};

/// The index of a span plus one, else 0. Runs with different brushes are never one run.
pub(super) type SpanBrush = u16;

type Builder<'a> = RangedBuilder<'a, SpanBrush>;

pub(super) fn shape(
    fonts: &mut FontContext,
    layouts: &mut LayoutContext<SpanBrush>,
    node: &TextNode,
) -> Layout<SpanBrush> {
    let (text, style) = (&*node.text, &node.style);
    let interface = fonts_for(fonts, node);
    let mut builder = layouts.ranged_builder(fonts, text, 1.0, false);
    builder.set_line_break_override(Some(CHROMIUM_LINE_BREAK_OVERRIDE));
    // Browsers go by the page, which runs to the right whatever its text is.
    builder.set_base_direction(BaseDirection::Ltr);
    set_text_style(&mut builder, style, &interface);
    for (index, span) in node.spans.iter().enumerate() {
        set_span_style(
            &mut builder,
            style,
            &interface,
            span,
            index as SpanBrush + 1,
        );
    }
    if cfg!(target_os = "macos") {
        let is_bold_only = if interface.is_empty() {
            is_arabic
        } else {
            is_thai
        };
        for range in ranges_of(text, is_bold_only) {
            if weights_in(node, &range).any(|weight| (500.0..700.0).contains(&weight)) {
                builder.push(StyleProperty::FontWeight(FontWeight::BOLD), range);
            }
        }
    }
    for range in emoji::ranges(text) {
        builder.push(StyleProperty::FontFamily(emoji::family()), range);
    }
    builder.build(text)
}

fn set_text_style(builder: &mut Builder, style: &TextStyle, interface: &[&'static str]) {
    let fonts = family_list(&style.fonts, interface);
    builder.push_default(StyleProperty::FontFamily(fonts));
    builder.push_default(StyleProperty::FontWeight(weight_of(style.weight)));
    if style.italic {
        builder.push_default(StyleProperty::FontStyle(FontStyle::Italic));
    }
    builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
    builder.push_default(StyleProperty::LetterSpacing(
        (style.letter_spacing * style.size) as f32,
    ));
    let features = features_of(style);
    if !features.is_empty() {
        let features = FontFeatures::Source(Cow::Borrowed(features));
        builder.push_default(StyleProperty::FontFeatures(features));
    }
    builder.push_default(StyleProperty::FontSize(style.size as f32));
    let optical = optical_size(style.size);
    let variations = FontVariations::Source(Cow::Borrowed(&optical));
    builder.push_default(StyleProperty::FontVariations(variations));
}

fn set_span_style(
    builder: &mut Builder,
    style: &TextStyle,
    interface: &[&'static str],
    span: &TextSpan,
    brush: SpanBrush,
) {
    let range = span.range.clone();
    builder.push(StyleProperty::Brush(brush), range.clone());
    if let Some(weight) = span.weight {
        builder.push(StyleProperty::FontWeight(weight_of(weight)), range.clone());
    }
    if let Some(italic) = span.italic {
        let slope = if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        builder.push(StyleProperty::FontStyle(slope), range.clone());
    }
    if let Some(fonts) = &span.fonts {
        let fonts = family_list(fonts, interface);
        builder.push(StyleProperty::FontFamily(fonts), range.clone());
    }
    if span.scale != 1.0 {
        let size = style.size * span.scale;
        let optical = optical_size(size);
        let variations = FontVariations::Source(Cow::Borrowed(&optical));
        builder.push(StyleProperty::FontSize(size as f32), range.clone());
        builder.push(StyleProperty::FontVariations(variations), range);
    }
}

fn weight_of(weight: f64) -> FontWeight {
    FontWeight::new(weight as f32)
}

/// Letters that are spaced out don't join into ligatures.
fn features_of(style: &TextStyle) -> &'static str {
    match (style.letter_spacing != 0.0, style.tabular) {
        (false, false) => "",
        (false, true) => "\"tnum\" 1",
        (true, false) => "\"liga\" 0, \"clig\" 0",
        (true, true) => "\"tnum\" 1, \"liga\" 0, \"clig\" 0",
    }
}

fn optical_size(size: f64) -> String {
    format!("\"opsz\" {size}")
}

fn weights_in<'a>(node: &'a TextNode, range: &'a Range<usize>) -> impl Iterator<Item = f64> + 'a {
    let touching = node
        .spans
        .iter()
        .filter(|span| span.range.start < range.end && range.start < span.range.end);
    let weights = touching.map(|span| span.weight.unwrap_or(node.style.weight));
    weights.chain(std::iter::once(node.style.weight))
}

fn is_arabic(letter: char) -> bool {
    ('\u{600}'..='\u{6ff}').contains(&letter)
}

fn is_thai(letter: char) -> bool {
    ('\u{e00}'..='\u{e7f}').contains(&letter)
}

/// The stretches of letters that pass, as byte ranges.
fn ranges_of(text: &str, passes: fn(char) -> bool) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (start, letter) in text.char_indices().filter(|(_, letter)| passes(*letter)) {
        let end = start + letter.len_utf8();
        match ranges.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => ranges.push(start..end),
        }
    }
    ranges
}
