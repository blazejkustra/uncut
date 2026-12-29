use std::collections::{HashMap, HashSet};

use uncut_model::{Frame, Id, Item, Project, Track};

use super::names::SfxKind;
use super::parts::{Effect, SoundParts};
use super::profile::SoundProfile;
use crate::context::{Context, Lane};

/// What a sound is to the mix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundRole {
    Voice,
    Music,
    Effects,
    /// Such as the sound of a place.
    Other,
}

impl SoundRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Voice => "voice",
            Self::Music => "music",
            Self::Effects => "effects",
            Self::Other => "other",
        }
    }
}

/// An item that is heard.
#[derive(Clone, Debug, PartialEq)]
pub struct RoledSound {
    pub item: Id,
    pub role: SoundRole,
    pub start: Frame,
    /// Its name in messages.
    pub label: String,
    /// An effect's.
    pub kind: Option<SfxKind>,
}

/// Every item that is heard in the mix and its role, in track order. When nothing is known to be
/// speech, the main track's own sound counts as the voice. `speech_media` as in `Evidence`.
pub fn sound_roles(project: &Project, speech_media: Option<&HashSet<Id>>) -> Vec<RoledSound> {
    let context = Context::new(project, speech_media, SoundProfile::default());
    let parts = SoundParts::new(&context);
    let music: HashSet<_> = parts
        .music
        .iter()
        .map(|music| music.item.id.as_str())
        .collect();
    let effects = parts.effects.iter();
    let effects: HashMap<_, _> = effects
        .map(|effect| (effect.item.id.as_str(), effect))
        .collect();
    let mut heard = Vec::new();
    for lane in context.lanes.iter().filter(|lane| lane.is_on) {
        for (_, item, start) in lane.placed() {
            let Some(sound) = context.sound_of(item) else {
                continue;
            };
            let effect = effects.get(item.id.as_str()).copied();
            let role = if music.contains(item.id.as_str()) {
                SoundRole::Music
            } else if effect.is_some() {
                SoundRole::Effects
            } else if lane.is_speech || context.is_main_speech(item) {
                SoundRole::Voice
            } else {
                SoundRole::Other
            };
            let is_main = is_main_sound(&context, lane, item);
            let sound = RoledSound {
                item: item.id.clone(),
                role,
                start,
                label: effect.map_or(&*sound.media.name, Effect::label).to_owned(),
                kind: effect.map(|effect| effect.sound.name.kind),
            };
            heard.push((sound, is_main));
        }
    }
    let has_voice = heard
        .iter()
        .any(|(sound, _)| sound.role == SoundRole::Voice);
    let with_voice = heard.into_iter().map(|(sound, is_main)| {
        let is_voice = !has_voice && is_main && sound.role == SoundRole::Other;
        let role = if is_voice {
            SoundRole::Voice
        } else {
            sound.role
        };
        RoledSound { role, ..sound }
    });
    with_voice.collect()
}

fn is_main_sound(context: &Context, lane: &Lane, item: &Item) -> bool {
    lane.track.is_main() || context.clip_track(item).is_some_and(Track::is_main)
}
