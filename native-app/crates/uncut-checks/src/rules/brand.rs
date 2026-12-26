use serde_json::Value;
use uncut_compat::text::trim;
use uncut_core::component::SOLID;
use uncut_model::{Item, ItemType, Object, Op};

use super::Findings;
use crate::check::{Finding, Fix};
use crate::context::{Context, field, is_locked, update};
use crate::evidence::{BrandPalette, Evidence, Missing};
use crate::text::label;

const SOLID_COLOURS: [&str; 3] = ["color", "to", "via"];

pub(crate) fn brand_colours(context: &Context, evidence: &dyn Evidence, findings: &mut Findings) {
    match evidence.brand() {
        Some(Some(brand)) => foreign_colours(context, brand, findings),
        Some(None) => {}
        None => findings.miss(Missing::BrandKit),
    }
}

fn foreign_colours(context: &Context, brand: &BrandPalette, findings: &mut Findings) {
    let palette = Palette::new(brand);
    if palette.0.is_empty() {
        return;
    }
    for lane in &context.lanes {
        if lane.track.hidden == Some(true) {
            continue;
        }
        for (track, item, start) in lane.placed() {
            let Some(repaint) = palette.repaint(item) else {
                continue;
            };
            let message = format!(
                "{} uses {}, not a colour of the kit \"{}\".",
                repaint.subject,
                repaint.foreign.join(", "),
                brand.kit
            );
            let summary = format!("Use the kit's colours on {}", repaint.place);
            let fix = Fix::new(summary, vec![repaint.op]);
            findings.add(
                Finding::new(format!("brand-colours:{}", item.id), message)
                    .item(&item.id)
                    .at(start)
                    .fix((!is_locked(track, item)).then_some(fix)),
            );
        }
    }
}

/// The colours of a kit as "#rrggbb".
struct Palette(Vec<String>);

/// An item with colours that aren't the kit's, and the edit that swaps them.
struct Repaint {
    subject: String,
    place: String,
    foreign: Vec<String>,
    op: Op,
}

impl Palette {
    fn new(brand: &BrandPalette) -> Self {
        let mut colours = Vec::new();
        for colour in brand.colours.iter().filter_map(|colour| six_digits(colour)) {
            if !colours.contains(&colour) {
                colours.push(colour);
            }
        }
        Self(colours)
    }

    fn repaint(&self, item: &Item) -> Option<Repaint> {
        match item.item_type {
            ItemType::Text => self.repaint_text(item),
            ItemType::Component if item.component.as_deref() == Some(SOLID) => {
                self.repaint_solid(item)
            }
            _ => None,
        }
    }

    fn repaint_text(&self, item: &Item) -> Option<Repaint> {
        let mut style = item.style.clone()?;
        let mut foreign = Vec::new();
        foreign.extend(self.swap(&mut style, "color"));
        for part in ["stroke", "background"] {
            if let Some(Value::Object(part)) = style.get_mut(part) {
                foreign.extend(self.swap(part, "color"));
            }
        }
        let name = format!("\"{}\"", label(item.text.as_deref()));
        (!foreign.is_empty()).then(|| Repaint {
            subject: name.clone(),
            place: name,
            foreign,
            op: update(item, field("style", style)),
        })
    }

    fn repaint_solid(&self, item: &Item) -> Option<Repaint> {
        let mut props = item.props.clone()?;
        let foreign: Vec<_> = SOLID_COLOURS
            .iter()
            .filter_map(|key| self.swap(&mut props, key))
            .collect();
        (!foreign.is_empty()).then(|| Repaint {
            subject: "A background".to_owned(),
            place: "the background".to_owned(),
            foreign,
            op: update(item, field("props", props)),
        })
    }

    /// Puts the kit's nearest colour in the place of a foreign one, and returns that.
    fn swap(&self, colours: &mut Object, key: &str) -> Option<String> {
        let colour = six_digits(colours.get(key)?.as_str()?)?;
        if self.0.contains(&colour) {
            return None;
        }
        colours.insert(key.to_owned(), self.nearest(&colour).into());
        Some(colour)
    }

    fn nearest<'a>(&'a self, colour: &'a str) -> &'a str {
        let distance = |other: &String| {
            let parts = channels(colour).into_iter().zip(channels(other));
            parts.map(|(a, b)| (a - b).pow(2)).sum::<i32>()
        };
        let nearest = self.0.iter().min_by_key(|other| distance(other));
        nearest.map_or(colour, String::as_str)
    }
}

/// "#fff" and " #FFFFFF" as "#ffffff". None for anything but a hex colour, such as a theme's token.
fn six_digits(colour: &str) -> Option<String> {
    let digits = trim(colour).strip_prefix('#')?;
    if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let digits = digits.to_ascii_lowercase();
    match digits.len() {
        3 => {
            let doubled = digits.chars().flat_map(|digit| [digit, digit]);
            Some(std::iter::once('#').chain(doubled).collect())
        }
        6 => Some(format!("#{digits}")),
        _ => None,
    }
}

fn channels(colour: &str) -> [i32; 3] {
    let channel = |at: usize| i32::from_str_radix(&colour[at..at + 2], 16).unwrap_or(0);
    [channel(1), channel(3), channel(5)]
}
