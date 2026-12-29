//! Colours and fonts as items name them: a token of the project's theme, or a value of their own.

use std::sync::Arc;

use uncut_core::text::{SHIPPED_MONO, SHIPPED_SANS, has_shipped_fonts, house_font};
use uncut_model::{Project, Theme};
use uncut_scene::peniko::color::{Srgb, parse_color};
use uncut_scene::{Color, FontName, Node, NodeContent, TextNode, TextSpan};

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
const HOUSE_SANS: &str = "DM Sans";
const HOUSE_MONO: &str = "DM Mono";

/// The theme of a project, over the defaults.
pub struct ThemeStyle<'a> {
    theme: Option<&'a Theme>,
    /// Older projects are set in the system's fonts.
    has_shipped_fonts: bool,
}

impl<'a> ThemeStyle<'a> {
    pub fn of(project: &'a Project) -> Self {
        Self {
            theme: project.theme.as_ref(),
            has_shipped_fonts: has_shipped_fonts(project),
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

    /// Of a look, for a text without a font of its own.
    pub fn fonts_of_look(&self, designed: &str) -> Arc<[FontName]> {
        self.fonts(Some(house_font(designed, self.theme)))
    }

    /// The letters of a component in the theme's fonts, where it names some. In an older project
    /// the system's fonts stand in for the letters that its own lack.
    pub fn dress(&self, node: &mut Node) {
        let own = |designed: &str| {
            let token = house_font(designed, self.theme);
            let is_plain = token == designed && self.has_shipped_fonts;
            (!is_plain).then(|| self.fonts(Some(token)))
        };
        let dressed = Dressed {
            sans: own(HOUSE_SANS),
            mono: own(HOUSE_MONO),
        };
        if dressed.sans.is_some() || dressed.mono.is_some() {
            dressed.put_on(node);
        }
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
        let is_mono = name == MONO;
        let stand_ins = match self.has_shipped_fonts {
            true => shipped(is_mono).to_vec(),
            false => of_the_system(is_mono),
        };
        let named = is_family(family).then(|| FontName::named(family));
        named.into_iter().chain(stand_ins).collect()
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

/// The theme's fonts for the letters of a component.
struct Dressed {
    sans: Option<Arc<[FontName]>>,
    mono: Option<Arc<[FontName]>>,
}

impl Dressed {
    fn put_on(&self, node: &mut Node) {
        match &mut node.content {
            NodeContent::Text(text) => self.put_on_text(text),
            NodeContent::Flex(flex) => {
                for child in &mut flex.children {
                    self.put_on(child);
                }
            }
            NodeContent::Group { children, mask, .. } => {
                let mask = mask.iter_mut().map(|mask| &mut **mask);
                for child in children.iter_mut().chain(mask) {
                    self.put_on(child);
                }
            }
            _ => {}
        }
    }

    fn put_on_text(&self, text: &mut TextNode) {
        if let Some(own) = self.instead_of(&text.style.fonts) {
            text.style.fonts = own;
        }
        let has_fonts = |span: &TextSpan| span.fonts.is_some();
        if !text.spans.iter().any(has_fonts) {
            return;
        }
        let mut spans = text.spans.to_vec();
        for span in &mut spans {
            let own = span.fonts.as_ref().and_then(|now| self.instead_of(now));
            span.fonts = own.or(span.fonts.take());
        }
        text.spans = spans.into();
    }

    fn instead_of(&self, now: &[FontName]) -> Option<Arc<[FontName]>> {
        let is =
            |family: &str| matches!(now.first(), Some(FontName::Named(name)) if **name == *family);
        match () {
            () if is(HOUSE_SANS) => self.sans.clone(),
            () if is(HOUSE_MONO) => self.mono.clone(),
            () => None,
        }
    }
}

/// The fonts that Uncut brings along, which components are set in.
pub fn component_fonts(is_mono: bool) -> Arc<[FontName]> {
    let own = FontName::named(if is_mono { HOUSE_MONO } else { HOUSE_SANS });
    std::iter::once(own).chain(shipped(is_mono)).collect()
}

/// The same letters on every machine.
fn shipped(is_mono: bool) -> [FontName; 2] {
    match is_mono {
        true => [FontName::named(SHIPPED_MONO), FontName::AnyMono],
        false => [FontName::named(SHIPPED_SANS), FontName::AnySans],
    }
}

fn of_the_system(is_mono: bool) -> Vec<FontName> {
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

    #[test]
    fn a_new_project_is_set_in_shipped_fonts_only() {
        let sans = |rest: &[&str]| -> Vec<_> {
            let names = rest.iter().map(|name| FontName::named(name));
            names.chain([FontName::AnySans]).collect()
        };
        let new = |theme: serde_json::Value| {
            let looks = uncut_core::text::TEXT_LOOKS;
            crate::text::tests::project(json!({ "theme": theme, "textLooks": looks }))
        };
        let plain = new(json!({}));
        let plain = ThemeStyle::of(&plain);
        assert_eq!(*plain.fonts_of_look("sans"), sans(&["Inter"]));
        assert_eq!(*plain.fonts_of_look("DM Sans"), sans(&["DM Sans", "Inter"]));
        assert_eq!(
            *plain.fonts(Some("mono")),
            [FontName::named("JetBrains Mono"), FontName::AnyMono]
        );
        let themed = new(json!({ "fonts": { "sans": "Avenir" } }));
        let themed = ThemeStyle::of(&themed);
        for look in ["sans", "DM Sans"] {
            assert_eq!(*themed.fonts_of_look(look), sans(&["Avenir", "Inter"]));
        }
        assert_eq!(*component_fonts(false), sans(&["DM Sans", "Inter"]));
    }
}
