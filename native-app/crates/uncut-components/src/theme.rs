//! Colours and fonts as items name them: a token of the project's theme, or a value of their own.

use std::sync::Arc;

use uncut_model::{Project, Theme};
use uncut_scene::peniko::color::{Srgb, parse_color};
use uncut_scene::{Color, FontName};

/// What a project without a theme means by its tokens.
const COLORS: [(&str, &str); 4] = [
    ("bg", "#0A0A0B"),
    ("fg", "#F2F1EE"),
    ("mute", "#8C8C91"),
    ("accent", "#99DAFF"),
];
const BLACK: Color = Color([0.0, 0.0, 0.0, 1.0]);
const SANS: &str = "sans";
const MONO: &str = "mono";

/// The theme of a project, over the defaults.
pub struct ThemeStyle<'a> {
    theme: Option<&'a Theme>,
}

impl<'a> ThemeStyle<'a> {
    pub fn of(project: &'a Project) -> Self {
        Self {
            theme: project.theme.as_ref(),
        }
    }

    /// A token or a CSS colour. Anything that can't be read counts as `fallback`.
    pub fn color_or(&self, value: Option<&str>, fallback: Color) -> Color {
        let own = value.filter(|value| !value.trim().is_empty());
        let own = own.map(|value| self.token(value).unwrap_or(value));
        own.and_then(css_color).unwrap_or(fallback)
    }

    /// The same, as it is written in CSS.
    pub fn css(&self, value: Option<&'a str>, fallback: &'a str) -> Css<'a> {
        let own = value.filter(|value| !value.trim().is_empty());
        let own = own.map(|value| self.token(value).unwrap_or(value));
        Css(own
            .filter(|text| css_color(text).is_some())
            .unwrap_or(fallback))
    }

    /// What the theme means by one of its own tokens.
    pub fn token_css(&self, token: &'static str) -> Css<'a> {
        self.css(Some(token), default_color(token).unwrap_or_default())
    }

    pub fn color(&self, value: Option<&str>, fallback: &str) -> Color {
        self.color_or(value, css_color(fallback).unwrap_or(BLACK))
    }

    /// The default of a token, when nothing else can be read.
    pub fn token_or_default(&self, value: Option<&str>, token: &str) -> Color {
        self.color(value, default_color(token).unwrap_or_default())
    }

    fn token(&self, name: &str) -> Option<&'a str> {
        let theme: Option<&'a Theme> = self.theme;
        let own = theme.and_then(|theme| theme.colors.as_ref()?.get(name));
        own.map(String::as_str).or_else(|| default_color(name))
    }

    /// A token ("sans", "mono") or a family, and what stands in for its missing letters.
    pub fn fonts(&self, value: Option<&str>) -> Arc<[FontName]> {
        let name = value.filter(|value| !value.is_empty()).unwrap_or(SANS);
        let own = self.theme.and_then(|theme| theme.fonts.as_ref()?.get(name));
        let family = match own {
            Some(family) => family.as_str(),
            None if name == SANS || name == MONO => "",
            None => name,
        };
        let mut fonts = Vec::new();
        if is_family(family) {
            fonts.push(FontName::named(family));
        }
        fonts.extend(stand_ins(name == MONO));
        fonts.into()
    }
}

/// A colour that can be read, as it is written in CSS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Css<'a>(pub &'a str);

impl Css<'_> {
    pub fn color(self) -> Color {
        css_color(self.0).unwrap_or(BLACK)
    }
}

/// The fonts that Uncut brings along, which components are set in.
pub fn component_fonts(is_mono: bool) -> Arc<[FontName]> {
    let own = FontName::named(if is_mono { "DM Mono" } else { "DM Sans" });
    std::iter::once(own).chain(stand_ins(is_mono)).collect()
}

fn stand_ins(is_mono: bool) -> Vec<FontName> {
    if is_mono {
        vec![
            FontName::named("SF Mono"),
            FontName::SystemMono,
            FontName::named("Menlo"),
            FontName::AnyMono,
        ]
    } else {
        vec![
            FontName::System,
            FontName::named("SF Pro Display"),
            FontName::named("Inter"),
            FontName::named("Helvetica Neue"),
            FontName::AnySans,
        ]
    }
}

fn default_color(token: &str) -> Option<&'static str> {
    let known = COLORS.iter().find(|(name, _)| *name == token);
    known.map(|(_, color)| *color)
}

/// Family names that could go into a style sheet. Others are ignored, as in the TypeScript app.
fn is_family(name: &str) -> bool {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || " _-".contains(letter);
    !name.is_empty() && name.chars().all(is_plain)
}

/// Plain colours only: hex, names, `rgb()` and `hsl()`.
fn css_color(text: &str) -> Option<Color> {
    let is_plain = text.starts_with('#')
        || text.chars().all(|letter| letter.is_ascii_alphabetic())
        || ["rgb(", "rgba(", "hsl(", "hsla("].iter().any(|function| {
            text.get(..function.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(function))
        });
    if !is_plain {
        return None;
    }
    let color = parse_color(text).ok()?.to_alpha_color::<Srgb>();
    Some(Color(color.components.map(|part| part.clamp(0.0, 1.0))))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const RED: Color = Color([1.0, 0.0, 0.0, 1.0]);

    fn project(theme: serde_json::Value) -> Project {
        crate::text::tests::project(json!({ "theme": theme }))
    }

    #[test]
    fn plain_colours_are_read_and_others_fall_back() {
        let project = project(json!({}));
        let theme = ThemeStyle::of(&project);
        for red in [
            "#f00",
            "#FF0000",
            "red",
            "rgb(255, 0, 0)",
            "hsl(0 100% 50%)",
            "#ff0000ff",
        ] {
            assert_eq!(theme.color(Some(red), "#000"), RED, "{red}");
        }
        for unusable in [
            "",
            "url(x)",
            "var(--x)",
            "red;",
            "notacolour",
            "#12",
            "color(srgb 1 0 0)",
        ] {
            assert_eq!(theme.color(Some(unusable), "red"), RED, "{unusable}");
        }
    }

    #[test]
    fn a_project_overrides_the_tokens_it_names() {
        let project = project(json!({ "colors": { "accent": "#ff0000" } }));
        let theme = ThemeStyle::of(&project);
        assert_eq!(theme.color(Some("accent"), "#000"), RED);
        let white = theme.token_or_default(None, "fg");
        assert_eq!(theme.color(Some("fg"), "#000"), white);
    }

    #[test]
    fn a_font_comes_before_those_that_stand_in() {
        let project = project(json!({ "fonts": { "sans": "Avenir", "mono": "bad;name" } }));
        let theme = ThemeStyle::of(&project);
        assert_eq!(
            theme.fonts(None)[..2],
            [FontName::named("Avenir"), FontName::System]
        );
        assert_eq!(theme.fonts(Some("mono"))[0], FontName::named("SF Mono"));
        assert_eq!(theme.fonts(Some("DM Sans"))[0], FontName::named("DM Sans"));
    }
}
