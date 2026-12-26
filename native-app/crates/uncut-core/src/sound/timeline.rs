use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use uncut_model::{Frame, Id, Item, ItemType, Media, Project, Track};

use super::ducking::DuckCurve;
use super::level::{master_gain, pan_gains, track_pan};
use super::mixer::{Mixer, sound_of};
use super::volume::{Edges, MainMates, Volume};
use crate::layout::Layout;
use crate::source::{MediaById, known_length, seconds_at};

/// Something that sounds at a frame.
#[derive(Clone, Debug)]
pub struct Audible {
    pub item: Arc<Item>,
    pub track: Arc<Track>,
    /// The factor on its samples: the volumes of item and track, keys, fades, transitions and
    /// ducking. 0 while muted.
    pub gain: f64,
    /// Seconds in its media, or in the reversed copy of it.
    pub source: f64,
    /// Its track is muted, or another one plays solo.
    pub muted: bool,
}

/// The sound of every item, by track and place on it.
#[derive(Debug)]
pub(crate) struct Sounds {
    pub(super) mixer: Mixer,
    pub(super) tracks: Vec<Vec<Sound>>,
}

#[derive(Debug)]
pub(super) struct Sound {
    /// Where its item starts.
    pub start: Frame,
    /// The frames it's heard over, with those of the transitions at its ends.
    pub from: Frame,
    pub to: Frame,
    pub volume: Volume,
    /// The item makes a sound at all.
    pub exists: bool,
    /// The length of the media of a held clip, which is silent on its last picture.
    held_from: Option<Frame>,
}

impl Sound {
    fn new(track: &Track, item: &Item, start: Frame, edges: Edges, media: &MediaById) -> Self {
        let volume = Volume::new(track, item, edges);
        let (before, after) = volume.overhang();
        Self {
            start,
            from: start - before,
            to: start + item.duration + after,
            volume,
            exists: sound_of(media, item).is_some(),
            held_from: media.of(item).and_then(|media| end_of_held(item, media)),
        }
    }

    pub fn contains(&self, frame: Frame) -> bool {
        self.exists && (self.from..self.to).contains(&frame)
    }

    /// Whether a held clip shows the last picture of its media.
    pub fn is_held(&self, item: &Item, local: Frame) -> bool {
        self.held_from.is_some_and(|length| {
            item.in_frame.unwrap_or(0.0) + item.source_frames(local) >= length
        })
    }
}

fn end_of_held(item: &Item, media: &Media) -> Option<Frame> {
    let holds =
        item.item_type == ItemType::Clip && item.hold == Some(true) && item.loops != Some(true);
    known_length(media).filter(|_| holds)
}

impl Sounds {
    pub fn new(project: &Project, layout: &Layout) -> Self {
        let media = MediaById::new(project);
        let mates = MainMates::new(&project.tracks);
        let sounds_of = |(index, track): (usize, &Arc<Track>)| {
            let items = track.items.iter().zip(layout.starts(index)).enumerate();
            let sounds = items.map(|(place, (item, start))| {
                let edges = Edges::of(track, place, &mates, media.of(item));
                Sound::new(track, item, *start, edges, &media)
            });
            sounds.collect()
        };
        Self {
            mixer: Mixer::new(project, &media),
            tracks: project.tracks.iter().enumerate().map(sounds_of).collect(),
        }
    }

    pub fn audible_at(
        &self,
        project: &Project,
        frame: Frame,
        ducking: &HashMap<Id, DuckCurve>,
    ) -> Vec<Audible> {
        let mut audible = Vec::new();
        for (index, (track, sounds)) in project.tracks.iter().zip(&self.tracks).enumerate() {
            let muted = !self.mixer.is_on(index);
            let playing = sounds.iter().enumerate();
            for (place, sound) in playing.filter(|(_, sound)| sound.contains(frame)) {
                let item = &track.items[place];
                let local = frame - sound.start;
                if sound.is_held(item, local) {
                    continue;
                }
                let duck_db = ducking.get(&track.id).map_or(0.0, |curve| curve.at(frame));
                audible.push(Audible {
                    item: Arc::clone(item),
                    track: Arc::clone(track),
                    gain: if muted {
                        0.0
                    } else {
                        sound.volume.at(local, duck_db)
                    },
                    source: seconds_at(project, track, place, local),
                    muted,
                });
            }
        }
        audible
    }

    /// None for an item without sound.
    pub fn frames_heard(&self, track: usize, item: usize) -> Option<Range<Frame>> {
        let sound = &self.tracks[track][item];
        sound.exists.then_some(sound.from..sound.to)
    }

    pub fn output_gains(
        &self,
        project: &Project,
        (track, item): (usize, usize),
        local: Frame,
        duck_db: f64,
    ) -> [f64; 2] {
        if !self.mixer.is_on(track) {
            return [0.0, 0.0];
        }
        let volume = &self.tracks[track][item].volume;
        let gain = volume.at(local, duck_db) * master_gain(project);
        pan_gains(track_pan(&project.tracks[track])).map(|side| gain * side)
    }
}
