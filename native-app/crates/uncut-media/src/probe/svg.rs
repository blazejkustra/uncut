//! SVG pictures: the size the root element declares.

use std::sync::LazyLock;

use regex::Regex;
use uncut_compat::number;

use crate::probe::{Probe, Via};
use crate::{MediaError, MediaKind};

pub const MAX_SVG_BYTES: u64 = 10 * 1024 * 1024;

/// What browsers give an SVG that declares no size.
const DEFAULT_SIZE: (f64, f64) = (300.0, 150.0);

/// The size of an SVG document: its width and height, else what its `viewBox` adds to them.
/// Nothing when the text isn't an SVG.
pub fn svg_size(text: &str) -> Option<(u32, u32)> {
    static ROOT: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)<svg\b([^>]*)>"));
    let attributes = ROOT.captures(text)?.get(1)?.as_str();
    let width = attribute(attributes, "width").and_then(length);
    let height = attribute(attributes, "height").and_then(length);
    let (width, height) = match (
        attribute(attributes, "viewBox").and_then(view_box),
        width,
        height,
    ) {
        (_, Some(width), Some(height)) => (width, height),
        (Some((across, down)), Some(width), None) => (width, width * down / across),
        (Some((across, down)), None, Some(height)) => (height * across / down, height),
        (Some(size), None, None) => size,
        (None, width, height) => (
            width.unwrap_or(DEFAULT_SIZE.0),
            height.unwrap_or(DEFAULT_SIZE.1),
        ),
    };
    Some((number::round(width) as u32, number::round(height) as u32))
}

pub fn probe(text: &str) -> Result<Probe, MediaError> {
    let (width, height) =
        svg_size(text).ok_or_else(|| MediaError::unreadable("it isn't an SVG document"))?;
    Ok(Probe {
        width: Some(width),
        height: Some(height),
        ..Probe::new(MediaKind::Image, "svg", Via::Svg)
    })
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

fn attribute<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let quoted = pattern(&format!(r#"(?i)\s{name}\s*=\s*(?:"([^"]*)"|'([^']*)')"#));
    let found = quoted.captures(attributes)?;
    found
        .get(1)
        .or_else(|| found.get(2))
        .map(|value| value.as_str())
}

/// A plain number, or one in pixels. Percentages and other units say nothing about the size.
fn length(text: &str) -> Option<f64> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*([0-9.]+)\s*(?:px)?\s*$"));
    let value = number::parse(&NUMBER.captures(text)?[1]);
    (value.is_finite() && value > 0.0).then_some(value)
}

fn view_box(text: &str) -> Option<(f64, f64)> {
    static SEPARATOR: LazyLock<Regex> = LazyLock::new(|| pattern(r"[\s,]+"));
    let numbers: Vec<f64> = SEPARATOR.split(text.trim()).map(number::parse).collect();
    match numbers[..] {
        [_, _, width, height] if width > 0.0 && height > 0.0 => Some((width, height)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_comes_from_width_height_and_view_box() {
        let size = |attributes: &str| svg_size(&format!("<?xml?><svg {attributes}><g/></svg>"));
        assert_eq!(size(r#" width="12.5px" height='40'"#), Some((13, 40)));
        assert_eq!(size(r#" viewBox="0 0 120 40""#), Some((120, 40)));
        assert_eq!(size(r#" viewBox="0,0,120,40" width="60""#), Some((60, 20)));
        assert_eq!(
            size(r#" viewBox="0 0 120 40" height="80""#),
            Some((240, 80))
        );
        assert_eq!(size(r#" width="100%" height="50%""#), Some((300, 150)));
        assert_eq!(size(r#" viewBox="0 0 0 0" width="9""#), Some((9, 150)));
        assert_eq!(svg_size("<html></html>"), None);
    }
}
