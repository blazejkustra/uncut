use std::collections::HashMap;
use std::sync::Arc;

use uncut_model::timeline::main_starts;
use uncut_model::transition::overlaps;
use uncut_model::{Frame, Item, Media, TimedModule, Track};

use super::level::{GainCurve, gain_of};
use crate::links::name_of;
use crate::source::known_length;
use crate::span::transitions_at;

/// The transitions at the two ends of a sound.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Edges<'a> {
    into: Option<&'a TimedModule>,
    out: Option<&'a TimedModule>,
}

/// The clips of the main track by their link. A sound linked to one takes part in the transitions
/// at the ends the two share.
#[derive(Debug, Default)]
pub(super) struct MainMates<'a>(HashMap<&'a str, Mate<'a>>);

#[derive(Debug)]
struct Mate<'a> {
    start: Frame,
    end: Frame,
    edges: Edges<'a>,
}

impl<'a> MainMates<'a> {
    pub fn new(tracks: &'a [Arc<Track>]) -> Self {
        let mut mates = HashMap::new();
        for track in tracks.iter().filter(|track| track.is_main()) {
            let starts = main_starts(&track.items);
            for (index, (item, start)) in track.items.iter().zip(starts).enumerate() {
                if let Some(link) = name_of(item) {
                    let end = start + item.duration;
                    let edges = Edges::on_main(track, index);
                    mates.insert(link, Mate { start, end, edges });
                }
            }
        }
        Self(mates)
    }

    /// The transitions an item off the main track takes from its clip. Without the media a
    /// transition plays past its end, the sound cuts there.
    fn edges_for(&self, item: &Item, media: Option<&Media>) -> Edges<'a> {
        let Some(mate) = name_of(item).and_then(|link| self.0.get(link)) else {
            return Edges::default();
        };
        let start = item.start.unwrap_or(0.0);
        let into = mate
            .edges
            .into
            .filter(|transition| start == mate.start && has_media_before(item, transition));
        let out = mate.edges.out.filter(|transition| {
            start + item.duration == mate.end && has_media_after(item, media, transition)
        });
        Edges { into, out }
    }
}

impl<'a> Edges<'a> {
    pub fn of(
        track: &'a Track,
        index: usize,
        mates: &MainMates<'a>,
        media: Option<&Media>,
    ) -> Self {
        if track.is_main() {
            Self::on_main(track, index)
        } else {
            mates.edges_for(&track.items[index], media)
        }
    }

    fn on_main(track: &'a Track, index: usize) -> Self {
        let (into, out) = transitions_at(track, index);
        Self { into, out }
    }
}

fn has_media_before(item: &Item, transition: &TimedModule) -> bool {
    let needed = transition.duration / 2.0 * item.speed_at(0.0);
    !overlaps(&transition.module) || item.in_frame.unwrap_or(0.0) >= needed
}

fn has_media_after(item: &Item, media: Option<&Media>, transition: &TimedModule) -> bool {
    let end = item.in_frame.unwrap_or(0.0) + item.source_span();
    let needed = transition.duration / 2.0 * item.speed_at(item.duration);
    let length = media.and_then(known_length);
    !overlaps(&transition.module)
        || item.loops == Some(true)
        || length.is_none_or(|length| end + needed <= length)
}

/// How a sound rises from one of its ends, or falls to it. Lengths in frames.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ramp {
    /// How far outside the item it begins.
    before: Frame,
    length: Frame,
}

impl Ramp {
    /// A transition at an end takes the place of the item's own fade there. Over a dip each clip
    /// fades on its own side of the cut, else the two cross.
    fn new(transition: Option<&TimedModule>, fade: Option<Frame>) -> Option<Self> {
        let transition = transition.filter(|transition| transition.duration > 0.0);
        let Some(transition) = transition else {
            let length = fade.filter(|length| *length > 0.0)?;
            return Some(Self {
                before: 0.0,
                length,
            });
        };
        let half = transition.duration / 2.0;
        Some(if overlaps(&transition.module) {
            Self {
                before: half,
                length: 2.0 * half,
            }
        } else {
            Self {
                before: 0.0,
                length: half,
            }
        })
    }

    /// `inside`: frames from the end into the item.
    fn gain(&self, inside: Frame) -> f64 {
        ((inside + self.before) / self.length).clamp(0.0, 1.0)
    }
}

/// How loud an item is over its own frames, before mute and solo.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Volume {
    duration: Frame,
    item_db: f64,
    keys: GainCurve,
    track_db: f64,
    rise: Option<Ramp>,
    fall: Option<Ramp>,
}

impl Volume {
    pub fn new(track: &Track, item: &Item, edges: Edges) -> Self {
        let mixer = track.mixer.as_ref();
        Self {
            duration: item.duration,
            item_db: item.gain_db.unwrap_or(0.0),
            keys: GainCurve::new(item.gain_keys.as_deref()),
            track_db: mixer.and_then(|mixer| mixer.gain_db).unwrap_or(0.0),
            rise: Ramp::new(edges.into, item.fade_in),
            fall: Ramp::new(edges.out, item.fade_out),
        }
    }

    /// Over a transition outside its own frames it keeps the keys' level at that end.
    pub fn at(&self, local: Frame, duck_db: f64) -> f64 {
        let keys_db = self.keys.at(local.max(0.0).min(self.duration));
        let level = gain_of(self.item_db + keys_db + self.track_db + duck_db);
        let ramp = |ramp: Option<Ramp>, inside| ramp.map_or(1.0, |ramp| ramp.gain(inside));
        level * ramp(self.rise, local) * ramp(self.fall, self.duration - local)
    }

    /// The frames it sounds for around those of its own, before and after.
    pub fn overhang(&self) -> (Frame, Frame) {
        let before = |ramp: Option<Ramp>| ramp.map_or(0.0, |ramp| ramp.before);
        (before(self.rise), before(self.fall))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::{JsonField, Project};

    use crate::Timeline;

    /// Whether a sound linked to the first of two clips goes on 5 frames after their cut, in the
    /// middle of a crossfade of 20 frames, when its file has these frames.
    fn sounds_past_the_cut(frames: u32) -> bool {
        let file = |id: &str, frames: u32| {
            json!({ "id": id, "kind": "video", "name": "a.mp4", "path": "a.mp4",
                    "probe": { "frames": frames, "fps": 30, "hasAudio": true } })
        };
        let project = json!({
            "format": "uncut/0", "name": "Film", "media": [file("m", 400), file("s", frames)],
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "tracks": [
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                    { "id": "one", "type": "clip", "media": "m", "in": 0, "duration": 100,
                      "link": "take", "mute": true },
                    { "id": "two", "type": "clip", "media": "m", "in": 200, "duration": 100,
                      "transitionIn": { "module": "transition.crossfade", "duration": 20 } }] },
                { "id": "mic", "kind": "audio", "name": "Mic", "items": [
                    { "id": "said", "type": "audio", "media": "s", "in": 0, "start": 0,
                      "duration": 100, "link": "take" }] },
            ],
        });
        let timeline = Timeline::new(&Project::from_value(project).unwrap().into());
        let heard = timeline.audible_at(105.0, &Default::default());
        heard.iter().any(|sound| sound.item.id == "said")
    }

    #[test]
    fn a_linked_sound_crosses_a_cut_only_as_far_as_its_file_goes() {
        assert!(sounds_past_the_cut(110));
        assert!(!sounds_past_the_cut(109));
    }
}
