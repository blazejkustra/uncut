//! Which sounds of a project are music and which are effects.

use std::collections::HashSet;

use uncut_model::{Frame, Item, ItemType, Track, TrackKind};

use super::names::is_effect_track;
use crate::context::{Context, Lane, SoundMedia};

const LONGEST_EFFECT_SECONDS: f64 = 15.0;
const MUSIC_SECONDS: f64 = 6.0;
const SHORT_SOUND_SECONDS: f64 = 3.0;
/// Under this many beats a minute music is slow.
pub(crate) const SLOWEST_FAST_TEMPO: f64 = 95.0;

pub(crate) struct Music<'a> {
    pub item: &'a Item,
    pub track: &'a Track,
    pub start: Frame,
    pub sound: SoundMedia<'a>,
    /// Of the item and its track, in dB.
    pub gain: f64,
}

pub(crate) struct Effect<'a> {
    pub item: &'a Item,
    pub track: &'a Track,
    pub track_gain: f64,
    pub start: Frame,
    pub sound: SoundMedia<'a>,
    pub gain: f64,
}

pub(crate) struct SoundParts<'a> {
    /// In track order.
    pub music: Vec<Music<'a>>,
    /// By when they start.
    pub effects: Vec<Effect<'a>>,
}

impl<'a> Effect<'a> {
    /// The bundled sound's id, else the media's name.
    pub fn label(&self) -> &'a str {
        let bundled = self.sound.name.bundled;
        bundled.map_or(&self.sound.media.name, |sound| &sound.id)
    }

    /// The same for every numbered copy of a bundled sound.
    pub fn identity(&self) -> &'a str {
        let bundled = self.sound.name.bundled;
        bundled.map_or(&self.sound.media.path, |sound| &sound.id)
    }

    /// The bundled sounds are levelled, so how loud they are against the music is known.
    pub fn is_levelled(&self) -> bool {
        self.sound.name.bundled.is_some()
    }
}

impl<'a> SoundParts<'a> {
    pub fn new(context: &Context<'a>) -> Self {
        let mut music = Vec::new();
        let mut effects = Vec::new();
        for lane in &context.lanes {
            if lane.track.kind != TrackKind::Audio || !lane.is_on || lane.is_speech {
                continue;
            }
            sort_lane(context, lane, &mut music, &mut effects);
        }
        effects.sort_by(|a: &Effect, b: &Effect| a.start.total_cmp(&b.start));
        Self { music, effects }
    }

    /// The music at a frame, the loudest if there are several.
    pub fn music_at(&self, frame: Frame) -> Option<&Music<'a>> {
        let playing = self
            .music
            .iter()
            .filter(|music| frame >= music.start && frame < music.start + music.item.duration);
        playing.reduce(|loudest, music| {
            if music.gain > loudest.gain {
                music
            } else {
                loudest
            }
        })
    }

    pub fn different_effects(&self) -> usize {
        let sounds: HashSet<_> = self.effects.iter().map(Effect::identity).collect();
        sounds.len()
    }
}

fn sort_lane<'a>(
    context: &Context<'a>,
    lane: &Lane<'a>,
    music: &mut Vec<Music<'a>>,
    effects: &mut Vec<Effect<'a>>,
) {
    let is_effect_lane = is_effect_track(&lane.track.name);
    let track_gain = lane.gain();
    for (track, item, start) in lane.placed() {
        if item.item_type != ItemType::Audio {
            continue;
        }
        let Some(sound) = context.sound_of(item).copied() else {
            continue;
        };
        if context.clip_track(item).is_some() {
            continue;
        }
        let gain = item.gain_db.unwrap_or(0.0) + track_gain;
        let name = sound.name;
        let is_named_effect = name.is_effect || is_effect_lane;
        let lasts = |seconds: f64| item.duration > seconds * context.fps;
        let is_music = name.is_music
            || ((lane.is_music || !is_named_effect) && lasts(MUSIC_SECONDS))
            || lasts(LONGEST_EFFECT_SECONDS);
        if name.bundled.is_none() && is_music {
            music.push(Music {
                item,
                track,
                start,
                sound,
                gain,
            });
        } else if name.bundled.is_some() || is_named_effect || !lasts(SHORT_SOUND_SECONDS) {
            effects.push(Effect {
                item,
                track,
                track_gain,
                start,
                sound,
                gain,
            });
        }
    }
}
