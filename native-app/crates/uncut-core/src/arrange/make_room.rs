//! A clip at another speed gives its track another rhythm, and a linked sound that follows can land
//! on one that stays. That one goes to another track, so that the speed never has to be refused.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::timeline::{resolve_starts, timeline_problems};
use uncut_model::{AddTrack, Item, ItemType, JsonField, Object, Op, Project, Track, TrackKind};

use super::follow::named_item;
use super::gaps::clear_transition;
use super::round::Taken;
use crate::edit::{EditError, apply_unchecked};
use crate::links::Links;
use crate::plan::fields::move_to;
use crate::plan::{free_name, is_free};

const SPEED_FIELDS: [&str; 3] = ["speed", "speedKeys", "reverse"];

pub fn changes_speed(ops: &[Op]) -> bool {
    ops.iter().any(|op| match op {
        Op::UpdateItem(op) => SPEED_FIELDS.iter().any(|field| op.set.contains_key(*field)),
        _ => false,
    })
}

/// The ops that move what is in the way after `ops`, the edit as sent, and what followed from it.
pub fn make_room(after: Arc<Project>, ops: &[Op], taken: &mut Taken) -> Result<Vec<Op>, EditError> {
    let named: HashSet<_> = ops.iter().filter_map(named_item).collect();
    let mut added = lost_transitions(&after, &named);
    let mut now = apply_unchecked(&after, &added)?;
    while let Some((lane, item)) = in_the_way(&now, &named) {
        let moved = move_away(&now, lane, &item, taken);
        now = apply_unchecked(&now, &moved)?;
        added.extend(moved);
    }
    Ok(added)
}

/// Transitions that don't fit any more on a main clip that followed a sound. One that the edit names
/// itself is its own matter.
fn lost_transitions(after: &Project, named: &HashSet<&str>) -> Vec<Op> {
    let Some(main) = after.main_track() else {
        return Vec::new();
    };
    let is_on_main = |id: &&str| main.items.iter().any(|item| item.id == **id);
    if named.iter().any(is_on_main) {
        return Vec::new();
    }
    let problems = timeline_problems(after).into_iter();
    let lost = problems.filter(|problem| problem.code.starts_with("transition-"));
    let mut lost: Vec<_> = lost
        .filter_map(|problem| Some(problem.path.rsplit_once('/')?.1.to_owned()))
        .collect();
    lost.dedup();
    lost.iter().map(|id| clear_transition(id)).collect()
}

/// The first item that has to leave its track, and the place of the track.
fn in_the_way(now: &Project, named: &HashSet<&str>) -> Option<(usize, Arc<Item>)> {
    let links = Links::new(&now.tracks);
    let is_led = |item: &Item| {
        let mut mates = links.mates(&item.id);
        named.contains(item.id.as_str()) || mates.any(|mate| named.contains(mate.item.id.as_str()))
    };
    let hold = |item: &Item| match () {
        () if item.locked == Some(true) => 3,
        () if is_led(item) => 2,
        () if links.member_id(&item.id).is_some() => 1,
        () => 0,
    };
    let tracks = now.tracks.iter().enumerate();
    let mut tracks = tracks.filter(|(_, track)| !track.is_main() && track.locked != Some(true));
    tracks.find_map(|(lane, track)| {
        let (first, second) = overlapping(now, track)?;
        let is_own_picture =
            |item: &Item| track.kind != TrackKind::Audio && named.contains(item.id.as_str());
        let leaves = if hold(first) < hold(second) {
            first
        } else {
            second
        };
        let stays = hold(leaves) == 3
            || leaves.item_type == ItemType::Captions
            || is_own_picture(first)
            || is_own_picture(second);
        (!stays).then(|| (lane, Arc::clone(leaves)))
    })
}

fn overlapping<'a>(now: &Project, track: &'a Track) -> Option<(&'a Arc<Item>, &'a Arc<Item>)> {
    let starts = resolve_starts(&now.tracks);
    let start = |item: &Item| starts[item.id.as_str()];
    let mut items: Vec<_> = track.items.iter().collect();
    items.sort_by(|one, other| start(one).total_cmp(&start(other)));
    let mut pairs = items.windows(2);
    let pair = pairs.find(|pair| start(pair[1]) < start(pair[0]) + pair[0].duration)?;
    Some((pair[0], pair[1]))
}

/// A sound goes to a free track that sounds the same, else to a new one. A picture keeps its layer:
/// it gets a track right over its own.
fn move_away(now: &Project, lane: usize, item: &Item, taken: &mut Taken) -> Vec<Op> {
    let own = &now.tracks[lane];
    let start = item.start.unwrap_or(0.0);
    let is_sound = own.kind == TrackKind::Audio;
    let sounds_alike = |track: &&Arc<Track>| {
        track.kind == own.kind
            && track.id != own.id
            && !track.is_main()
            && track.locked != Some(true)
            && track.hidden == own.hidden
            && track.mixer == own.mixer
            && is_free(track, start, item.duration)
    };
    if let Some(track) = now.tracks.iter().find(sounds_alike).filter(|_| is_sound) {
        return vec![move_to(&item.id, Some(&track.id), start)];
    }
    let new = new_track_like(now, own, taken);
    let add = AddTrack {
        index: Some((lane + usize::from(is_sound)) as f64),
        ..AddTrack::new(new.fields)
    };
    vec![add.into(), move_to(&item.id, Some(&new.id), start)]
}

struct New {
    id: String,
    fields: Object,
}

fn new_track_like(now: &Project, own: &Track, taken: &mut Taken) -> New {
    let id = taken.new_item(super::without_number(&own.id));
    let digits = |letter: char| letter.is_ascii_digit();
    let base = own.name.trim_end_matches(digits).trim_end();
    let base = if base.is_empty() { &own.name } else { base };
    let names = now.tracks.iter().map(|track| track.name.as_str());
    let mut fields = Object::new();
    fields.insert("id".to_owned(), id.as_str().into());
    fields.insert("kind".to_owned(), own.kind.to_value());
    fields.insert("name".to_owned(), free_name(names, base).into());
    if let Some(hidden) = own.hidden {
        fields.insert("hidden".to_owned(), hidden.into());
    }
    if let Some(mixer) = &own.mixer {
        fields.insert("mixer".to_owned(), mixer.to_value());
    }
    New { id, fields }
}
