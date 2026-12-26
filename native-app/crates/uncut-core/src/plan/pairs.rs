use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::{Id, Item, ItemType, Op, Project, Track};

use super::desk::{Desk, Spot};
use super::detach::DetachTo;
use super::lanes::free_audio_track;
use crate::arrange::{taken_ids, with_links};
use crate::edit::apply_unchecked;

const DUCK: &str = "audio.duck";

/// The track for a clip's sound, and what adds it.
struct SoundTrack {
    id: Id,
    ops: Vec<Op>,
}

/// The ops, and after them those that give each clip in `placed` a linked sound of its own. A clip
/// that is silent, muted, ramped, reversed or locked stays as it is, and so do ops that can't apply.
pub fn with_sound_pairs(project: &Arc<Project>, mut ops: Vec<Op>, placed: &[Id]) -> Vec<Op> {
    let after = || {
        let linked = with_links(project, &ops).ok()?;
        apply_unchecked(project, &linked).ok()
    };
    let Some(mut now) = (!placed.is_empty()).then(after).flatten() else {
        return ops;
    };
    let mut taken = taken_ids(&now);
    for clip in placed {
        let desk = Desk::new(Arc::clone(&now));
        let Some((pair, after)) = desk.sound_pair(clip, &mut taken) else {
            continue;
        };
        ops.extend(pair);
        now = after;
    }
    ops
}

impl Desk {
    fn sound_pair(&self, clip: &str, taken: &mut HashSet<Id>) -> Option<(Vec<Op>, Arc<Project>)> {
        let track = self.track_for_clip_sound(clip, taken);
        let with_track = apply_unchecked(self.project(), &track.ops).ok()?;
        let to = DetachTo {
            track: Some(&track.id),
            id: None,
        };
        let detached = Self::new(with_track).detach_audio(clip, taken, to).ok()?;
        let mut ops = track.ops;
        ops.extend(detached.plan.ops);
        let after = apply_unchecked(self.project(), &ops).ok()?;
        Some((ops, after))
    }

    fn track_for_clip_sound(&self, clip: &str, taken: &mut HashSet<Id>) -> SoundTrack {
        let free = self.find(clip).and_then(|spot| self.free_for_clip(&spot));
        if let Some(track) = free {
            return SoundTrack {
                id: track.id.clone(),
                ops: Vec::new(),
            };
        }
        let new = self.new_sound_track(taken);
        SoundTrack {
            ops: vec![new.last()],
            id: new.id,
        }
    }

    /// A free track that holds sounds of clips, else an empty one for them.
    fn free_for_clip(&self, spot: &Spot) -> Option<&Arc<Track>> {
        let tracks = &self.project().tracks;
        let free = |accepts: &dyn Fn(&Track) -> bool| {
            free_audio_track(tracks, spot.start, spot.item.duration, accepts)
        };
        free(&|track| self.holds_clip_sounds(track)).or_else(|| free(&is_empty_for_clip_sounds))
    }

    /// Whether a track is for the sounds of clips: it holds only those, or some of them and doesn't
    /// duck as a music bed does.
    pub fn holds_clip_sounds(&self, track: &Track) -> bool {
        let items = track.items.iter();
        let owned = items
            .filter(|item| self.sound_owner(item).is_some())
            .count();
        owned > 0 && (owned == track.items.len() || !ducks(track))
    }

    /// The clip whose own sound an audio item is.
    pub fn sound_owner(&self, item: &Item) -> Option<Spot<'_>> {
        let is_owner =
            |mate: &Spot| mate.item.item_type == ItemType::Clip && mate.item.media == item.media;
        let mut mates = self.mates(&item.id);
        mates.find(|mate| item.item_type == ItemType::Audio && is_owner(mate))
    }
}

/// Whether an empty track can take the sound of a clip: one that Uncut named, without ducking.
pub fn is_empty_for_clip_sounds(track: &Track) -> bool {
    track.items.is_empty() && is_own_name(&track.name) && !ducks(track)
}

/// Whether Uncut gives audio tracks this name: "Audio", "Audio 2" and so on.
fn is_own_name(name: &str) -> bool {
    let Some(number) = name.strip_prefix("Audio") else {
        return false;
    };
    let digits = number.strip_prefix(' ');
    let is_number = |digits: &str| {
        !digits.is_empty()
            && !digits.starts_with('0')
            && digits.bytes().all(|digit| digit.is_ascii_digit())
    };
    number.is_empty() || digits.is_some_and(is_number)
}

fn ducks(track: &Track) -> bool {
    let effects = track
        .mixer
        .as_ref()
        .and_then(|mixer| mixer.effects.as_ref());
    let mut effects = effects.into_iter().flatten();
    effects.any(|entry| entry.module == DUCK)
}

/// The clips that ops insert.
pub fn inserted_clips(ops: &[Op]) -> Vec<Id> {
    let clip_of = |op: &Op| {
        let Op::InsertItem(op) = op else {
            return None;
        };
        let is_clip = op.item.get("type")?.as_str()? == "clip";
        let id = op.item.get("id")?.as_str()?;
        is_clip.then(|| id.to_owned())
    };
    ops.iter().filter_map(clip_of).collect()
}
