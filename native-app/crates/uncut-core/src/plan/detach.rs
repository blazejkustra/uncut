use std::collections::HashSet;

use uncut_model::{Frame, Id, Item, ItemType, JsonField, Op, Track, TrackKind};

use super::desk::{Desk, Spot};
use super::fields::{Fields, NewTrack};
use super::lanes::free_audio_track;
use super::room::{free_name, is_free, track_id_base, track_name};
use super::{GONE, Plan, Planned};
use crate::arrange::{link_set, unique_id};
use crate::links::link_names;
use crate::sound::sound_media;
use crate::source::known_length;

/// A clip's sound on a track of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Detached {
    pub plan: Plan,
    /// The new sound.
    pub item: Id,
    pub track: Id,
}

/// What an agent may choose about a detached sound.
#[derive(Clone, Copy, Debug, Default)]
pub struct DetachTo<'a> {
    pub id: Option<&'a str>,
    pub track: Option<&'a str>,
}

impl Desk {
    /// A clip's sound becomes a linked item of its own, with the clip's volume, fades and volume
    /// keys, and the clip is muted. It goes on the first audio track with room, else on a new one.
    /// `taken`: every id in use, which gets the new ones.
    pub fn detach_audio(
        &self,
        clip: &str,
        taken: &mut HashSet<Id>,
        to: DetachTo,
    ) -> Planned<Detached> {
        let spot = self.find(clip).ok_or(GONE)?;
        let item = spot.item;
        check_sound(item)?;
        let media = sound_media(self.project(), item).ok_or("This clip has no sound to detach.")?;
        spot.check_unlocked()?;

        let length = known_length(media).filter(|_| item.loops != Some(true));
        let duration = heard_frames(item, length);
        let mut ops = Vec::new();
        let track = match self.track_for_sound(to.track, spot.start, duration)? {
            Some(track) => track.id.clone(),
            None => {
                let new = self.new_sound_track(taken);
                ops.push(new.last());
                new.id
            }
        };
        let id = match to.id {
            Some(id) => {
                taken.insert(id.to_owned());
                id.to_owned()
            }
            None => unique_id("audio", taken),
        };
        let link = item.link.clone();
        let link = link.unwrap_or_else(|| unique_id("link", &mut link_names(self.project())));

        let fields = Fields::new()
            .text("id", &id)
            .text("type", "audio")
            .text("media", &media.id)
            .number("in", item.in_frame.unwrap_or(0.0))
            .number("start", spot.start)
            .number("duration", duration);
        let sound = with_clip_sound(fields, item, duration).text("link", &link);
        ops.push(sound.insert_on(&track));
        ops.push(silence(item, &link));
        ops.extend(self.relink_mates(&spot, &link));
        let name = item.name.as_ref().unwrap_or(&media.name);
        Ok(Detached {
            plan: Plan::new(ops, format!("Detach audio from {name}")),
            item: id,
            track,
        })
    }

    fn track_for_sound(
        &self,
        wanted: Option<&str>,
        start: Frame,
        duration: Frame,
    ) -> Result<Option<&Track>, String> {
        let Some(id) = wanted else {
            let free = free_audio_track(&self.project().tracks, start, duration, |_| true);
            return Ok(free.map(|track| &**track));
        };
        let track = self.track(id);
        let track = track.filter(|track| track.kind == TrackKind::Audio && !track.is_main());
        let track = track.ok_or_else(|| format!("There's no audio track \"{id}\"."))?;
        if track.locked == Some(true) {
            return Err(format!("The {} track is locked.", track.name));
        }
        if !is_free(track, start, duration) {
            return Err(format!("The {} track isn't free there.", track.name));
        }
        Ok(Some(track))
    }

    pub(super) fn new_sound_track(&self, taken: &mut HashSet<Id>) -> NewTrack {
        let names = self
            .project()
            .tracks
            .iter()
            .map(|track| track.name.as_str());
        NewTrack {
            id: unique_id(track_id_base(TrackKind::Audio), taken),
            kind: TrackKind::Audio,
            name: free_name(names, track_name(TrackKind::Audio)),
        }
    }

    /// The mates of an old one-way link join the clip's new one.
    fn relink_mates(&self, spot: &Spot, link: &String) -> Vec<Op> {
        let mates = self.mates(&spot.item.id);
        let left = mates.filter(|mate| mate.item.link.as_ref() != Some(link) && !mate.is_locked());
        let relink = |mate: Spot| {
            let set = link_set(Some(link), mate.item);
            crate::arrange::update_item(&mate.item.id, set)
        };
        left.map(relink).collect()
    }
}

fn check_sound(item: &Item) -> Result<(), String> {
    let why = if item.item_type != ItemType::Clip {
        "Only a clip's sound can be detached."
    } else if item.mute == Some(true) {
        "This clip's sound is already off (detached or muted)."
    } else if item.speed_curve().is_some() {
        "A clip with a speed ramp plays without its sound, so there's none to detach."
    } else if item.reverse == Some(true) {
        "A reversed clip's sound can't be detached: play it forwards first."
    } else {
        return Ok(());
    };
    Err(why.to_owned())
}

/// How long a clip is heard: a held one is silent past the end of its media.
fn heard_frames(item: &Item, media_length: Option<Frame>) -> Frame {
    let speed = item.speed.unwrap_or(1.0);
    let from = item.in_frame.unwrap_or(0.0);
    match media_length {
        Some(length) if from + item.duration * speed > length => {
            f64::max(1.0, ((length - from) / speed).floor())
        }
        _ => item.duration,
    }
}

/// The fields of a sound that make it sound like the clip it's from.
fn with_clip_sound(fields: Fields, clip: &Item, duration: Frame) -> Fields {
    let speed = clip.speed.unwrap_or(1.0);
    let fade_in = clip.fade_in.unwrap_or(0.0).min(duration);
    let fade_out = clip.fade_out.unwrap_or(0.0).min(duration);
    let has_fades = fade_in + fade_out <= duration;
    let keys = clip.gain_keys.iter().flatten();
    let keys: Vec<_> = keys.filter(|key| key.frame <= duration).cloned().collect();
    let gain = clip.gain_db;
    fields
        .when(speed != 1.0, |fields| fields.number("speed", speed))
        .when(clip.keep_pitch == Some(false), |fields| {
            fields.flag("keepPitch", false)
        })
        .when(clip.loops == Some(true), |fields| fields.flag("loop", true))
        .when(gain.is_some(), |fields| {
            fields.number("gainDb", gain.unwrap_or_default())
        })
        .when(has_fades && fade_in != 0.0, |fields| {
            fields.number("fadeIn", fade_in)
        })
        .when(has_fades && fade_out != 0.0, |fields| {
            fields.number("fadeOut", fade_out)
        })
        .when(!keys.is_empty(), |fields| {
            fields.value("gainKeys", keys.to_value())
        })
}

fn silence(clip: &Item, link: &str) -> Op {
    let was_linked_to = clip.linked_to.as_ref().is_some_and(|id| !id.is_empty());
    Fields::new()
        .flag("mute", true)
        .null("gainDb")
        .null("fadeIn")
        .null("fadeOut")
        .null("gainKeys")
        .text("link", link)
        .when(was_linked_to, |fields| fields.null("linkedTo"))
        .update(&clip.id)
}
