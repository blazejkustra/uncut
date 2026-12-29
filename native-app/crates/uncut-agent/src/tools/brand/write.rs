use serde_json::{Value, json};
use uncut_compat::text::slug;
use uncut_protocol::agent::{BrandAsk, BrandFieldChange, CardKind, ItemCard};
use uncut_protocol::{
    BrandActive, BrandFile, BrandFileKind, BrandImport, BrandImported, BrandKit, BrandSaveKit,
    BrandScope, BrandSetActive, BrandState, ImportBrand, LogoSlot, SaveKit, call as ask,
};

use super::super::arguments::{text, words};
use super::super::import_plan::Place;
use super::super::{Arguments, Call, ToolAnswer};
use super::kit::{Given, changes};
use super::{in_words, kit_of, state_for};
use crate::js::head;
use crate::permissions::paths::expand_home;
use crate::posix;
use crate::team::{Asks, Patience, Verdict};

const NO_KIT: &str =
    "No kit to write into: pass kit (an id from brand_read) or name for a new kit.";
const DONT_ASK_AGAIN: &str = "its colours and fonts weren't changed. Don't put them in again in this turn; a reference's colours belong in style.";
const STOPPED: &str = "The turn was stopped: the kit's colours and fonts stay as they were.";

struct Start {
    kit: BrandKit,
    is_new: bool,
}

pub async fn write(call: Call) -> ToolAnswer {
    let written = write_kit(&call).await;
    written.map_or_else(ToolAnswer::refused, |answer| ToolAnswer::value(&answer))
}

async fn write_kit(call: &Call) -> Result<Value, String> {
    let state = state_for(call).await?;
    let start = start_of(&state, &call.arguments)?;
    let mut given = Given {
        arguments: call.arguments.clone(),
        ..Given::default()
    };
    given.added_to(&start.kit)?;
    let folder = KitFolder {
        call,
        kit: &start.kit,
        names: state
            .files
            .get(&start.kit.id)
            .into_iter()
            .flatten()
            .map(|(name, _)| name.as_str())
            .collect(),
    };
    let mut notes = folder.fill(&mut given).await?;
    let Asked {
        kit,
        is_as_before,
        note,
    } = asked(call, &start, &given).await?;
    let keeps = note.is_some();
    notes.extend(note);
    if is_as_before {
        say(call, format!("Kept the kit {} as it is", kit.name)).await;
        return Ok(json!({ "saved": null, "kit": in_words(&state, &kit.id), "notes": notes }));
    }
    let id = kit.id.clone();
    let saved = ask::<BrandSaveKit>(&call.caller.hosts().client, SaveKit { kit }).await;
    let saved = saved.map_err(|why| format!("Couldn't save the kit: {}", why.message))?;
    let kit = kit_of(&saved, &id).ok_or("Couldn't save the kit: it isn't there.")?;
    let is_chosen = start.is_new && state.active.kit.is_none() && choose(call, &state, &id).await;
    let what = match call.arguments.contains_key("style") {
        _ if keeps => format!("Saved the kit {} with its old colours and fonts", kit.name),
        true => format!("Style guide written into {}", kit.name),
        false if start.is_new => format!("New kit {}", kit.name),
        false => format!("Saved the kit {}", kit.name),
    };
    say(call, what).await;
    let mut answer = json!({
        "saved": id,
        "scope": match kit.scope {
            BrandScope::Global => "the user's library: every project can pick it",
            BrandScope::Project => "pinned to this project",
        },
        "kit": in_words(&saved, &id),
    });
    if is_chosen {
        answer["note"] = "It's now this project's kit.".into();
    }
    if !notes.is_empty() {
        answer["notes"] = notes.into();
    }
    Ok(answer)
}

async fn say(call: &Call, what: String) {
    let mut card = ItemCard::new(CardKind::Brand);
    card.text = Some(what.clone());
    call.caller.add_card(card, what).await;
}

fn start_of(state: &BrandState, arguments: &Arguments) -> Result<Start, String> {
    let known = |kit: &BrandKit| Start {
        kit: kit.clone(),
        is_new: false,
    };
    if let Some(id) = text(arguments, "kit") {
        let kit = kit_of(state, id).map(known);
        return kit.ok_or_else(|| format!("There's no kit \"{id}\". brand_read lists them; pass name (and no kit) to make a new one."));
    }
    let Some(name) = words(arguments, "name") else {
        return state.active_kit().map(known).ok_or_else(|| NO_KIT.into());
    };
    let id = slug(name, "kit");
    if let Some(kit) = kit_of(state, &id) {
        return Ok(known(kit));
    }
    let scope = match text(arguments, "scope") {
        Some("project") => BrandScope::Project,
        _ => BrandScope::Global,
    };
    Ok(Start {
        kit: BrandKit {
            id,
            name: head(name, 80),
            scope,
            ..BrandKit::default()
        },
        is_new: true,
    })
}

/// The kit as it will be.
struct Asked {
    kit: BrandKit,
    /// The user said no and nothing else was to change.
    is_as_before: bool,
    /// Why its colours and fonts stay.
    note: Option<String>,
}

impl Asked {
    fn allowed(kit: BrandKit) -> Self {
        Self {
            kit,
            is_as_before: false,
            note: None,
        }
    }
}

/// The user is asked before a kit loses colours or fonts that it had.
async fn asked(call: &Call, start: &Start, given: &Given) -> Result<Asked, String> {
    let after = given.added_to(&start.kit)?;
    let changed = changes(&start.kit, &after);
    if start.is_new || changed.is_empty() {
        return Ok(Asked::allowed(after));
    }
    let verdict = ask_about(call, &start.kit.name, changed).await;
    // The user may have changed the kit while the card waited.
    let state = state_for(call).await?;
    let before = kit_of(&state, &start.kit.id).unwrap_or(&start.kit);
    let after = given.added_to(before)?;
    let why = match verdict {
        Ok(Verdict::Allowed) => return Ok(Asked::allowed(after)),
        Err(why) => why,
        Ok(Verdict::Refused) => format!("The user kept the kit as it is: {DONT_ASK_AGAIN}"),
        Ok(Verdict::TimedOut) => format!("The user didn't answer: {DONT_ASK_AGAIN}"),
        Ok(Verdict::Stopped) => STOPPED.to_owned(),
    };
    let kept = BrandKit {
        colors: before.colors.clone(),
        fonts: before.fonts.clone(),
        ..after
    };
    Ok(Asked {
        is_as_before: kept == *before,
        kit: kept,
        note: Some(why),
    })
}

async fn ask_about(
    call: &Call,
    kit: &str,
    changes: Vec<BrandFieldChange>,
) -> Result<Verdict, String> {
    let fields = changes.iter().map(|change| change.field.to_lowercase());
    let fields = fields.collect::<Vec<_>>().join(" and ");
    let text = format!("Change the {fields} of the kit \"{kit}\"");
    let about = BrandAsk {
        kit: kit.to_owned(),
        changes,
    };
    let asks = Asks::Brand;
    let answer = call.caller.ask(asks, &text, Patience::Approval, |card| {
        card.brand = Some(about);
    });
    answer.await.map(|answer| answer.verdict)
}

/// Whether the project uses the kit now.
async fn choose(call: &Call, state: &BrandState, kit: &str) -> bool {
    let active = BrandActive {
        kit: Some(kit.to_owned()),
        skills: state.active.skills.clone(),
    };
    ask::<BrandSetActive>(&call.caller.hosts().client, active)
        .await
        .is_ok()
}

struct KitFolder<'a> {
    call: &'a Call,
    kit: &'a BrandKit,
    /// Of the files that are in it.
    names: Vec<&'a str>,
}

impl KitFolder<'_> {
    /// Brings in the files that the call names, and says what an import found.
    async fn fill(&self, given: &mut Given) -> Result<Vec<String>, String> {
        let arguments = &self.call.arguments;
        let logos = [
            ("light", &mut given.logos.light),
            ("dark", &mut given.logos.dark),
            ("mark", &mut given.logos.mark),
        ];
        for (slot, logo) in logos {
            let source = arguments
                .get("logos")
                .and_then(|logos| logos[slot].as_str());
            if let Some(source) = source.map(str::trim).filter(|source| !source.is_empty()) {
                *logo = Some(self.logo(source, slot).await?);
            }
        }
        let fonts = given
            .arguments
            .get_mut("fonts")
            .and_then(Value::as_array_mut);
        for font in fonts.into_iter().flatten() {
            let family = font["family"].as_str().unwrap_or_default().to_owned();
            let source = font["file"].as_str().map(str::trim).unwrap_or_default();
            if !source.is_empty() {
                font["file"] = self.font(source, &family).await?.into();
            }
        }
        let Some(source) = words(arguments, "import") else {
            return Ok(Vec::new());
        };
        let brought = self.bring(source).await;
        let brought = brought.map_err(|why| format!("Couldn't import from {source}: {why}"))?;
        let mut notes = Vec::new();
        if !brought.files.is_empty() {
            let files = brought.files.iter().map(of_file).collect::<Vec<_>>();
            notes.push(format!("Imported {}.", files.join(", ")));
        }
        if brought.page.is_some() {
            notes.push("The colours, fonts and words found there fill what the kit lacked.".into());
        }
        given.files = brought.files;
        given.page = brought.page;
        Ok(notes)
    }

    async fn logo(&self, source: &str, slot: &str) -> Result<String, String> {
        let failed = |why| format!("Couldn't bring in the {slot} logo: {why}");
        let logo = self
            .one(source, BrandFileKind::Logo)
            .await
            .map_err(failed)?;
        logo.ok_or_else(|| format!("{source} has no logo picture (SVG, PNG, JPEG, WebP, GIF)."))
    }

    async fn font(&self, source: &str, family: &str) -> Result<String, String> {
        let failed = |why| format!("Couldn't bring in the font file for {family}: {why}");
        let font = self
            .one(source, BrandFileKind::Font)
            .await
            .map_err(failed)?;
        font.ok_or_else(|| format!("{source} isn't a font file (TTF, OTF, WOFF, WOFF2)."))
    }

    /// The first file of the kind, by its name in the kit's folder.
    async fn one(&self, source: &str, kind: BrandFileKind) -> Result<Option<String>, String> {
        if self.names.contains(&source) {
            return Ok(Some(source.to_owned()));
        }
        let mut files = self.bring(source).await?.files.into_iter();
        Ok(files.find(|file| file.kind == kind).map(|file| file.name))
    }

    async fn bring(&self, source: &str) -> Result<BrandImported, String> {
        let from = ImportBrand {
            kit: self.kit.id.clone(),
            scope: self.kit.scope,
            source: self.readable(source).await?,
        };
        let brought = ask::<BrandImport>(&self.call.caller.hosts().client, from).await;
        brought.map_err(|refusal| refusal.message)
    }

    /// The rules for the agent's own Read count for its files here too.
    async fn readable(&self, source: &str) -> Result<String, String> {
        if !source.starts_with(['/', '~', '.', '$']) {
            return Ok(source.to_owned());
        }
        let place = Place::of(self.call).await;
        let path = posix::resolve(&place.project, &expand_home(source, &place.home));
        match self.call.caller.why_not_read(&path).await {
            Some(refusal) => Err(refusal),
            None => Ok(place.real(&path)),
        }
    }
}

fn of_file(file: &BrandFile) -> String {
    let what = match (file.kind, file.slot) {
        (BrandFileKind::Font, _) => "font",
        (BrandFileKind::Logo, Some(LogoSlot::Dark)) => "logo, dark",
        (BrandFileKind::Logo, Some(LogoSlot::Mark)) => "logo, mark",
        (BrandFileKind::Logo, _) => "logo, light",
    };
    format!("{} ({what})", file.name)
}
