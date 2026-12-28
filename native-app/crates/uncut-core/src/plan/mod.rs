//! Edits by hand, planned: a project and a gesture in, the ops to send and where things land out.
//! Nothing changes until the ops are applied, so a window draws a drag from the answer it commits.

mod add;
pub mod agent;
mod background;
mod beats;
pub(crate) mod box_keys;
mod brand;
mod clipboard;
mod close_gap;
mod component;
mod delete;
mod desk;
mod detach;
mod device;
pub(crate) mod fields;
mod film;
mod footage;
mod group;
pub(crate) mod insert_text;
mod item_box;
mod items;
mod labels;
mod lanes;
mod line_up;
mod link;
mod look;
mod many;
mod media;
mod nest;
mod overlays;
mod pairs;
mod paste_across;
mod place;
mod place_multi;
mod place_take;
mod preview;
mod put_on_main;
mod reframe;
mod replace;
mod reshape;
mod reshoot;
mod retime_graphics;
mod room;
mod shift;
mod shot_changes;
mod slip;
mod snap;
mod sound;
mod sound_tracks;
mod speed;
mod split;
mod track;
mod tracks;
mod transitions;
mod trim;
mod trim_to_fit;
mod view;
mod zooms;

use uncut_model::{Id, Item, Op, Track};

pub use add::{DefaultLengths, LibrarySound};
pub use background::Added;
pub use beats::{BeatMap, Beats, LEAST_BEAT_PIXELS};
pub use box_keys::{KeyState, key_ease, key_frames, property_name};
pub use brand::BrandLook;
pub use clipboard::{Copied, Pasted};
pub use close_gap::Gap;
pub use component::{NewComponent, NewGraphic};
pub use desk::{Desk, Spot, home_kind};
pub use detach::{DetachTo, Detached};
pub use film::{Film, FilmFill, FilmPart, FilmPlace};
pub use group::{Drag, GroupMove};
pub use insert_text::{
    AddedText, InsertedText, Moves, PluginLooks, TextPreset, TextRequest, text_presets,
};
pub use item_box::{has_place, is_keyed, item_box, keys_field, keys_of, transform_field};
pub use items::ItemSwitch;
pub use labels::item_name;
pub use line_up::{SameSounds, SoundToUse};
pub use link::drift_label;
pub use look::{Look, Sighted, ToSee};
pub use many::{ManyPlan, plan_for_all};
pub use media::{FitMode, Fitted, MediaRemoval, fitting_fade, used_media};
pub use overlays::{Followed, LeftBehind};
pub use pairs::{inserted_clips, is_empty_for_clip_sounds, with_sound_pairs};
pub use paste_across::{Origin, PastedAcross};
pub use place::{
    IMAGE_SECONDS, MediaPart, MediaPlacement, PlaceAt, PlacedItem, item_type_for, only_sound_note,
    place_media, placed_length,
};
pub use place_multi::{
    CameraPlace, LayoutBox, PartKind, PlacedPart, PlacedParts, TakePart, layout_boxes, place_parts,
};
pub use place_take::{Take, TakeKind, place_take};
pub use preview::{Place, Preview};
pub use put_on_main::PutOnMain;
pub use replace::{Replaced, Replacement};
pub use reshape::{
    FORMATS, NewSize, PeopleFootage, SIDES, TextRuler, cuts_sides, keep_people, people_to_find,
    resize_canvas, resize_copy, whole_words,
};
pub use reshoot::{NewTake, Overrun, Reshoot, plan_reshoot};
pub use retime_graphics::{
    RemovedSpan, Retimed, RetimedGraphic, retime_notes, with_graphic_retime,
};
pub use shift::{LayerStep, Move, NewTrackPlace};
pub use shot_changes::ShotStarts;
pub use slip::{Shifted, SlipLimits};
pub use snap::{SNAP_PIXELS, Snap, Snapped, SnappedFrame, blade_frame};
pub use sound::{level_at_height, level_height, volume_at};
pub(crate) use speed::{FASTEST, SLOWEST};
pub use speed::{
    RAMP_PRESETS, Ramp, RampPreset, Retime, SPEED_PRESETS, ramp_part, speed_label, taken_in,
};
pub use split::Split;
pub use track::{Mark, TrackAsk, Tracked, TrackedFrame, has_position_keys, moment_label};
pub use tracks::{TrackSwitch, shown_order, track_codes};
pub use transitions::{
    Cut, CutFit, CutLimits, TRANSITIONS, TransitionInfo, seconds_label, transition_info,
    transition_name,
};
pub use trim::Trim;
pub use view::{SlipWindow, media_second_at};
pub use zooms::{View, Zoom, ZoomEdge, ZoomTimes, zooms_of};

pub(crate) use footage::Footage;
pub(crate) use room::{free_name, is_free};

use crate::arrange::clear_transition;

const GONE: &str = "That item isn't in the project any more.";
const TRACK_GONE: &str = "That track isn't in the project any more.";

/// One edit. Without ops nothing would change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub ops: Vec<Op>,
    /// What the history calls it.
    pub summary: String,
}

/// A plan, or a sentence for the user about why there is none.
pub type Planned<T = Plan> = Result<T, String>;

impl Plan {
    pub(crate) fn new(ops: Vec<Op>, summary: impl Into<String>) -> Self {
        Self {
            ops,
            summary: summary.into(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// The edit with what it does to `item` kept from the items linked to it.
    pub fn alone(mut self, item: &str) -> Self {
        for op in &mut self.ops {
            let (target, solo) = match op {
                Op::MoveItem(op) => (&op.item, &mut op.solo),
                Op::TrimItem(op) => (&op.item, &mut op.solo),
                Op::SlipItem(op) => (&op.item, &mut op.solo),
                Op::SplitItem(op) => (&op.item, &mut op.solo),
                Op::UpdateItem(op) => (&op.item, &mut op.solo),
                _ => continue,
            };
            if target == item {
                *solo = Some(true);
            }
        }
        self
    }
}

fn locked_track(track: &Track) -> String {
    format!("The {} track is locked. Unlock it to edit it.", track.name)
}

/// The ops that take away the transitions into these items, each once.
fn drop_transitions<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<Op> {
    let mut dropped: Vec<&Id> = Vec::new();
    for item in items {
        if item.transition_in.is_some() && !dropped.contains(&&item.id) {
            dropped.push(&item.id);
        }
    }
    dropped.into_iter().map(|id| clear_transition(id)).collect()
}

#[cfg(test)]
mod in_step_tests;
