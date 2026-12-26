use uncut_model::{Item, ItemType, Media, MediaKind, Project, Track};

use super::level::master_gain;
use crate::source::{MediaById, media_of};

pub(super) fn sound_of<'a>(media: &MediaById<'a>, item: &Item) -> Option<&'a Media> {
    sounding(media.of(item)?, item)
}

/// The media an item sounds with. None for a muted one and for one with a speed ramp, which plays
/// without its sound.
pub(crate) fn sound_media<'a>(project: &'a Project, item: &Item) -> Option<&'a Media> {
    sounding(media_of(project, item)?, item)
}

fn sounding<'a>(media: &'a Media, item: &Item) -> Option<&'a Media> {
    let may_sound = matches!(item.item_type, ItemType::Clip | ItemType::Audio)
        && item.mute != Some(true)
        && item.speed_curve().is_none();
    if !may_sound {
        return None;
    }
    let probe = media.probe.as_ref();
    let has_sound = match media.kind {
        MediaKind::Audio => true,
        MediaKind::Video => probe.is_some_and(|probe| probe.has_audio == Some(true)),
        MediaKind::Image => false,
    };
    has_sound.then_some(media)
}

/// What mute and solo leave of the tracks, by their index.
#[derive(Debug)]
pub(super) struct Mixer {
    has_sound: Vec<bool>,
    is_on: Vec<bool>,
    is_solo: bool,
}

impl Mixer {
    pub fn new(project: &Project, media: &MediaById) -> Self {
        let sounds = |track: &Track| {
            track
                .items
                .iter()
                .any(|item| sound_of(media, item).is_some())
        };
        let has_sound: Vec<_> = project.tracks.iter().map(|track| sounds(track)).collect();
        let mut tracks = project.tracks.iter().zip(&has_sound);
        let is_solo = tracks.any(|(track, has_sound)| *has_sound && is_soloed(track));
        let is_on = |track: &Track| !is_muted(track) && (!is_solo || is_soloed(track));
        Self {
            is_on: project.tracks.iter().map(|track| is_on(track)).collect(),
            has_sound,
            is_solo,
        }
    }

    /// Neither muted nor left out by the solo of another track. A solo doesn't undo a mute, and a
    /// solo on a track without sound counts for nothing.
    pub fn is_on(&self, track: usize) -> bool {
        self.is_on[track]
    }
}

fn is_soloed(track: &Track) -> bool {
    let mixer = track.mixer.as_ref();
    mixer.is_some_and(|mixer| mixer.solo == Some(true))
}

fn is_muted(track: &Track) -> bool {
    let mixer = track.mixer.as_ref();
    mixer.is_some_and(|mixer| mixer.mute == Some(true))
}

/// By track, whether mute and solo let it be heard.
pub fn tracks_on(project: &Project) -> Vec<bool> {
    Mixer::new(project, &MediaById::new(project)).is_on
}

/// What solo, mutes and the master volume leave to be heard, when that needs saying.
pub fn mix_note(project: &Project) -> Option<String> {
    let mixer = Mixer::new(project, &MediaById::new(project));
    let tracks = project.tracks.iter().enumerate();
    let sounding: Vec<_> = tracks
        .filter(|(index, _)| mixer.has_sound[*index])
        .collect();
    if sounding.is_empty() {
        return None;
    }
    if master_gain(project) == 0.0 {
        return Some("Nothing will be heard: the master volume is at −∞.".to_owned());
    }
    let names = |keep: &dyn Fn(usize, &Track) -> bool| -> Vec<&str> {
        let kept = sounding.iter().filter(|(index, track)| keep(*index, track));
        kept.map(|(_, track)| track.name.as_str()).collect()
    };
    let heard = names(&|index, _| mixer.is_on(index));
    let soloed = names(&|_, track| is_soloed(track));
    match (heard.as_slice(), soloed.as_slice()) {
        ([], []) => Some("Nothing will be heard: every track with sound is muted.".to_owned()),
        ([], names) => {
            let are = if names.len() == 1 { "is" } else { "are" };
            let names = listed(names);
            Some(format!(
                "Nothing will be heard: {names} {are} soloed but muted."
            ))
        }
        (names, _) => mixer.is_solo.then(|| {
            let names = listed(names);
            format!("Solo is on: only {names} will be heard, in the preview and the export.")
        }),
    }
}

fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [name] => (*name).to_owned(),
        [others @ .., last] => format!("{} and {last}", others.join(", ")),
    }
}
