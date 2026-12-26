//! What an edit on the timeline sends to the project, and where the clips land meanwhile. Plans
//! read the board and never change it: the service layer makes the edit.

mod arrange;
mod boxes;
mod cut;
mod effects;
mod item;
mod keys;
mod mixer;
mod paste;
mod shift;
mod speed;
mod style;
mod trim;
mod value;

use serde_json::Value;
use uncut_core::Timeline;
use uncut_model::{Id, ItemType, MoveItem, Object, Op, SetTransition, TrackKind, UpdateItem};

use super::board::{At, Board, Clip, LaneKind, Place};
use super::patched::patched;

pub use arrange::{add_media, drop_media};
pub use boxes::{
    is_keyed, key_value, keys_of, property_of, reset_box, set_box, set_fit, toggle_key,
};
pub use cut::{blade, close_gap, delete, ripple_delete, split, split_all};
pub use effects::{
    add_effect, bypass_effect, ducks_under, is_active, on_track, remove_effect, set_ducks_under,
    set_effect_choice, set_effect_number, set_look, set_track_number, switch_track_effect, used,
};
pub use item::{for_all, one, set_project, set_prop, set_transition, track};
pub use keys::{add_knot, ease_knot, move_knot, remove_knot};
pub use mixer::{
    Added, DEFAULT_CEILING, Slot, TARGETS, VOLUMES, add_to_track, ceiling_of, move_slot, neighbour,
    remove_slot, set_ceiling, set_master_volume, set_pan, set_slot_numbers, set_target,
    set_track_volume, switch_slot, target_of,
};
pub use paste::{Copied, copy, duplicate, paste};
pub use shift::{Drop, move_clips};
pub use speed::{
    RAMPS, SPEEDS, is_ramped, ramp_of, set_keeps_pitch, set_ramp, set_reverse, set_speed,
};
pub use style::{
    Around, Letters, set_align, set_animation, set_animation_length, set_around, set_letters,
    set_look_of_text, set_style, set_text, set_text_number, switch_around,
};
pub use trim::trim;
pub use value::{
    Fade, Switch, add_track, delete_track, flip, is_on, rename_track, set_fade, set_volume,
    sound_of,
};

/// Either a plan or a sentence for the user.
pub type Planned = Result<Plan, String>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub ops: Vec<Op>,
    pub summary: String,
    pub places: Vec<Place>,
    /// The frame an edge stuck to.
    pub snapped: Option<f64>,
    /// Items that aren't there yet.
    pub ghosts: Vec<Ghost>,
    /// What to select once the edit is made. Empty leaves the selection as it is.
    pub select: Vec<Id>,
}

/// Where an item will be, drawn as an outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    /// Of the lanes as they will be when `is_new`.
    pub lane: usize,
    pub is_new: bool,
    pub start: f64,
    pub duration: f64,
    pub name: String,
}

impl Plan {
    /// The board while the edit is dragged.
    pub fn preview(&self, board: &Board) -> Board {
        self.changed(board).map_or_else(
            || board.with(&self.places),
            |timeline| Board::new(&timeline),
        )
    }

    /// The timeline while a value is dragged. None for clips on their way, which the board shows.
    pub fn changed(&self, board: &Board) -> Option<Timeline> {
        if !self.places.is_empty() || self.ops.is_empty() {
            return None;
        }
        patched(&board.project, &self.ops).map(|project| Timeline::new(&project))
    }
}

pub(super) fn placed(board: &Board, id: &str) -> Result<At, String> {
    let at = board
        .find(id)
        .ok_or("That item isn't in the project any more.")?;
    match board.lock_of(at) {
        Some(problem) => Err(problem),
        None => Ok(at),
    }
}

pub(super) fn place_of(board: &Board, at: At) -> Place {
    let clip = board.at(at);
    Place {
        id: clip.item.id.clone(),
        lane: at.lane,
        start: clip.start,
        duration: clip.duration,
        source_in: clip.source_in,
    }
}

pub(super) fn drop_transition(clip: &Clip) -> Option<Op> {
    clip.item
        .transition_in
        .as_ref()
        .map(|_| SetTransition::new(clip.item.id.clone(), Value::Null).into())
}

pub(super) fn set_gap(id: &str, gap: f64) -> Op {
    let gap = match gap > 0.0 {
        true => Value::from(gap as u64),
        false => Value::Null,
    };
    let set = Object::from_iter([("gap".to_string(), gap)]);
    UpdateItem::new(id.to_string(), set).into()
}

pub(super) fn move_to_start(id: &str, start: f64) -> Op {
    let mut op = MoveItem::new(id.to_string());
    op.start = Some(start);
    op.into()
}

/// The places plus those of linked items, which go along by the same frames. A linked item that
/// is locked stays. One without room refuses the edit, as the service layer does.
pub(super) fn with_followers(board: &Board, mut places: Vec<Place>) -> Result<Vec<Place>, String> {
    let mut followers: Vec<Place> = Vec::new();
    for place in &places {
        let Some(clip) = board.clip(&place.id) else {
            continue;
        };
        let (later, longer) = (place.start - clip.start, place.duration - clip.duration);
        let deeper = place.source_in - clip.source_in;
        if later == 0.0 && longer == 0.0 && deeper == 0.0 {
            continue;
        }
        for mate in board.mates(&place.id) {
            let Some(at) = board.find(mate).filter(|at| board.lock_of(*at).is_none()) else {
                continue;
            };
            let known = places.iter().chain(&followers).any(|it| it.id == mate);
            if !known {
                let mut mate = place_of(board, at);
                mate.start = (mate.start + later).max(0.0);
                mate.duration = (mate.duration + longer).max(1.0);
                mate.source_in = (mate.source_in + deeper).max(0.0);
                followers.push(mate);
            }
        }
    }
    places.extend(followers.iter().cloned());
    match followers
        .iter()
        .find(|place| overlaps(board, &places, place))
    {
        Some(stuck) => Err(no_room(board, stuck)),
        None => Ok(places),
    }
}

fn overlaps(board: &Board, places: &[Place], place: &Place) -> bool {
    if board.lanes[place.lane].is_main() {
        return false;
    }
    let moving: Vec<&str> = places.iter().map(|it| it.id.as_str()).collect();
    let end = place.start + place.duration;
    let same_lane = places
        .iter()
        .filter(|it| it.lane == place.lane && it.id != place.id);
    let hits_moving = same_lane
        .into_iter()
        .any(|it| it.start < end && place.start < it.start + it.duration);
    hits_moving || !board.lanes[place.lane].is_free(place.start, place.duration, &moving)
}

fn no_room(board: &Board, place: &Place) -> String {
    let lane = &board.lanes[place.lane];
    let what = match lane.kind {
        LaneKind::Sound => "sound",
        _ => "clip",
    };
    let name = &lane.track.name;
    format!("The linked {what} on {name} has no room to go along.")
}

pub(super) fn home_kind(item_type: ItemType) -> TrackKind {
    match item_type {
        ItemType::Text | ItemType::Captions => TrackKind::Text,
        ItemType::Audio => TrackKind::Audio,
        _ => TrackKind::Video,
    }
}

/// A new id beside those in use: "clip-7" for "clip".
pub(super) fn free_id(board: &Board, base: &str, taken: &[Id]) -> Id {
    let project = &board.project;
    let in_use = |id: &str| {
        board.find(id).is_some()
            || project.tracks.iter().any(|track| track.id == id)
            || project.media.iter().any(|media| media.id == id)
            || project.sequence(id).is_some()
            || taken.iter().any(|other| other == id)
    };
    let mut ids = (1..).map(|n| format!("{base}-{n}"));
    ids.find(|id| !in_use(id))
        .unwrap_or_else(|| base.to_string())
}

/// "clip" for "clip-7".
pub(super) fn base_of(id: &str) -> &str {
    match id.rsplit_once('-') {
        Some((base, number))
            if !base.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            base
        }
        _ => id,
    }
}

pub(super) fn free_lane_name(board: &Board, base: &str) -> String {
    let in_use = |name: &str| board.lanes.iter().any(|lane| lane.track.name == name);
    if !in_use(base) {
        return base.to_string();
    }
    let mut names = (2..).map(|n| format!("{base} {n}"));
    names
        .find(|name| !in_use(name))
        .unwrap_or_else(|| base.to_string())
}

pub(super) fn count(clips: usize, verb: &str, name: &str) -> String {
    match clips {
        1 => format!("{verb} {name}"),
        _ => format!("{verb} {clips} items"),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;
    use uncut_model::JsonField;

    pub fn sent(plan: &Plan) -> Value {
        Value::from_iter(plan.ops.iter().map(JsonField::to_value))
    }

    pub fn lands(plan: &Plan, id: &str) -> (f64, f64) {
        let place = plan.places.iter().find(|place| place.id == id).unwrap();
        (place.start, place.duration)
    }

    #[test]
    fn ids_count_up_past_those_in_use() {
        let board = super::super::board::tests::sample();
        assert_eq!(free_id(&board, "a", &["a-1".into()]), "a-2");
        assert_eq!(base_of("clip-12"), "clip");
        assert_eq!(base_of("take-two"), "take-two");
        assert_eq!(free_lane_name(&board, "Voice"), "Voice 2");
    }

    #[test]
    fn a_gap_of_nothing_is_taken_away() {
        let plan = Plan {
            ops: vec![set_gap("a", 0.0), set_gap("b", 12.0)],
            ..Plan::default()
        };
        assert_eq!(
            sent(&plan),
            json!([
                { "op": "update_item", "item": "a", "set": { "gap": null } },
                { "op": "update_item", "item": "b", "set": { "gap": 12 } },
            ])
        );
    }
}
