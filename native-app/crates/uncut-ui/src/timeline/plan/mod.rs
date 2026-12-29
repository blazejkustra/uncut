//! What an edit sends to the project, and where the clips land meanwhile. Edits of the timeline are
//! planned by the core on the board's desk, and the lanes draw a drag from the same answer. The
//! values of the Inspector and the Mixer are planned here. Nothing changes the board: the service
//! layer makes the edit.

mod aligning;
mod arrange;
mod boxes;
mod canvas;
mod captions;
mod crop;
mod cut;
mod detach;
mod effects;
mod elements;
mod item;
mod keys;
mod link;
mod marks;
mod mixer;
mod moves;
mod parts;
mod paste;
mod placing;
mod rearrange;
mod screen;
mod shift;
mod slide;
mod sounds;
mod speed;
mod style;
mod trim;
mod value;
mod zoom;

use std::collections::HashMap;

use gpui::SharedString;
use uncut_core::Timeline;
use uncut_core::plan as core;
use uncut_model::{Id, Op, Project};

use super::board::{At, Board, Place, name_of};

pub use aligning::{Side, align_in_picture};
pub use arrange::{
    add_media, drop_media, is_generated, media_lane, place_of_added, start_of_files,
};
pub use boxes::{
    key_value, property_of, reset_box, set_box, set_fit, set_zooms_inside, toggle_key, zooms_inside,
};
pub use canvas::{Keeps, resize_canvas, resize_copy};
pub use captions::{
    edit_captions, highlight_captions, remove_translation, set_caption_lines, show_captions,
    style_captions, translate_card,
};
pub use crop::{crop_now, crops_the_inside, set_crop, uncropped};
pub use cut::{Reach, blade, close_gap, delete, ripple_delete, split, split_all};
pub use detach::{detach_audio, has_own_sound};
pub use effects::{
    OwnLook, ShaderSetting, add_effect, bypass_effect, ducks_under, is_active, on_track,
    remove_effect, set_ducks_under, set_effect_choice, set_effect_number, set_look, set_own_look,
    set_shader, set_shader_value, set_track_number, switch_ducking, switch_track_effect, used,
};
pub use elements::{New, Spot, add_new, drop_new};
pub use item::{
    entries_of, for_all, one, rename_project, set_entries, set_entry, set_item, set_project,
    set_prop, set_transition, track, transition_of,
};
pub use keys::{add_knot, ease_knot, move_knot, remove_knot};
pub use link::{link, move_into_sync, unlink, use_sound_of};
pub use marks::{
    add_marker, add_scene, markers, move_marker, remove_marker, remove_scene, rename_marker,
    rename_scene, scenes,
};
pub use mixer::{
    Added, DEFAULT_CEILING, Slot, TARGETS, VOLUMES, add_to_track, ceiling_of, move_slot, neighbour,
    remove_slot, set_ceiling, set_master_volume, set_pan, set_slot_numbers, set_target,
    set_track_volume, switch_slot, target_of,
};
pub use moves::{move_option, set_move_option};
pub use parts::{change_element, moved_span, reset_element};
pub use paste::{duplicate, nothing_to_copy, paste, paste_from};
pub use placing::{Placement, put};
pub use rearrange::{
    add_track_beside, fit_to_video, group, lock_around_stretch, lock_the_rest, mark_stretch,
    move_layer, nest, put_on_main, remove_media, rename_item, rename_media, replace_marked,
    replace_media, reset_position, switch_item, ungroup, unmark_stretch, unnest,
};
pub use screen::{align_screen, set_device, set_screen};
pub use shift::{Drop, move_clips};
pub use slide::{roll, slip, slip_by_drag};
pub use sounds::{add_sound, drop_sound};
pub use speed::{SPEEDS, is_ramped, set_keeps_pitch, set_ramp, set_reverse, set_speed};
pub use style::{
    Around, Letters, set_align, set_animation, set_animation_length, set_around, set_letters,
    set_look_of_text, set_style, set_text, set_text_number, show_text, switch_around,
};
pub use trim::{Along, set_length, trim, trim_to_fit};
pub use uncut_core::plan::{
    Copied, FORMATS, Origin, SIDES, Snap, TrackSwitch as Switch, ZoomEdge, has_place, is_keyed,
    keys_of,
};
pub use value::{Fade, delete_track, flip, rename_track, set_fade, set_volume, sound_of};
pub use zoom::{clip_to_zoom, unzoomed, zoom_to};

/// How near an edge must come to stick, in frames.
pub fn pull(points_per_frame: f64) -> f64 {
    core::SNAP_PIXELS / points_per_frame
}

/// Either a plan or a sentence for the user.
pub type Planned = Result<Plan, String>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub ops: Vec<Op>,
    pub summary: String,
    /// Where the clips on the lanes go.
    pub places: Vec<Place>,
    /// The frame an edge stuck to.
    pub snapped: Option<f64>,
    /// Items that aren't on their lane yet.
    pub ghosts: Vec<Ghost>,
    /// What to select once the edit is made. Empty leaves the selection as it is.
    pub select: Vec<Id>,
    /// Footage of the main track plays elsewhere after it, and what lies over it can follow.
    pub moves_footage: bool,
    /// What else it does, said once it is sent.
    pub note: Option<SharedString>,
    /// Items that stay over clips that it deletes. The message offers to delete them too.
    pub stranded: Vec<Id>,
    /// It gives the film another shape, and whoever is in the shots is to stay in the picture.
    pub keeps_people: bool,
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

impl From<core::Plan> for Plan {
    fn from(plan: core::Plan) -> Self {
        Self {
            ops: plan.ops,
            summary: plan.summary,
            ..Self::default()
        }
    }
}

impl Plan {
    /// A plan of the core with where its items land. An edit that the project can't take is refused.
    fn landing(board: &Board, plan: core::Plan) -> Planned {
        let preview = board.desk().preview(&plan.ops)?;
        let source_ins = first_frames(&preview.project);
        let mut landing = Self::from(plan);
        for place in &preview.places {
            let kept = board.lanes.iter().position(|lane| lane.id() == place.track);
            match kept.filter(|_| !place.is_new) {
                Some(lane) => landing.places.push(Place {
                    id: place.item.clone(),
                    lane,
                    start: place.start,
                    duration: place.duration,
                    source_in: source_ins.get(place.item.as_str()).copied().unwrap_or(0.0),
                }),
                None => landing.ghosts.extend(ghost(&preview.project, place, kept)),
            }
        }
        Ok(landing)
    }

    fn moving_footage(self, board: &Board, id: &str) -> Self {
        let is_main = board.desk().find(id).is_some_and(|spot| spot.is_main());
        Self {
            moves_footage: is_main,
            ..self
        }
    }

    /// The clips of the main track may play elsewhere after it.
    fn moving_the_rest(self) -> Self {
        Self {
            moves_footage: true,
            ..self
        }
    }

    fn noting(self, note: Option<String>) -> Self {
        let notes = self.note.iter().map(SharedString::to_string).chain(note);
        let notes: Vec<_> = notes.collect();
        Self {
            note: (!notes.is_empty()).then(|| notes.join(" ").into()),
            ..self
        }
    }

    /// The plan with what lies over the main track following its footage.
    pub fn with_overlays(&self, board: &Board) -> Self {
        let plan = core::Plan {
            ops: self.ops.clone(),
            summary: self.summary.clone(),
        };
        let core::Followed { plan, left } = board.desk().following(plan);
        let moved = match self.places.is_empty() {
            true => Ok(Self::from(plan)),
            false => Self::landing(board, plan),
        };
        moved.map_or_else(
            |_| self.clone(),
            |moved| {
                Self {
                    snapped: self.snapped,
                    select: self.select.clone(),
                    note: self.note.clone(),
                    stranded: [&*self.stranded, &*left.over_deleted].concat(),
                    ..moved
                }
                .noting(left.sentence())
            },
        )
    }

    /// Refused when it would move something off a locked item that it's linked to.
    pub fn with_locked_mates(self, board: &Board) -> Planned {
        board.desk().check_locked_mates(&self.ops)?;
        Ok(self)
    }

    fn stuck_to(self, frame: Option<f64>) -> Self {
        Self {
            snapped: frame,
            ..self
        }
    }

    fn selecting(self, select: Vec<Id>) -> Self {
        Self { select, ..self }
    }

    /// The board while the edit is dragged.
    pub fn preview(&self, board: &Board) -> Board {
        self.changed(board).map_or_else(
            || board.with(&self.places),
            |timeline| Board::new(&timeline),
        )
    }

    /// The timeline while a value is dragged. None for clips on their way, which the lanes show.
    pub fn changed(&self, board: &Board) -> Option<Timeline> {
        let is_on_its_way = !self.places.is_empty() || !self.ghosts.is_empty();
        (!is_on_its_way).then(|| self.made(board))?
    }

    /// The timeline with the edit made. None when nothing changes or it can't be made.
    pub fn made(&self, board: &Board) -> Option<Timeline> {
        let ops = Some(&self.ops).filter(|ops| !ops.is_empty())?;
        let project = board.desk().draft(ops).ok()?;
        Some(Timeline::new(&project))
    }
}

fn first_frames(project: &Project) -> HashMap<&str, f64> {
    let items = project.tracks.iter().flat_map(|track| &track.items);
    let frames = items.filter_map(|item| Some((item.id.as_str(), item.in_frame?)));
    frames.collect()
}

fn ghost(project: &Project, place: &core::Place, kept: Option<usize>) -> Option<Ghost> {
    let mut tracks = project.tracks.iter().enumerate();
    let (lane, track) = tracks.find(|(_, track)| track.id == place.track)?;
    let item = track.items.iter().find(|item| item.id == place.item)?;
    let media = item.media.as_deref();
    let media = media.and_then(|id| project.media.iter().find(|media| media.id == id));
    Some(Ghost {
        lane: kept.unwrap_or(lane),
        is_new: kept.is_none(),
        start: place.start,
        duration: place.duration,
        name: name_of(item, media.map(|media| &**media)).to_string(),
    })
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

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::Value;
    use uncut_model::JsonField;

    pub fn sent(plan: &Plan) -> Value {
        Value::from_iter(plan.ops.iter().map(JsonField::to_value))
    }

    pub fn lands(plan: &Plan, id: &str) -> (f64, f64) {
        let place = plan.places.iter().find(|place| place.id == id).unwrap();
        (place.start, place.duration)
    }
}
