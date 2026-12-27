//! Ducking: the tracks one goes down under, and what still keeps it from doing so.

use gpui::{
    AnyElement, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use uncut_model::{Id, Track};

use super::sounds;
use super::strip::with_track;
use super::waits::{is_heard, sounding};
use crate::analyses::Analyses;
use crate::desk::Models;
use crate::parts::{Switch, words};
use crate::theme;
use crate::timeline::board::{Board, Lane};
use crate::timeline::plan::{self, ducks_under, set_ducks_under};
use crate::values::Keep;

/// A switch for each track that can push this one down while it sounds.
pub fn switches(models: &Models, board: &Board, track: &Track) -> Vec<AnyElement> {
    let under = ducks_under(track);
    let rows = others(board, track).map(|lane| {
        let other = &lane.track;
        let is_in = under.contains(&other.id);
        let mut next = under.clone();
        match is_in {
            true => next.retain(|it| *it != other.id),
            false => next.push(other.id.clone()),
        }
        let (models, id) = (models.clone(), track.id.clone());
        let name = format!("Under {}", other.name);
        let switch = Switch::new(
            SharedString::from(name.clone()),
            name.clone(),
            is_in,
            move |_, window: &mut Window, cx| {
                let planned = |track: &Track| Ok(set_ducks_under(track, next.clone()));
                with_track(&models, &id, Keep::Edit, planned, window, cx);
            },
        );
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.0))
            .child(words(name, theme::SMALL, theme::TEXT_2))
            .child(switch)
            .into_any_element()
    });
    rows.collect()
}

fn others<'a>(board: &'a Board, track: &'a Track) -> impl Iterator<Item = &'a Lane> {
    let lanes = board.lanes.iter().filter(|lane| sounds(lane));
    lanes.filter(|lane| lane.track.id != track.id)
}

/// The track that a track most likely should go down under: one with speech.
pub fn speech_beside(board: &Board, track: &Track, analyses: &Analyses) -> Option<Id> {
    let speaks = |lane: &&Lane| {
        let mut media = sounding(board, &lane.track).into_iter();
        media.any(|(id, _)| {
            let speech = analyses.transcribed().get(&id);
            speech.is_some_and(|speech| !speech.transcript.words.is_empty())
        })
    };
    let is_named_so = |lane: &&Lane| {
        let name = lane.track.name.to_lowercase();
        ["voice", "speech", "talk"]
            .iter()
            .any(|it| name.contains(it))
    };
    let chosen = others(board, track)
        .find(speaks)
        .or_else(|| others(board, track).find(is_named_so))
        .or_else(|| others(board, track).next());
    chosen.map(|lane| lane.track.id.clone())
}

/// Why a ducked track doesn't go down, or not everywhere.
pub fn obstacle(board: &Board, track: &Track, analyses: &Analyses) -> Option<String> {
    let under = ducks_under(track);
    if others(board, track).next().is_none() {
        return Some("There is no other sound to go down under.".into());
    }
    let known = under.iter().filter_map(|id| plan::track(board, id).ok());
    let known: Vec<&Track> = known.collect();
    if known.is_empty() {
        return Some("Choose the track it goes down under.".into());
    }
    let heard = known.into_iter().filter(|other| is_heard(board, other));
    let heard: Vec<&Track> = heard.collect();
    if heard.is_empty() {
        return Some("The track it goes down under is muted, so nothing changes.".into());
    }
    let mut media = heard.iter().flat_map(|other| sounding(board, other));
    let (_, name) = media.find(|(id, _)| analyses.level(id).is_none())?;
    Some(format!(
        "It waits until the loudness of {name} has been measured."
    ))
}
