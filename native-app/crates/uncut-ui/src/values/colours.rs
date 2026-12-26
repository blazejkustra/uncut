//! Colours as the project writes them: a token of its theme, or a number.

use gpui::{Rgba, SharedString};
use uncut_model::Project;

use crate::parts::{Named, parse_hex};
use crate::theme;

/// What a project without a theme means by its tokens.
const TOKENS: [(&str, &str, &str); 4] = [
    ("fg", "Text", "#F2F1EE"),
    ("bg", "Background", "#0A0A0B"),
    ("mute", "Muted", "#8C8C91"),
    ("accent", "Accent", "#99DAFF"),
];

const OTHERS: [(&str, &str); 4] = [
    ("White", "#FFFFFF"),
    ("Black", "#000000"),
    ("Navy", "#0B1D3A"),
    ("Sand", "#F5C26B"),
];

fn of_theme<'a>(project: &'a Project, token: &str) -> Option<&'a String> {
    project.theme.as_ref()?.colors.as_ref()?.get(token)
}

fn resolved(project: &Project, text: &str) -> Option<Rgba> {
    let usual = TOKENS.iter().find(|(token, _, _)| *token == text);
    let own = of_theme(project, text).and_then(|colour| parse_hex(colour));
    own.or_else(|| parse_hex(usual.map_or(text, |(_, _, colour)| colour)))
}

fn name_of(text: &str) -> SharedString {
    let usual = TOKENS.iter().find(|(token, _, _)| *token == text);
    match usual {
        Some((_, name, _)) => (*name).into(),
        None if text.starts_with('#') => text.to_uppercase().into(),
        None => text.to_string().into(),
    }
}

pub fn named(project: &Project, text: &str) -> Named {
    Named {
        name: name_of(text),
        value: text.to_string(),
        colour: resolved(project, text).unwrap_or(theme::DISABLED),
    }
}

/// The colours a picker offers: the project's own first.
pub fn offered(project: &Project) -> Vec<Named> {
    let colors = project
        .theme
        .as_ref()
        .and_then(|theme| theme.colors.as_ref());
    let own = colors.into_iter().flat_map(|colors| colors.keys());
    let own = own.filter(|name| TOKENS.iter().all(|(token, _, _)| token != name));
    let tokens = TOKENS.iter().map(|(token, _, _)| named(project, token));
    let others = OTHERS.iter().map(|(name, colour)| Named {
        name: (*name).into(),
        ..named(project, colour)
    });
    tokens
        .chain(own.map(|token| named(project, token)))
        .chain(others)
        .collect()
}
