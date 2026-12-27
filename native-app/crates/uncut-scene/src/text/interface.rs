//! The fonts that a Mac's own interface writes other scripts in. Browsers turn to them for the
//! letters that the system's font lacks.

use std::ops::RangeInclusive;

use parley::FontContext;
use parley::style::{FontFamily, FontFamilyName};

use super::{FontName, TextNode};

const SCRIPTS: [(RangeInclusive<char>, &str); 19] = [
    ('\u{530}'..='\u{58f}', ".SF Armenian"),
    ('\u{590}'..='\u{5ff}', ".SF Hebrew"),
    ('\u{600}'..='\u{77f}', ".SF Arabic"),
    ('\u{8a0}'..='\u{8ff}', ".SF Arabic"),
    ('\u{900}'..='\u{97f}', ".SF Devanagari"),
    ('\u{980}'..='\u{9ff}', ".SF Bangla"),
    ('\u{a00}'..='\u{a7f}', ".SF Gurmukhi"),
    ('\u{a80}'..='\u{aff}', ".SF Gujarati"),
    ('\u{b00}'..='\u{b7f}', ".SF Odia"),
    ('\u{b80}'..='\u{bff}', ".SF Tamil"),
    ('\u{c00}'..='\u{c7f}', ".SF Telugu"),
    ('\u{c80}'..='\u{cff}', ".SF Kannada"),
    ('\u{d00}'..='\u{d7f}', ".SF Malayalam"),
    ('\u{e00}'..='\u{e7f}', ".ThonburiUI"),
    ('\u{10a0}'..='\u{10ff}', ".SF Georgian"),
    ('\u{1100}'..='\u{11ff}', ".Apple SD Gothic NeoI"),
    ('\u{3040}'..='\u{30ff}', ".Hiragino Kaku Gothic Interface"),
    ('\u{3130}'..='\u{318f}', ".Apple SD Gothic NeoI"),
    ('\u{ac00}'..='\u{d7af}', ".Apple SD Gothic NeoI"),
];

/// Those that a text needs. None on other systems, and none for a text in another font than the
/// interface's, whose missing letters come from the fonts for documents.
pub(super) fn fonts_for(fonts: &mut FontContext, node: &TextNode) -> Vec<&'static str> {
    let mut found = Vec::new();
    if !cfg!(target_os = "macos") || !is_set_in_it(fonts, &node.style.fonts) {
        return found;
    }
    for letter in node.text.chars().filter(|letter| !letter.is_ascii()) {
        let script = SCRIPTS.iter().find(|(range, _)| range.contains(&letter));
        if let Some((_, family)) = script.filter(|(_, family)| !found.contains(family)) {
            found.push(*family);
        }
    }
    found
}

/// Whether the first font that is there is the interface's own.
fn is_set_in_it(fonts: &mut FontContext, names: &[FontName]) -> bool {
    let first = names.iter().find(|name| match name {
        FontName::Named(family) => fonts.collection.family_id(family).is_some(),
        _ => true,
    });
    matches!(first, Some(FontName::System | FontName::SystemMono))
}

/// Named fonts first, then those for other scripts, then whatever font there is.
pub(super) fn family_list<'a>(names: &'a [FontName], interface: &[&'static str]) -> FontFamily<'a> {
    let is_any = |name: &&FontName| matches!(name, FontName::AnySans | FontName::AnyMono);
    let named = names.iter().filter(|name| !is_any(name));
    let any = names.iter().filter(is_any);
    let interface = interface.iter().map(|family| FontFamilyName::named(family));
    let families = named.map(FontName::family);
    FontFamily::List(
        families
            .chain(interface)
            .chain(any.map(FontName::family))
            .collect(),
    )
}
