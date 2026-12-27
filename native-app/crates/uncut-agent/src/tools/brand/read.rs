use std::collections::BTreeMap;

use serde_json::{Value, json};
use uncut_protocol::{BrandFont, BrandKit, BrandLogos, BrandState, LogoSlot};

use super::super::arguments::text;
use super::super::reference::ending_of;
use super::super::{Call, ToolAnswer, ToolPart};
use super::{in_words, kit_of, state_for};
use crate::hosts::{Edit, Picture};

const PICTURES: [&str; 6] = ["svg", "png", "jpg", "jpeg", "webp", "gif"];
const NO_KITS: &str = "Don't invent a logo, colours or fonts. Find the brand on its own site (the logo file, colours, fonts) or in the folders the user named, and save it with brand_write (logos and font files from a path or an https address); ask_user only when you can't.";
const NOT_CHOSEN: &str = "Don't invent a logo, colours or fonts. Ask the user (ask_user) which of their kits this video uses (they choose it in the Brand panel), or find the brand on its own site and save it with brand_write.";
const NO_LOGOS: &str = "The kit has no logo files: find them (the brand's site, the folders the user named) and add them with brand_write logos; never draw or retype a logo.";
const NEXT: &str = "Use these by default: media_import a logo's path to place it (or uncut:brand/logo-… in a graphic), the colours by role in backgrounds, text and graphics (and the project's theme), the fonts in text style.font and graphics CSS, the tone in every line of copy.";

type Files = BTreeMap<String, String>;

struct Logo<'a> {
    slot: LogoSlot,
    name: &'a str,
    path: Option<&'a str>,
}

pub async fn read(call: Call) -> ToolAnswer {
    let state = match state_for(&call).await {
        Ok(state) => state,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let named = text(&call.arguments, "kit");
    let id = named.or(state.active.kit.as_deref());
    let Some(kit) = id.and_then(|id| kit_of(&state, id)) else {
        return ToolAnswer::value(&without_a_kit(&state, named));
    };
    let files = state.files.get(&kit.id).cloned().unwrap_or_default();
    match text(&call.arguments, "file") {
        Some(name) => file(&call, kit, &files, name).await,
        None => whole(&call, &state, kit, &files).await,
    }
}

fn without_a_kit(state: &BrandState, named: Option<&str>) -> Value {
    let kits = state.kits.iter();
    let kits = kits.map(|kit| json!({ "id": kit.id, "name": kit.name, "scope": kit.scope }));
    json!({
        "kit": null,
        "kits": kits.collect::<Vec<_>>(),
        "message": match named {
            Some(id) => format!("There's no kit \"{id}\"."),
            None => "This project has no brand kit.".to_owned(),
        },
        "next": if state.kits.is_empty() { NO_KITS } else { NOT_CHOSEN },
    })
}

async fn file(call: &Call, kit: &BrandKit, files: &Files, name: &str) -> ToolAnswer {
    let Some(path) = files.get(name) else {
        let names: Vec<_> = files.keys().map(String::as_str).collect();
        let names = match names.is_empty() {
            true => "(none)".to_owned(),
            false => names.join(", "),
        };
        return ToolAnswer::refused(format!(
            "The kit has no file \"{name}\". Its files: {names}."
        ));
    };
    let ending = ending_of(path);
    if !PICTURES.contains(&ending.as_str()) {
        let note = "media_import this path to use it.";
        return ToolAnswer::value(&json!({ "file": name, "path": path, "note": note }));
    }
    let slot = logos_of(kit, files).find(|logo| logo.name == name);
    let slot = slot.map(|logo| logo.slot);
    match draw(call, path, slot.unwrap_or(LogoSlot::Mark)).await {
        Ok(picture) => {
            let how = match (ending.as_str(), slot) {
                ("svg", Some(slot)) => format!(
                    " (an SVG: drawn here as a PNG; media_import keeps it vector, and in a graphic uncut:brand/logo-{} inlines it)",
                    key(slot)
                ),
                ("svg", None) => " (an SVG: drawn here as a PNG; media_import keeps it vector, and in a graphic paste its <svg> inline, read from this path as it is, never redrawn)".to_owned(),
                _ => String::new(),
            };
            let kit = &kit.name;
            let text = format!(
                "{name} from the kit \"{kit}\": {path}{how}. media_import this path to place it."
            );
            ToolAnswer {
                parts: vec![ToolPart::Text(text), ToolPart::Picture(picture)],
                is_error: false,
            }
        }
        Err(why) => ToolAnswer::value(&json!({
            "file": name,
            "path": path,
            "note": format!("Couldn't draw it ({why}); media_import this path to place it."),
        })),
    }
}

async fn whole(call: &Call, state: &BrandState, kit: &BrandKit, files: &Files) -> ToolAnswer {
    let logos: Vec<_> = logos_of(kit, files).collect();
    let shown = logos.iter().map(|logo| {
        let key = key(logo.slot);
        let about = json!({
            "name": logo.name, "path": logo.path, "inGraphics": format!("uncut:brand/logo-{key}"),
        });
        (key.to_owned(), about)
    });
    let skills = state.skills.iter();
    let skills = skills.filter(|skill| state.active.skills.contains(&skill.id));
    let skills = skills.map(
        |skill| json!({ "name": skill.id, "title": skill.name, "description": skill.description }),
    );
    let missing = missing_fonts(call, kit).await;
    let mut about = json!({
        "kit": in_words(state, &kit.id),
        "colors": kit.colors,
        "fonts": kit.fonts.iter().map(|font| of_font(font, files, missing.as_deref())).collect::<Vec<_>>(),
        "logos": Value::Object(shown.collect()),
        "files": files,
        "skills": skills.collect::<Vec<_>>(),
        "next": NEXT,
    });
    let is_lost = |font: &&BrandFont| !is_there(font, files, missing.as_deref()).unwrap_or(true);
    let lost = kit.fonts.iter().filter(is_lost);
    let lost: Vec<_> = lost.map(|font| format!("\"{}\"", font.family)).collect();
    if !lost.is_empty() {
        about["fontsMissing"] = without_files(&lost).into();
    }
    let on_disk = logos.iter();
    let on_disk: Vec<_> = on_disk
        .filter_map(|logo| Some((logo, logo.path?)))
        .collect();
    if on_disk.is_empty() {
        about["logosMissing"] = NO_LOGOS.into();
    }
    let mut answer = ToolAnswer::value(&about);
    for (logo, path) in on_disk {
        let name = logo.name;
        match draw(call, path, logo.slot).await {
            Ok(picture) => answer.parts.extend([
                ToolPart::Text(format!("Logo: {}, {name}:", label(logo.slot))),
                ToolPart::Picture(picture),
            ]),
            Err(why) => {
                let text = format!("Logo {name} couldn't be drawn: {why}.");
                answer.parts.push(ToolPart::Text(text));
            }
        }
    }
    answer
}

fn without_files(families: &[String]) -> String {
    let (has, is) = match families.len() {
        1 => ("has", "isn't"),
        _ => ("have", "aren't"),
    };
    format!(
        "{} {has} no font file in the kit and {is} installed: add the file (brand_write fonts with file) or it falls back to another font.",
        families.join(", ")
    )
}

fn logos_of<'a>(kit: &'a BrandKit, files: &'a Files) -> impl Iterator<Item = Logo<'a>> {
    let BrandLogos { light, dark, mark } = &kit.logos;
    let slots = [
        (LogoSlot::Light, light),
        (LogoSlot::Dark, dark),
        (LogoSlot::Mark, mark),
    ];
    slots.into_iter().filter_map(|(slot, name)| {
        let name = name.as_deref()?;
        let path = files.get(name).map(String::as_str);
        Some(Logo { slot, name, path })
    })
}

fn key(slot: LogoSlot) -> &'static str {
    match slot {
        LogoSlot::Light => "light",
        LogoSlot::Dark => "dark",
        LogoSlot::Mark => "mark",
    }
}

fn label(slot: LogoSlot) -> &'static str {
    match slot {
        LogoSlot::Light => "the logo for light backgrounds",
        LogoSlot::Dark => "the logo for dark backgrounds",
        LogoSlot::Mark => "the logo mark",
    }
}

async fn draw(call: &Call, path: &str, slot: LogoSlot) -> Result<Picture, String> {
    let host = call.caller.hosts().frames.clone();
    let host = host.ok_or("nothing can be drawn here")?;
    let drawn = host.draw_logo(path.into(), slot).await;
    drawn.map_err(|refusal| refusal.message)
}

/// None when nobody can tell.
async fn missing_fonts(call: &Call, kit: &BrandKit) -> Option<Vec<String>> {
    let host = call.caller.hosts().graphics.clone()?;
    let families = kit.fonts.iter().map(|font| font.family.clone()).collect();
    host.missing_fonts(Edit::of(&call.view), families)
        .await
        .ok()
}

fn is_there(font: &BrandFont, files: &Files, missing: Option<&[String]>) -> Option<bool> {
    let has_file = font
        .file
        .as_ref()
        .is_some_and(|name| files.contains_key(name));
    match has_file {
        true => Some(true),
        false => missing.map(|missing| !missing.contains(&font.family)),
    }
}

fn of_font(font: &BrandFont, files: &Files, missing: Option<&[String]>) -> Value {
    let mut about = json!(font);
    if let Some(name) = &font.file {
        about["path"] = files.get(name).cloned().into();
    }
    about["available"] = is_there(font, files, missing).into();
    about
}
