//! Whose speech a tool works on: a media, or an item on any track.

use uncut_core::plan::Desk;
use uncut_model::{Id, ItemType, Media, MediaKind, Project, TrackRole};

use super::arguments::given;
use super::{Arguments, ToolAnswer};
use crate::hosts::{Edit, Heard};

/// How an edit follows it: these clips of the main track, or these items wherever they are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Followed {
    pub clips: Option<Vec<Id>>,
    pub items: Option<Vec<Id>>,
}

/// The speech of an item.
pub(super) struct OfItem {
    pub media: Id,
    pub followed: Followed,
}

/// What a call asks about.
pub(super) struct Spoken {
    pub media: Id,
    pub item: Option<Id>,
}

pub(super) fn of_item(desk: &Desk, item: &str) -> Result<OfItem, String> {
    let spot = desk.find(item).ok_or_else(|| {
        format!("There's no item \"{item}\". project_read lists the items on each track.")
    })?;
    let speech = desk.speech_item(spot.item);
    let speech = speech.and_then(|speech| Some((speech, speech.media.as_ref()?)));
    let (speech, media) = speech.ok_or_else(|| {
        format!(
            "{item} has no sound (and no linked or grouped sound), so there's no speech to read."
        )
    })?;
    let clip_of = |id: &str| {
        let mut mates = desk.mates(id);
        let clip = mates.find(|mate| mate.is_main() && mate.item.item_type == ItemType::Clip);
        clip.map(|clip| clip.item.id.clone())
    };
    let clip = if spot.is_main() {
        Some(item.to_string())
    } else {
        clip_of(item).or_else(|| clip_of(&speech.id))
    };
    if let Some(clip) = clip {
        return Ok(OfItem {
            media: media.clone(),
            followed: Followed {
                clips: Some(vec![clip]),
                items: None,
            },
        });
    }
    let scope = desk.transcript_scope(item);
    let (media, items) = match scope {
        Some(scope) => (scope.media, scope.items),
        None => (media.clone(), vec![speech.id.clone()]),
    };
    Ok(OfItem {
        media,
        followed: Followed {
            clips: None,
            items: Some(items),
        },
    })
}

/// The media or item of a call, else the one media that is heard on the main track.
pub(super) fn asked(desk: &Desk, arguments: &Arguments) -> Result<Spoken, String> {
    if let Some(item) = given(arguments, "item") {
        let item = item
            .as_str()
            .ok_or("item must be an item id from project_read.")?;
        let speech = of_item(desk, item)?;
        if let Some(media) = given(arguments, "media")
            && media.as_str() != Some(&speech.media)
        {
            let media = uncut_compat::json::to_text(media);
            return Err(format!(
                "{item}'s speech is {}, not {media}: pass one of them.",
                speech.media
            ));
        }
        return Ok(Spoken {
            media: speech.media,
            item: Some(item.to_string()),
        });
    }
    let media = match given(arguments, "media") {
        Some(media) => media
            .as_str()
            .ok_or("media must be a media id from project_read.")?
            .to_string(),
        None => heard_on_main(desk)?,
    };
    Ok(Spoken { media, item: None })
}

fn heard_on_main(desk: &Desk) -> Result<Id, String> {
    let mut heard = desk.media_on_main();
    match heard.len() {
        0 => Err("No clip with sound is on the main track. Pass media or item, or put the talk on the timeline first.".into()),
        1 => Ok(heard.remove(0)),
        _ => Err(format!(
            "Several media with sound are on the main track ({}): pass media.",
            heard.join(", ")
        )),
    }
}

pub(super) fn media_in<'a>(project: &'a Project, id: &str) -> Result<&'a Media, String> {
    let found = project.media.iter().find(|media| media.id == id);
    found.map(|media| &**media).ok_or_else(|| {
        let ids: Vec<&str> = project.media.iter().map(|media| &*media.id).collect();
        let ids = match ids.is_empty() {
            true => "(none yet)".to_string(),
            false => ids.join(", "),
        };
        format!("There's no media \"{id}\". project_read lists the media ids: {ids}.")
    })
}

/// The media of a call with sound in it. `to_do` is what a picture can't have: "to cut".
pub(super) fn sound_media<'a>(
    project: &'a Project,
    id: &str,
    to_do: &str,
) -> Result<&'a Media, String> {
    let media = media_in(project, id)?;
    match media.kind {
        MediaKind::Image => Err(format!("{id} is a still image: there's no speech {to_do}.")),
        _ => Ok(media),
    }
}

/// The items that play a media no main clip is heard with.
pub(super) fn elsewhere(desk: &Desk, media: &str) -> Option<Vec<Id>> {
    if desk.media_on_main().iter().any(|heard| heard == media) {
        return None;
    }
    let tracks = desk.project().tracks.iter();
    let others = tracks.filter(|track| track.role != Some(TrackRole::Main));
    let items = others.flat_map(|track| &track.items);
    let plays = items.filter(|item| {
        matches!(item.item_type, ItemType::Clip | ItemType::Audio)
            && item.media.as_deref() == Some(media)
    });
    let items: Vec<Id> = plays.map(|item| item.id.clone()).collect();
    (!items.is_empty()).then_some(items)
}

/// The words of a media, or what the agent is told when there are none. `again` is the end of the
/// sentence for a transcript that isn't there yet.
pub(super) async fn hear(
    call: &super::Call,
    media: &str,
    to_do: &str,
    again: &str,
) -> Result<Box<uncut_core::transcript::Speech>, ToolAnswer> {
    let Some(analyzer) = &call.caller.hosts().analyzer else {
        return Err(ToolAnswer::refused("Nothing here can analyse media."));
    };
    let edit = Edit {
        folder: call.view.folder.clone(),
        revision: call.view.revision,
        project: call.view.project.clone(),
    };
    let heard = analyzer.speech(edit, media.to_string()).await;
    let heard = heard.map_err(|refusal| ToolAnswer::refused(refusal.message))?;
    Err(match heard {
        Heard::Speech(speech) => return Ok(speech),
        Heard::Nothing { has_sound } => {
            let has = match has_sound {
                true => "no speech in its transcript",
                false => "no sound",
            };
            ToolAnswer::refused(format!("{media} has {has}, so there's nothing {to_do}."))
        }
        Heard::NotYet { state, waited } => ToolAnswer::value(&serde_json::json!({
            "media": media,
            "transcript": state,
            "note": format!(
                "There's no transcript yet and it's still being made after {waited} s. {again}"
            ),
        })),
        Heard::Failed(why) => {
            ToolAnswer::refused_with(&serde_json::json!({ "media": media, "transcript": why }))
        }
    })
}
