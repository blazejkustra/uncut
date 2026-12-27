//! Reads what an agent passed. What it got wrong is told in a sentence.

use serde_json::Value;
use uncut_compat::json::to_text;
use uncut_core::plan::Desk;
use uncut_model::{ItemType, Media, Project, TrackKind};

use super::beats::Played;
use super::words::Reading;
use super::{Asked, Range};
use crate::analyzer::Analyzer;

const MOST_SNAPS: usize = 60;

/// A sentence for the agent.
pub(super) type Problem = String;

/// An argument, null too.
pub(super) fn given<'a>(asked: &'a Asked, name: &str) -> Option<&'a Value> {
    asked.arguments.get(name)
}

fn whole(value: &Value) -> Option<f64> {
    value.as_f64().filter(|number| number.fract() == 0.0)
}

pub(super) fn media_ids(project: &Project) -> String {
    let ids: Vec<_> = project
        .media
        .iter()
        .map(|media| media.id.as_str())
        .collect();
    match ids.is_empty() {
        true => "(none yet)".to_owned(),
        false => ids.join(", "),
    }
}

pub(super) fn media<'a>(asked: &'a Asked, id: &str) -> Result<&'a Media, Problem> {
    let project = &asked.project;
    let media = project.media.iter().find(|media| media.id == id);
    media.map(AsRef::as_ref).ok_or_else(|| {
        let ids = media_ids(project);
        format!("There's no media \"{id}\". project_read lists the media ids: {ids}.")
    })
}

pub(super) fn analyzers(asked: &Asked) -> Result<Vec<Analyzer>, Problem> {
    let Some(names) = given(asked, "analyzers") else {
        return Analyzer::asked(None::<[&str; 0]>);
    };
    let names = names.as_array().map(Vec::as_slice).unwrap_or_default();
    let texts: Option<Vec<_>> = names.iter().map(Value::as_str).collect();
    Analyzer::asked(Some(texts.unwrap_or_default()))
}

fn range_of(value: &Value) -> Option<Range> {
    Some(Range {
        start: whole(&value["start"])?,
        end: whole(&value["end"])?,
    })
}

/// A range of a media, with what the agent wrote.
pub(super) fn whole_range(asked: &Asked) -> Result<Option<(Range, Value)>, Problem> {
    let Some(value) = given(asked, "range") else {
        return Ok(None);
    };
    let range = range_of(value).filter(|range| range.start >= 0.0 && range.end > range.start);
    let range = range.ok_or(
        "range must be { start, end } in whole project frames of the media, start from 0 and before end.",
    )?;
    Ok(Some((range, value.clone())))
}

pub(super) fn timeline_range(asked: &Asked) -> Result<Option<Range>, Problem> {
    let problem = "range is { start, end } in timeline frames.";
    let range = given(asked, "range").map(|value| range_of(value).ok_or(problem));
    Ok(range.transpose()?)
}

pub(super) fn snap(asked: &Asked) -> Vec<f64> {
    let frames = given(asked, "snap").and_then(Value::as_array);
    let frames = frames.into_iter().flatten().filter_map(whole);
    let frames = frames.filter(|frame| *frame >= 0.0);
    frames.take(MOST_SNAPS).collect()
}

/// The sound whose beats are asked for: the one with this id, or the longest.
pub(super) fn music(asked: &Asked) -> Result<(Played, &Media), Problem> {
    let desk = Desk::new(asked.project.clone());
    let sounds = desk.spots().filter(|spot| {
        spot.track.kind == TrackKind::Audio
            && spot.item.item_type == ItemType::Audio
            && spot.item.media.is_some()
    });
    let mut sounds: Vec<_> = sounds.collect();
    let id = given(asked, "item").and_then(Value::as_str);
    let found = match id {
        Some(id) => sounds.iter().find(|spot| spot.item.id == id),
        None => {
            sounds.sort_by(|a, b| b.item.duration.total_cmp(&a.item.duration));
            sounds.first()
        }
    };
    let spot = found.ok_or_else(|| match id {
        Some(id) => format!("There's no audio item \"{id}\" on an audio track."),
        None => "There's no music on the timeline yet: add it (library_add or media_import, then timeline_edit) first.".to_owned(),
    })?;
    let item = spot.item;
    let mut media = asked.project.media.iter();
    let media = media.find(|media| Some(&media.id) == item.media.as_ref());
    let media = media.ok_or_else(|| format!("The media of {} is missing.", item.id))?;
    let played = Played {
        item: item.id.clone(),
        start: spot.start,
        first: item.in_frame.unwrap_or(0.0),
        duration: item.duration,
        speed: item.speed.unwrap_or(1.0),
    };
    Ok((played, media))
}

/// The media whose words are asked for, with the item when the agent named one.
pub(super) fn spoken(asked: &Asked) -> Result<(&Media, Option<Value>), Problem> {
    let named = given(asked, "media");
    let item = given(asked, "item");
    let id = match item {
        Some(item) => {
            let speech = speech_of(asked, item)?;
            if let Some(named) = named.filter(|named| *named != &speech) {
                let (item, named) = (to_text(item), to_text(named));
                return Err(format!(
                    "{item}'s speech is {speech}, not {named}: pass one of them."
                ));
            }
            speech
        }
        None => {
            let id = named.and_then(Value::as_str);
            let problem =
                "Pass media (a media id from project_read) or item (an item id on any track).";
            id.ok_or(problem)?.to_owned()
        }
    };
    Ok((media(asked, &id)?, item.cloned()))
}

fn speech_of(asked: &Asked, item: &Value) -> Result<String, Problem> {
    let id = item
        .as_str()
        .ok_or("item must be an item id from project_read.")?;
    let desk = Desk::new(asked.project.clone());
    let spot = desk.find(id).ok_or_else(|| {
        format!("There's no item \"{id}\". project_read lists the items on each track.")
    })?;
    let speech = desk.speech_item(spot.item);
    let media = speech.and_then(|speech| speech.media.clone());
    let media = media.filter(|media| !media.is_empty());
    media.ok_or_else(|| {
        format!("{id} has no sound (and no linked or grouped sound), so there's no speech to read.")
    })
}

pub(super) fn reading(asked: &Asked) -> Result<Reading, Problem> {
    let range = whole_range(asked)?;
    let is_word_by_word = match given(asked, "format") {
        None => false,
        Some(format) if format == "text" => false,
        Some(format) if format == "words" => true,
        Some(_) => {
            let problem = "format must be \"text\" (lines, the default) or \"words\" (each word with its frames).";
            return Err(problem.to_owned());
        }
    };
    let from = given(asked, "from").map(|from| {
        let from = whole(from).filter(|from| *from >= 0.0);
        from.ok_or("from must be a word index (a whole number from 0), as next.from gave it.")
    });
    Ok(Reading {
        range,
        from: from.transpose()?.unwrap_or(0.0) as usize,
        is_word_by_word,
    })
}

pub(super) fn language(asked: &Asked) -> Result<Option<String>, Problem> {
    let Some(language) = given(asked, "language") else {
        return Ok(None);
    };
    let is_code = |text: &&str| {
        *text == crate::transcript::ANY_LANGUAGE
            || (2..=3).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_lowercase())
    };
    let known = language.as_str().filter(is_code);
    let problem =
        "language must be a language code like \"en\" or \"pl\", or \"auto\" (detect it).";
    Ok(Some(known.ok_or(problem)?.to_owned()))
}

/// Whether a transcript with the times of an older Uncut is made anew.
pub(super) fn again(asked: &Asked) -> Result<bool, Problem> {
    match given(asked, "again") {
        None => Ok(false),
        Some(again) => again
            .as_bool()
            .ok_or_else(|| "again must be true or false.".to_owned()),
    }
}
