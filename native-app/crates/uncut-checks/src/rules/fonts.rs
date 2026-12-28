use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use serde_json::Value;
use uncut_compat::text::trim;
use uncut_core::captions::{Cards, SPOKEN, language_name};
use uncut_core::text::{SHIPPED_MONO, SHIPPED_SANS, has_shipped_fonts, instead_of_system};
use uncut_model::{Frame, Id, Item, ItemType, Project};

use super::Findings;
use crate::check::{Check, Finding};
use crate::context::{Context, first_of};
use crate::evidence::{Evidence, Machine, Missing, StandIn};
use crate::sound::SoundProfile;
use crate::text::single_spaced;

const HINT: &str = "Use DM Sans, DM Mono, a font of the brand kit or one installed on this Mac, or add the font's file to the kit (brand_write fonts with file).";
const EMOJI_HINT: &str = "Tell the user to install an emoji font on the computer that Uncut runs on (fonts-noto-color-emoji on Debian and Ubuntu) and to start Uncut again, or leave the emoji out.";
const SYSTEM_HINT: &str = "On a Mac they keep its system font. To have the same letters and line breaks everywhere, give them a font that ships with Uncut: Inter, DM Sans, JetBrains Mono or DM Mono.";
const LETTERS_HINT: &str = "Nothing is missing on the picture, but these letters look different from the rest. For one look, set the captions in a font that has them.";
const MOST_LETTERS: usize = 6;
const OF_THEME: &str = "font-missing:theme:";
const LONGEST_NAME: usize = 80;
/// What CSS always draws, and the names every Mac knows for its own fonts.
const GENERIC: [&str; 20] = [
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "emoji",
    "math",
    "fangsong",
    "-apple-system",
    "blinkmacsystemfont",
    "inherit",
    "initial",
    "unset",
    "revert",
    "default",
];

/// Looks families up, and notes those nobody could.
struct Shelf<'a> {
    evidence: &'a dyn Evidence,
    known: IndexMap<String, bool>,
    machine: Option<Machine>,
    has_shipped_fonts: bool,
}

impl Shelf<'_> {
    fn has(&mut self, family: &str, findings: &mut Findings) -> bool {
        if let Some(has) = self.known.get(family) {
            return *has;
        }
        let has = is_generic(family)
            || self.evidence.has_font(family).unwrap_or_else(|| {
                findings.miss(Missing::Font(family.to_owned()));
                true
            });
        self.known.insert(family.to_owned(), has);
        has
    }

    /// The computer that lacks a font.
    fn place(&self) -> &'static str {
        self.machine.map_or("this Mac", |machine| machine.name)
    }

    fn hint(&self) -> String {
        HINT.replace("this Mac", self.place())
    }

    /// What a graphic draws in place of these fonts. An SVG looks for a likely one itself.
    fn stand_ins_in(&self, src: &str, missing: &[String]) -> String {
        if self.machine.is_none() || src.ends_with(".svg") {
            return "another font".to_owned();
        }
        let is_mono = |family: &String| family.to_ascii_lowercase().contains("mono");
        let (mono, sans): (Vec<_>, Vec<_>) = missing.iter().partition(|family| is_mono(family));
        let sans = (!sans.is_empty()).then_some("DM Sans");
        let mono = (!mono.is_empty()).then_some(SHIPPED_MONO);
        let fonts: Vec<_> = sans.into_iter().chain(mono).collect();
        fonts.join(" and ")
    }

    /// What is drawn in place of a missing font.
    fn stand_in(&self, is_mono: bool) -> &'static str {
        match self.machine {
            None => "another font",
            Some(machine) if machine.has_system_fonts && !self.has_shipped_fonts => {
                "the Mac's system font"
            }
            _ if is_mono => SHIPPED_MONO,
            _ => SHIPPED_SANS,
        }
    }
}

pub(crate) fn missing_fonts(context: &Context, evidence: &dyn Evidence, findings: &mut Findings) {
    let mut shelf = Shelf {
        evidence,
        known: IndexMap::new(),
        machine: evidence.machine(),
        has_shipped_fonts: has_shipped_fonts(context.project),
    };
    in_system_fonts(context, &shelf, findings);
    in_theme(context, &mut shelf, findings);
    in_texts(context, &mut shelf, findings);
    in_captions(context, &mut shelf, findings);
    in_graphics(context, &mut shelf, findings);
    in_emoji(context, evidence, findings);
    in_letters(context, evidence, findings);
}

/// Texts and captions of an older project, where the system's font isn't there.
fn in_system_fonts(context: &Context, shelf: &Shelf, findings: &mut Findings) {
    let Some(machine) = shelf.machine.filter(|machine| !machine.has_system_fonts) else {
        return;
    };
    let mut fonts: Vec<_> = Vec::new();
    let mut items = Vec::new();
    let mut starts = Vec::new();
    for (item, start) in shown_items(context) {
        if !matches!(item.item_type, ItemType::Text | ItemType::Captions) {
            continue;
        }
        let Some(font) = instead_of_system(context.project, item.style.as_ref()) else {
            continue;
        };
        items.push(item.id.clone());
        starts.push(start);
        if !fonts.contains(&font) {
            fonts.push(font);
        }
    }
    let texts = match items.len() {
        0 => return,
        1 => "1 text is".to_owned(),
        count => format!("{count} texts are"),
    };
    let message = format!(
        "{texts} set in the Mac's system font, which {} doesn't have: {} instead, so lines can break at other words.",
        machine.name,
        match fonts.as_slice() {
            [font] => format!("{font} is used"),
            _ => format!("{} are used", fonts.join(" and ")),
        }
    );
    findings.add(
        Finding::new("font-missing:system", message)
            .items(items)
            .at(first_of(starts.into_iter()))
            .hint(SYSTEM_HINT)
            .info(),
    );
}

fn in_emoji(context: &Context, evidence: &dyn Evidence, findings: &mut Findings) {
    let shown = shown_items(context);
    let lacking = shown.filter(|(item, _)| evidence.lacks_emoji(&words_of(item)));
    let (items, starts): (Vec<_>, Vec<_>) = lacking
        .map(|(item, start)| (item.id.clone(), start))
        .unzip();
    if items.is_empty() {
        return;
    }
    let message = "No emoji font is installed here, so emoji come out as empty boxes or without their colours.";
    findings.add(
        Finding::new("font-missing:emoji".to_owned(), message.to_owned())
            .items(items)
            .at(first_of(starts.into_iter()))
            .hint(EMOJI_HINT),
    );
}

/// Captions in a language whose letters their font lacks, one finding for each language.
fn in_letters(context: &Context, evidence: &dyn Evidence, findings: &mut Findings) {
    let captions = shown_items(context).filter(|(item, _)| item.item_type == ItemType::Captions);
    let mut lacking: IndexMap<(Option<String>, StandIn), Vec<_>> = IndexMap::new();
    for (item, start) in captions {
        let font = item.style.as_ref().and_then(|style| style.get("font"));
        let font = font.and_then(Value::as_str);
        for shown in Cards::shown(context.project, item) {
            let words = foreign_words(&shown.cards);
            if words.is_empty() {
                continue;
            }
            for found in evidence.stand_ins(font, &words) {
                let same = lacking.keys().position(|(language, other)| {
                    *language == shown.language
                        && (&other.lacking, &other.family) == (&found.lacking, &found.family)
                });
                let place = (item.id.clone(), start);
                match same {
                    Some(index) => lacking[index].push(place),
                    None => {
                        lacking.insert((shown.language.clone(), found), vec![place]);
                    }
                }
            }
        }
    }
    for ((language, stand_in), places) in lacking {
        let (items, starts): (Vec<_>, Vec<_>) = places.into_iter().unzip();
        let code = language.as_deref().unwrap_or(SPOKEN);
        let of = language.as_deref().map_or_else(
            || "The captions".to_owned(),
            |language| format!("The {} captions", language_name(language)),
        );
        let StandIn {
            lacking,
            family,
            letters,
        } = stand_in;
        let some: Vec<_> = letters
            .iter()
            .take(MOST_LETTERS)
            .map(String::as_str)
            .collect();
        let more = if letters.len() > MOST_LETTERS {
            " and others"
        } else {
            ""
        };
        let have = format!(
            "{of} have letters that {lacking} lacks ({}{more})",
            some.join(" ")
        );
        let key = format!(
            "font-missing:letters:{code}:{}",
            family.as_deref().unwrap_or("none")
        );
        let finding = match &family {
            Some(family) => Finding::new(key, format!("{have}: {family} stands in for them."))
                .hint(LETTERS_HINT)
                .info(),
            None => Finding::new(
                key,
                format!("{have}, and no font here has them: boxes are drawn."),
            )
            .hint(HINT),
        };
        findings.add(finding.items(items).at(first_of(starts.into_iter())));
    }
}

/// Each word with other letters than the plain ones, once.
fn foreign_words(cards: &Cards) -> String {
    let texts = cards.as_slice().iter().flat_map(|card| card.line_texts());
    let mut seen = IndexSet::new();
    for text in texts {
        let words = text.split_whitespace().filter(|word| !word.is_ascii());
        seen.extend(words.map(str::to_owned));
    }
    let words: Vec<_> = seen.iter().map(String::as_str).collect();
    words.join(" ")
}

/// What a text or captions say, and what a component is given to say.
fn words_of(item: &Item) -> String {
    let captions = item.words.iter().flatten().map(|word| word.text.as_str());
    let edits = item.edits.iter().flatten().map(|edit| edit.text.as_str());
    let mut words: Vec<_> = item
        .text
        .as_deref()
        .into_iter()
        .chain(captions)
        .chain(edits)
        .collect();
    let mut props: Vec<_> = item.props.iter().flat_map(|props| props.values()).collect();
    while let Some(value) = props.pop() {
        match value {
            Value::String(text) => words.push(text),
            Value::Array(list) => props.extend(list),
            Value::Object(fields) => props.extend(fields.values()),
            _ => {}
        }
    }
    words.join(" ")
}

fn shown_items<'a>(context: &Context<'a>) -> impl Iterator<Item = (&'a Item, Frame)> {
    let lanes = context.lanes.iter();
    let shown = lanes.filter(|lane| lane.track.hidden != Some(true));
    shown.flat_map(|lane| lane.placed().map(|(_, item, start)| (item, start)))
}

fn in_theme(context: &Context, shelf: &mut Shelf, findings: &mut Findings) {
    let theme = context.project.theme.as_ref();
    for (name, family) in theme
        .and_then(|theme| theme.fonts.as_ref())
        .into_iter()
        .flatten()
    {
        if !is_family_name(family) || shelf.has(family, findings) {
            continue;
        }
        let message = format!(
            "The theme's {name} font \"{family}\" isn't bundled, in the brand kit or installed on {}: everything set in it falls back to {}.",
            shelf.place(),
            shelf.stand_in(name == "mono"),
        );
        findings.add(Finding::new(format!("{OF_THEME}{name}"), message).hint(shelf.hint()));
    }
}

/// Gives the finding about a font of the theme the texts and captions set in it.
pub fn place_theme_fonts(project: &Project, checks: &mut [Check]) {
    let context = Context::new(project, None, SoundProfile::default());
    for Check { finding, .. } in checks {
        let Some(name) = finding.key.strip_prefix(OF_THEME) else {
            continue;
        };
        let (items, starts) = set_in(&context, name);
        if !items.is_empty() {
            finding.frame = Some(first_of(starts.into_iter()));
            finding.items = Some(items);
        }
    }
}

fn set_in(context: &Context, name: &str) -> (Vec<Id>, Vec<Frame>) {
    let theme = context.project.theme.as_ref();
    let family = theme.and_then(|theme| theme.fonts.as_ref()?.get(name));
    let words = shown_items(context)
        .filter(|(item, _)| matches!(item.item_type, ItemType::Text | ItemType::Captions));
    let set = words.filter(|(item, _)| {
        let font = context.family_of(item);
        font.token == name || family.is_some_and(|family| font.name == family)
    });
    set.map(|(item, start)| (item.id.clone(), start)).unzip()
}

fn is_themed(context: &Context, family: &str) -> bool {
    let theme = context.project.theme.as_ref();
    let fonts = theme.and_then(|theme| theme.fonts.as_ref());
    let mut themed = fonts.into_iter().flat_map(IndexMap::values);
    themed.any(|font| font == family)
}

fn in_texts(context: &Context, shelf: &mut Shelf, findings: &mut Findings) {
    for text in &context.texts {
        let Some(family) = asked_by_text(context, text.item) else {
            continue;
        };
        if shelf.has(family, findings) || is_themed(context, family) {
            continue;
        }
        let message = format!(
            "\"{}\" asks for the font \"{family}\", which isn't bundled, in the brand kit or installed on {}: it falls back to {}.",
            text.label,
            shelf.place(),
            shelf.stand_in(false),
        );
        findings.add(
            Finding::new(format!("font-missing:{}", text.item.id), message)
                .item(&text.item.id)
                .at(text.start)
                .hint(shelf.hint()),
        );
    }
}

/// One finding for each font: captions are many items that look the same.
fn in_captions(context: &Context, shelf: &mut Shelf, findings: &mut Findings) {
    let mut missing: IndexMap<_, Vec<_>> = IndexMap::new();
    for (item, start) in shown_items(context) {
        if item.item_type != ItemType::Captions {
            continue;
        }
        let Some(family) = asked_by_text(context, item) else {
            continue;
        };
        if !shelf.has(family, findings) && !is_themed(context, family) {
            let lacking = missing.entry(family).or_default();
            lacking.push((item.id.clone(), start));
        }
    }
    for (family, lacking) in missing {
        let (items, starts): (Vec<_>, Vec<_>) = lacking.into_iter().unzip();
        let message = format!(
            "The captions ask for the font \"{family}\", which isn't bundled, in the brand kit or installed on {}: they fall back to {}.",
            shelf.place(),
            shelf.stand_in(false),
        );
        findings.add(
            Finding::new(format!("font-missing:captions:{family}"), message)
                .items(items)
                .at(first_of(starts.into_iter()))
                .hint(shelf.hint()),
        );
    }
}

/// The family a text's own style names, through the theme. None for the app's own faces.
fn asked_by_text<'a>(context: &Context<'a>, item: &'a Item) -> Option<&'a str> {
    let own = item
        .style
        .as_ref()
        .and_then(|style| style.get("font")?.as_str());
    let name = own.filter(|name| !name.is_empty()).unwrap_or("sans");
    let theme = context.project.theme.as_ref();
    let themed = theme.and_then(|theme| theme.fonts.as_ref()?.get(name));
    let family = match themed {
        Some(family) => family,
        None if name == "sans" || name == "mono" => return None,
        None => name,
    };
    is_family_name(family).then_some(family)
}

fn in_graphics(context: &Context, shelf: &mut Shelf, findings: &mut Findings) {
    for (src, uses) in graphics(context) {
        let Some(fonts) = shelf.evidence.graphic_fonts(src) else {
            findings.miss(Missing::GraphicFonts(src.to_owned()));
            continue;
        };
        let mut seen: HashSet<_> = fonts.own.iter().map(|family| family_key(family)).collect();
        let mut missing = Vec::new();
        for family in &fonts.asked {
            if seen.insert(family_key(family)) && !shelf.has(family, findings) {
                missing.push(format!("\"{family}\""));
            }
        }
        if missing.is_empty() {
            continue;
        }
        let message = format!(
            "The graphic {src} asks for {}, which {} bundled, in the brand kit or installed on {}: its text falls back to {}.",
            missing.join(", "),
            if missing.len() == 1 {
                "isn't"
            } else {
                "aren't"
            },
            shelf.place(),
            shelf.stand_ins_in(src, &missing),
        );
        findings.add(
            Finding::new(format!("font-missing:{src}"), message)
                .items(uses.iter().map(|(item, _)| item.id.clone()).collect())
                .at(first_of(uses.iter().map(|(_, start)| *start)))
                .hint(shelf.hint()),
        );
    }
}

/// The shown graphics by their file.
fn graphics<'a>(context: &Context<'a>) -> IndexMap<&'a str, Vec<(&'a Item, Frame)>> {
    let mut graphics: IndexMap<_, Vec<_>> = IndexMap::new();
    for (item, start) in shown_items(context) {
        if item.item_type != ItemType::Graphic {
            continue;
        }
        if let Some(src) = &item.src {
            graphics
                .entry(src.as_str())
                .or_default()
                .push((item, start));
        }
    }
    graphics
}

/// Whether it's a plain name, which is all that ever reaches a font list.
fn is_family_name(family: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b" _.-".contains(&byte);
    (1..=LONGEST_NAME).contains(&family.len()) && family.bytes().all(is_plain)
}

fn is_generic(family: &str) -> bool {
    GENERIC.contains(&family_key(family).as_str())
}

/// A family as compared: without quotes, single-spaced, in lower case.
pub(crate) fn family_key(family: &str) -> String {
    let quotes = ['"', '\''];
    let bare = family.strip_prefix(quotes).unwrap_or(family);
    let bare = bare.strip_suffix(quotes).unwrap_or(bare);
    trim(&single_spaced(bare)).to_lowercase()
}
