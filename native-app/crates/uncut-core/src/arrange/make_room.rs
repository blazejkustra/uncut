//! A linked sound that follows an edit can land on another one. One of them goes to another track
//! then, so that the edit never has to be refused.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;
use uncut_model::timeline::{resolve_starts, timeline_problems};
use uncut_model::{
    AddTrack, Item, ItemType, JsonField, ModuleUse, Object, Op, Project, Track, TrackKind,
};

use super::follow::named_item;
use super::gaps::clear_transition;
use super::round::Taken;
use crate::edit::{EditError, apply_unchecked};
use crate::links::Links;
use crate::plan::fields::{Fields, move_to};
use crate::plan::{free_name, is_free};

const DUCK: &str = "audio.duck";
const SPEED_FIELDS: [&str; 3] = ["speed", "speedKeys", "reverse"];

pub fn changes_speed(ops: &[Op]) -> bool {
    ops.iter().any(|op| match op {
        Op::UpdateItem(op) => SPEED_FIELDS.iter().any(|field| op.set.contains_key(*field)),
        _ => false,
    })
}

/// The ops that move what is in the way after `ops`, the edit as sent, and `followed`, those of its
/// linked items. Items that the edit itself lays over each other stay so, unless it changes a speed.
pub fn make_room(
    after: Arc<Project>,
    ops: &[Op],
    followed: &[Op],
    taken: &mut Taken,
) -> Result<Vec<Op>, EditError> {
    let edit = Edit {
        named: ops.iter().filter_map(named_item).collect(),
        followed: followed.iter().filter_map(followed_item).collect(),
        changes_speed: changes_speed(ops),
    };
    let mut added = Vec::new();
    if edit.changes_speed {
        added.extend(lost_transitions(&after, &edit.named));
    }
    let mut now = apply_unchecked(&after, &added)?;
    while let Some((lane, item)) = in_the_way(&now, &edit) {
        let moved = move_away(&now, lane, &item, taken);
        now = apply_unchecked(&now, &moved)?;
        added.extend(moved);
    }
    Ok(added)
}

struct Edit<'a> {
    named: HashSet<&'a str>,
    followed: HashSet<&'a str>,
    changes_speed: bool,
}

impl Edit<'_> {
    fn makes_room_for(&self, one: &Item, other: &Item) -> bool {
        let follows = |item: &Item| self.followed.contains(item.id.as_str());
        self.changes_speed || follows(one) || follows(other)
    }
}

/// The item that an op moves or brings.
fn followed_item(op: &Op) -> Option<&str> {
    match op {
        Op::SplitItem(op) => Some(&op.new_id),
        op => named_item(op),
    }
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
fn in_the_way(now: &Project, edit: &Edit) -> Option<(usize, Arc<Item>)> {
    let links = Links::new(&now.tracks);
    let named = &edit.named;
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
        let (first, second) = overlapping(now, track, edit)?;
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

fn overlapping<'a>(
    now: &Project,
    track: &'a Track,
    edit: &Edit,
) -> Option<(&'a Arc<Item>, &'a Arc<Item>)> {
    let starts = resolve_starts(&now.tracks);
    let start = |item: &Item| starts[item.id.as_str()];
    let mut items: Vec<_> = track.items.iter().collect();
    items.sort_by(|one, other| start(one).total_cmp(&start(other)));
    let mut pairs = items.windows(2);
    let pair = pairs.find(|pair| {
        start(pair[1]) < start(pair[0]) + pair[0].duration && edit.makes_room_for(pair[0], pair[1])
    })?;
    Some((pair[0], pair[1]))
}

/// A sound goes to a free track that sounds the same, else to a new one. A picture keeps its layer:
/// it gets a track right over its own.
pub fn move_away(now: &Project, lane: usize, item: &Item, taken: &mut Taken) -> Vec<Op> {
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
            && ducks_the_same(now, track, own)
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
    let mut ops = vec![add.into(), move_to(&item.id, Some(&new.id), start)];
    ops.extend(ducked_by_new(now, &own.id, &new.id));
    ops
}

fn ducks_the_same(now: &Project, one: &Track, other: &Track) -> bool {
    let mut lists = now.tracks.iter().flat_map(|track| duck_lists(track));
    lists.all(|under| lists_track(under, &one.id) == lists_track(under, &other.id))
}

/// What goes down under a track does so under the new one too.
fn ducked_by_new(now: &Project, own: &str, new: &str) -> Vec<Op> {
    let ducked = now.tracks.iter().filter_map(|track| {
        let mut mixer = track.mixer.clone()?;
        let mut is_ducked = false;
        for entry in mixer.effects.iter_mut().flatten() {
            let under = duck_list_mut(entry).filter(|under| lists_track(under, own));
            if let Some(under) = under {
                under.push(new.into());
                is_ducked = true;
            }
        }
        let set = Fields::new().value("mixer", mixer.to_value());
        is_ducked.then(|| set.update_track(&track.id))
    });
    ducked.collect()
}

fn duck_lists(track: &Track) -> impl Iterator<Item = &Vec<Value>> {
    let effects = track
        .mixer
        .iter()
        .flat_map(|mixer| &mixer.effects)
        .flatten();
    let ducking = effects.filter(|entry| entry.module == DUCK);
    ducking.filter_map(|entry| entry.params.as_ref()?.get("under")?.as_array())
}

fn duck_list_mut(entry: &mut ModuleUse) -> Option<&mut Vec<Value>> {
    let params = entry.params.as_mut().filter(|_| entry.module == DUCK)?;
    params.get_mut("under")?.as_array_mut()
}

fn lists_track(under: &[Value], id: &str) -> bool {
    under.iter().any(|listed| listed == id)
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
