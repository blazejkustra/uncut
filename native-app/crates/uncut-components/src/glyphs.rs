//! Small drawings of components: marks of platforms, icons of buttons and a mouse pointer.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;
use uncut_scene::{Color, Node};

use crate::parts::{DARK, Draw, Posed, WHITE, dip, drawing, drop_shadow, ease_out, evenly, ink_on};
use crate::theme::Css;

const LINE: f64 = 2.2;
/// LinkedIn asks not to be in icon sets, so its handles get a briefcase in its blue.
const LINKEDIN: &str = "linkedin";
const LINKEDIN_BLUE: Css = Css("#0A66C2");
/// How much of its circle a mark takes.
const BRAND_SHARE: f64 = 0.54;
const GLYPH_SHARE: f64 = 0.56;

#[derive(Deserialize)]
struct Brand {
    title: String,
    hex: String,
    /// Fills a box of 24 by 24.
    path: String,
}

static BRANDS: LazyLock<HashMap<String, Brand>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/brands.json")).unwrap_or_default()
});

/// What a platform of a handle calls itself.
pub fn platform_name(id: &str) -> Option<&'static str> {
    match id {
        LINKEDIN => Some("LinkedIn"),
        _ => BRANDS.get(id).map(|brand| brand.title.as_str()),
    }
}

struct Kind {
    name: &'static str,
    tint: Css<'static>,
    markup: &'static str,
}

const fn kind(name: &'static str, tint: &'static str, markup: &'static str) -> Kind {
    Kind {
        name,
        tint: Css(tint),
        markup,
    }
}

/// `{c}` stands for the colour of the lines.
const SOCIAL: &str = r#"<circle cx="12" cy="12" r="3.8"/><path d="M15.8 12v1.6a2.6 2.6 0 0 0 5.2 0V12a9 9 0 1 0-3.6 7.2"/>"#;
const WORK: &str = r#"<rect x="3" y="7.5" width="18" height="12" rx="2.5"/><path d="M9 7.5V5.5a1.5 1.5 0 0 1 1.5-1.5h3A1.5 1.5 0 0 1 15 5.5v2M3 12.5h18"/>"#;
const KINDS: [Kind; 9] = [
    kind(
        "video",
        "#F0433A",
        r#"<path d="M8.5 6.5v11l9-5.5z" fill="{c}"/>"#,
    ),
    kind(
        "photos",
        "#E0457B",
        r#"<rect x="3" y="6.5" width="18" height="13" rx="3.5"/><circle cx="12" cy="13" r="3.6"/><path d="M8.5 6.5l1.5-2.5h4l1.5 2.5"/>"#,
    ),
    kind(
        "shorts",
        "#14B8A6",
        r#"<path d="M10 17.5V5.5l8-1.5v11"/><circle cx="7.5" cy="17.5" r="2.5" fill="{c}"/><circle cx="15.5" cy="15" r="2.5" fill="{c}"/>"#,
    ),
    kind("social", "#3B82F6", SOCIAL),
    kind("pro", "#2563EB", WORK),
    kind(
        "live",
        "#8B5CF6",
        r#"<circle cx="12" cy="12" r="2.2" fill="{c}"/><path d="M8 8a5.6 5.6 0 0 0 0 8M16 8a5.6 5.6 0 0 1 0 8M5 5a9.9 9.9 0 0 0 0 14M19 5a9.9 9.9 0 0 1 0 14"/>"#,
    ),
    kind(
        "web",
        "#10B981",
        r#"<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c2.6 2.6 3.8 5.6 3.8 9s-1.2 6.4-3.8 9c-2.6-2.6-3.8-5.6-3.8-9S9.4 5.6 12 3z"/>"#,
    ),
    kind(
        "mail",
        "#F59E0B",
        r#"<rect x="3" y="5.5" width="18" height="13" rx="2.5"/><path d="M3.5 7l8.5 6.5L20.5 7"/>"#,
    ),
    kind(
        "podcast",
        "#A855F7",
        r#"<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M8.5 21h7"/>"#,
    ),
];

/// The mark of a platform. A brand's keeps its own colour.
#[derive(Clone, Copy)]
pub struct Mark<'a> {
    pub is_brand: bool,
    pub tint: Css<'a>,
    art: Art,
}

#[derive(Clone, Copy)]
enum Art {
    Filled(&'static str),
    Lines(&'static str),
}

impl<'a> Mark<'a> {
    /// Of the platform that `props` name, else of `fallback`.
    pub fn of(draw: &Draw<'a>, fallback: &'static str) -> Self {
        let named = draw.props.text("platform");
        Self::known(draw, named)
            .or_else(|| Self::known(draw, fallback))
            .unwrap_or_else(|| Self {
                is_brand: false,
                tint: draw.color("color", draw.accent()),
                art: Art::Lines(SOCIAL),
            })
    }

    fn known(draw: &Draw<'a>, platform: &str) -> Option<Self> {
        if let Some(brand) = BRANDS.get(platform) {
            return Some(Self {
                is_brand: true,
                tint: Css(&brand.hex),
                art: Art::Filled(&brand.path),
            });
        }
        if platform == LINKEDIN {
            return Some(Self {
                is_brand: true,
                tint: LINKEDIN_BLUE,
                art: Art::Lines(WORK),
            });
        }
        let kind = KINDS.iter().find(|kind| kind.name == platform)?;
        Some(Self {
            is_brand: false,
            tint: draw.color("color", kind.tint),
            art: Art::Lines(kind.markup),
        })
    }

    /// What is drawn on the mark's circle: white, or dark on a light colour.
    pub fn ink(self) -> Css<'static> {
        match ink_on(self.tint) {
            WHITE => WHITE,
            _ if self.is_brand => Css("#000000"),
            _ => DARK,
        }
    }

    /// In the middle of its circle.
    pub fn glyph(self, [x, y, size]: [f64; 3], ink: Css) -> Node {
        let share = match self.art {
            Art::Filled(_) => BRAND_SHARE,
            Art::Lines(_) => GLYPH_SHARE,
        };
        let own = size * share;
        let start = (size - own) / 2.0;
        let place = [x + start, y + start, own, own];
        match self.art {
            Art::Filled(path) => {
                let color = svg_color(ink.color());
                drawing(
                    format!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="{color}" d="{path}"/></svg>"#
                    ),
                    place,
                )
            }
            Art::Lines(markup) => lines(markup, ink.color(), place),
        }
    }
}

/// `{f}` stands for the fill of what is filled once the button is pressed.
const BUTTONS: [(&str, &str); 6] = [
    (
        "like",
        r#"<path d="M7 10.5v10H4.5a1.5 1.5 0 0 1-1.5-1.5v-7a1.5 1.5 0 0 1 1.5-1.5zM7 10.5l4-7.5a2.2 2.2 0 0 1 2.6 2.4l-.6 3.6h5.2a2 2 0 0 1 2 2.4l-1.4 7a2.4 2.4 0 0 1-2.4 2.1H7" fill="{f}"/>"#,
    ),
    (
        "bell",
        r#"<path d="M6 9a6 6 0 0 1 12 0c0 6.5 2.5 8.5 2.5 8.5h-17S6 15.5 6 9z" fill="{f}"/><path d="M10.2 20.5a2 2 0 0 0 3.6 0"/>"#,
    ),
    (
        "follow",
        r#"<circle cx="9.5" cy="8" r="4" fill="{f}"/><path d="M2.5 20.5c0-3.9 3.1-6.5 7-6.5s7 2.6 7 6.5" fill="{f}"/><path d="M19 8v6M16 11h6"/>"#,
    ),
    (
        "share",
        r#"<path d="M13.5 4.5l7.5 7-7.5 7v-4c-4.6 0-7.8 1.5-10.5 5 .9-5.2 3.7-9.4 10.5-10z" fill="{f}"/>"#,
    ),
    (
        "comment",
        r#"<path d="M12 3.5c5 0 9 3.3 9 7.6s-4 7.6-9 7.6c-1.2 0-2.3-.2-3.4-.5L3.5 20.5l1.6-4.2C3.8 14.9 3 13.1 3 11.1 3 6.8 7 3.5 12 3.5z" fill="{f}"/>"#,
    ),
    (
        "save",
        r#"<path d="M6.5 3.5h11a1 1 0 0 1 1 1v16l-6.5-4.5-6.5 4.5v-16a1 1 0 0 1 1-1z" fill="{f}"/>"#,
    ),
];

/// The icon of a social button, filled once it is pressed.
pub fn button_glyph(kind: &str, is_filled: bool, ink: Css, place: [f64; 4]) -> Node {
    let known = BUTTONS.iter().find(|(name, _)| *name == kind);
    let (_, markup) = known.unwrap_or(&BUTTONS[0]);
    let fill = if is_filled { "{c}" } else { "none" };
    lines(&markup.replace("{f}", fill), ink.color(), place)
}

/// A drawing in lines, in a box of 24 by 24.
fn lines(markup: &str, ink: Color, place: [f64; 4]) -> Node {
    outlines(markup, ink, LINE, place)
}

pub fn outlines(markup: &str, ink: Color, width: f64, place: [f64; 4]) -> Node {
    let color = svg_color(ink);
    let markup = markup.replace("{c}", &color);
    drawing(
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round">{markup}</svg>"#
        ),
        place,
    )
}

pub fn svg_color(color: Color) -> String {
    let [red, green, blue, _] = color.0.map(|part| (part * 255.0).round() as u8);
    format!("rgba({red},{green},{blue},{})", color.0[3])
}

const POINTER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 2.5v17.2l4.6-4.3 3 6.6 3.3-1.5-3-6.4h6.3z" fill="#FFFFFF" stroke="#111111" stroke-width="1.6" stroke-linejoin="round"/></svg>"##;

/// A mouse pointer that glides in from the lower right, clicks at `at` frames and fades.
pub fn pointer(draw: &Draw, at: f64, [x, y]: [f64; 2], size: f64) -> Option<Node> {
    let Draw { local, fps, .. } = *draw;
    let start = at - 0.7 * fps;
    if local < start || local >= at + 0.8 * fps {
        return None;
    }
    let share = ease_out((local - start) / (0.58 * fps));
    let from = [draw.w - size * 0.9, draw.h - size * 0.6];
    let [x, y] = [
        from[0] + (x - from[0]) * share,
        from[1] + (y - from[1]) * share,
    ];
    let fade = if local > at + 0.45 * fps {
        1.0 - (local - at - 0.45 * fps) / (0.35 * fps)
    } else {
        (local - start) / (0.15 * fps)
    };
    let press = dip((local - at) / (0.18 * fps), 0.18);
    let arrow = drawing(POINTER.to_owned(), [x, y, size, size])
        .shaded(drop_shadow(size * 0.06, size * 0.12, 0.35))
        .posed([0.0, 0.0], evenly(press), 0.0);
    Some(arrow.faded(fade))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_brand_is_there() {
        assert!(BRANDS.len() > 20, "{}", BRANDS.len());
        assert!(
            BRANDS
                .values()
                .all(|brand| brand.path.starts_with(['M', 'm']))
        );
    }
}
