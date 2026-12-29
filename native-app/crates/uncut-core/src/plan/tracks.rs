use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::text::trim;
use uncut_model::{DeleteTrack, JsonField, Mixer, Object, Op, Track, TrackKind};

use super::desk::Desk;
use super::fields::{Fields, NewTrack};
use super::room::{free_name, track_id_base, track_name};
use super::sound::{decibels, volume_words};
use super::{Plan, Planned, TRACK_GONE};
use crate::arrange::{taken_ids, unique_id};

/// What a button in a track's head turns on and off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackSwitch {
    Hidden,
    Locked,
    Mute,
    Solo,
}

impl TrackSwitch {
    pub fn is_on(self, track: &Track) -> bool {
        let mixer = track.mixer.as_ref();
        let flag = match self {
            Self::Hidden => track.hidden,
            Self::Locked => track.locked,
            Self::Mute => mixer.and_then(|mixer| mixer.mute),
            Self::Solo => mixer.and_then(|mixer| mixer.solo),
        };
        flag == Some(true)
    }

    fn verb(self, turns_on: bool) -> &'static str {
        match (self, turns_on) {
            (Self::Hidden, true) => "Hide track",
            (Self::Hidden, false) => "Show track",
            (Self::Locked, true) => "Lock track",
            (Self::Locked, false) => "Unlock track",
            (Self::Mute, true) => "Mute track",
            (Self::Mute, false) => "Unmute track",
            (Self::Solo, true) => "Solo",
            (Self::Solo, false) => "Unsolo",
        }
    }
}

fn mixer_fields(track: &Track) -> Object {
    match track.mixer.as_ref().map(Mixer::to_value) {
        Some(Value::Object(mixer)) => mixer,
        _ => Object::new(),
    }
}

/// The mixer as it's stored: none at all when nothing is set.
fn mixer_update(track: &Track, mixer: Object) -> Op {
    let fields = Fields::new();
    let fields = if mixer.is_empty() {
        fields.null("mixer")
    } else {
        fields.value("mixer", mixer.into())
    };
    fields.update_track(&track.id)
}

impl Desk {
    /// Turns a switch of a track over.
    pub fn switch_track(&self, track: &str, switch: TrackSwitch) -> Planned {
        let track = self.track(track).ok_or(TRACK_GONE)?;
        let turns_on = !switch.is_on(track);
        let flag = |key: &str| {
            let fields = Fields::new();
            let fields = if turns_on {
                fields.flag(key, true)
            } else {
                fields.null(key)
            };
            fields.update_track(&track.id)
        };
        let mut mixer = mixer_fields(track);
        let op = match switch {
            TrackSwitch::Hidden => flag("hidden"),
            TrackSwitch::Locked => flag("locked"),
            TrackSwitch::Mute => {
                mixer.insert("mute".to_owned(), turns_on.into());
                mixer_update(track, mixer)
            }
            TrackSwitch::Solo => {
                mixer.shift_remove("solo");
                if turns_on {
                    mixer.insert("solo".to_owned(), true.into());
                }
                mixer_update(track, mixer)
            }
        };
        let summary = format!("{} {}", switch.verb(turns_on), track.name);
        Ok(Plan::new(vec![op], summary))
    }

    /// The volume of a track in dB, from -60 (silence) to 12.
    pub fn set_track_volume(&self, track: &str, db: f64) -> Planned {
        let track = self.track(track).ok_or(TRACK_GONE)?;
        let volume = decibels(db);
        let before = track.mixer.as_ref().and_then(|mixer| mixer.gain_db);
        if volume == before.unwrap_or(0.0) {
            return Ok(Plan::default());
        }
        let mut mixer = mixer_fields(track);
        mixer.shift_remove("gainDb");
        if volume != 0.0 {
            mixer.insert("gainDb".to_owned(), json::number(volume));
        }
        let summary = format!(
            "Set volume of track {} to {}",
            track.name,
            volume_words(volume)
        );
        Ok(Plan::new(vec![mixer_update(track, mixer)], summary))
    }

    /// None for a name of spaces only.
    pub fn rename_track(&self, track: &str, name: &str) -> Option<Plan> {
        let name = trim(name);
        let op = Fields::new().text("name", name).update_track(track);
        (!name.is_empty()).then(|| Plan::new(vec![op], format!("Rename track to {name}")))
    }

    /// An empty track, beside `near` when that is of the same side: pictures and texts above the
    /// sounds.
    pub fn add_track(&self, kind: TrackKind, near: Option<&str>) -> Plan {
        let tracks = &self.project().tracks;
        let is_sound = kind == TrackKind::Audio;
        let near = near.and_then(|near| self.lane_of(near));
        let near = near.filter(|near| (tracks[*near].kind == TrackKind::Audio) == is_sound);
        let index = match near {
            Some(near) if is_sound => near + 1,
            Some(near) => near,
            None if is_sound => tracks.len(),
            None => 0,
        };
        let names = tracks.iter().map(|track| track.name.as_str());
        let new = NewTrack {
            id: unique_id(track_id_base(kind), &mut taken_ids(self.project())),
            kind,
            name: free_name(names, track_name(kind)),
        };
        Plan::new(vec![new.at(index)], format!("Add {} track", new.name))
    }

    /// Deletes a track with everything on it.
    pub fn delete_track(&self, track: &str) -> Planned {
        let track = self.track(track).ok_or(TRACK_GONE)?;
        if track.is_main() {
            return Err("The main track can't be deleted.".to_owned());
        }
        let op = DeleteTrack::new(track.id.clone());
        Ok(Plan::new(
            vec![op.into()],
            format!("Delete track {}", track.name),
        ))
    }
}

/// The lanes from the top as the timeline shows them: pictures and texts, then sounds.
pub fn shown_order(tracks: &[Arc<Track>]) -> Vec<usize> {
    let is_sound = |lane: &usize| tracks[*lane].kind == TrackKind::Audio;
    let (sounds, pictures): (Vec<_>, Vec<_>) = (0..tracks.len()).partition(is_sound);
    pictures.into_iter().chain(sounds).collect()
}

/// The short name of each track: V1 for the main one, V2 and on upwards for the others with
/// pictures and texts, A1 and on downwards for sounds.
pub fn track_codes(tracks: &[Arc<Track>]) -> Vec<String> {
    let mut codes = vec![String::new(); tracks.len()];
    let is_sound = |lane: &usize| tracks[*lane].kind == TrackKind::Audio;
    let lanes = 0..tracks.len();
    let main = lanes.clone().filter(|lane| tracks[*lane].is_main());
    let others = lanes.clone().rev().filter(|lane| !tracks[*lane].is_main());
    let pictures = main.chain(others).filter(|lane| !is_sound(lane));
    for (number, lane) in (1..).zip(pictures) {
        codes[lane] = format!("V{number}");
    }
    for (number, lane) in (1..).zip(lanes.filter(is_sound)) {
        codes[lane] = format!("A{number}");
    }
    codes
}
