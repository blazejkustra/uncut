use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::number::round;
use uncut_compat::text;
use uncut_model::{Frame, Id, Item, ItemType, ModuleUse, Project, Track};

use super::Sounds;
use super::envelope::Envelope;
use super::level::between;
use crate::links::name_of;
use crate::params::Params;
use crate::source::recorded_at;
use crate::timeline::Timeline;

const DUCK: &str = "audio.duck";
/// Shorter pauses in the speech, in seconds, keep the other track down.
const HOLD: f64 = 0.3;
/// Shorter noises, in seconds, duck nothing.
const SHORTEST: f64 = 0.05;
/// Keeps times that are equal but for a rounding error equal.
const SLACK: f64 = 1e-9;

#[derive(Clone, Debug, PartialEq)]
pub struct DuckSettings {
    /// The tracks whose speech brings this one down.
    pub under: Vec<Id>,
    pub amount_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    /// The level that counts as speech. None finds it for each media.
    pub threshold_db: Option<f64>,
}

/// A point of the curve. Its frame may lie between two.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuckKey {
    pub frame: Frame,
    pub db: f64,
}

/// How far a track goes down while there is speech on others. It is known ahead, so the track is
/// down when the speech starts.
#[derive(Clone, Debug, PartialEq)]
pub struct DuckCurve {
    pub settings: DuckSettings,
    /// In order, straight in dB from one to the next.
    pub keys: Vec<DuckKey>,
    /// The tracks it listens to: those of the settings that are there and heard.
    pub key_tracks: Vec<Id>,
    /// Media that duck nothing yet, because their loudness hasn't been measured.
    pub missing: Vec<Id>,
}

/// The curves of all ducked tracks, by track. `envelopes` gives the loudness of a media that has
/// been measured.
pub fn duck_curves(
    timeline: &Timeline,
    envelopes: &dyn Fn(&str) -> Option<Arc<Envelope>>,
) -> HashMap<Id, DuckCurve> {
    let ducked = ducked_tracks(timeline);
    let curves = ducked.map(|ducked| (ducked.track_id().clone(), ducked.curve(envelopes)));
    curves.collect()
}

/// The media whose loudness the ducking of a project needs.
pub fn duck_media(timeline: &Timeline) -> Vec<Id> {
    let media = ducked_tracks(timeline).flat_map(|ducked| {
        let keys = ducked.key_sounds().into_iter();
        keys.filter_map(|key| ducked.item(key).media.clone())
            .collect::<Vec<_>>()
    });
    sorted(media.collect())
}

pub(super) fn sorted(ids: BTreeSet<Id>) -> Vec<Id> {
    let mut ids: Vec<_> = ids.into_iter().collect();
    ids.sort_by(|a, b| text::compare(a, b));
    ids
}

fn ducked_tracks(timeline: &Timeline) -> impl Iterator<Item = DuckedTrack<'_>> {
    let project = &**timeline.project();
    let tracks = project.tracks.iter().enumerate();
    tracks.filter_map(move |(track, own)| {
        Some(DuckedTrack {
            project,
            sounds: &timeline.sounds,
            track,
            settings: DuckSettings::of(own)?,
        })
    })
}

struct DuckedTrack<'a> {
    project: &'a Project,
    sounds: &'a Sounds,
    track: usize,
    settings: DuckSettings,
}

/// A track and a place on it.
type Place = (usize, usize);

/// Seconds of the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    from: f64,
    to: f64,
}

impl DuckedTrack<'_> {
    fn track_id(&self) -> &Id {
        &self.project.tracks[self.track].id
    }

    fn item(&self, (track, place): Place) -> &Item {
        &self.project.tracks[track].items[place]
    }

    fn hears(&self, track: usize) -> bool {
        track != self.track && self.sounds.mixer.is_on(track)
    }

    fn key_tracks(&self) -> Vec<usize> {
        let tracks = &self.project.tracks;
        let under = self.settings.under.iter();
        let known = under.filter_map(|id| tracks.iter().position(|track| track.id == *id));
        known.filter(|track| self.hears(*track)).collect()
    }

    /// What sounds on the key tracks, and the sounds linked to their clips on other tracks.
    fn key_sounds(&self) -> Vec<Place> {
        let key_tracks = self.key_tracks();
        let places = |track: usize| (0..self.sounds.tracks[track].len()).map(move |at| (track, at));
        let own: Vec<_> = key_tracks.iter().copied().flat_map(places).collect();
        let links: HashSet<_> = own
            .iter()
            .map(|place| self.item(*place))
            .filter(|item| item.item_type == ItemType::Clip)
            .filter_map(name_of)
            .collect();
        let others = (0..self.project.tracks.len())
            .filter(|track| self.hears(*track) && !key_tracks.contains(track));
        let linked = others.flat_map(places).filter(|place| {
            let item = self.item(*place);
            item.item_type == ItemType::Audio
                && name_of(item).is_some_and(|link| links.contains(link))
        });
        let mut sounds = own.clone();
        sounds.extend(linked);
        sounds.retain(|(track, place)| self.sounds.tracks[*track][*place].exists);
        sounds
    }

    fn curve(&self, envelopes: &dyn Fn(&str) -> Option<Arc<Envelope>>) -> DuckCurve {
        let mut speech = Vec::new();
        let mut missing = BTreeSet::new();
        for place in self.key_sounds() {
            let Some(media) = self.item(place).media.as_ref() else {
                continue;
            };
            match envelopes(media) {
                Some(envelope) => self.add_speech(place, &envelope, &mut speech),
                None => {
                    missing.insert(media.clone());
                }
            }
        }
        let tracks = self.key_tracks().into_iter();
        DuckCurve {
            keys: self.settings.keys_around(speech, self.project.canvas.fps),
            settings: self.settings.clone(),
            key_tracks: tracks
                .map(|track| self.project.tracks[track].id.clone())
                .collect(),
            missing: sorted(missing),
        }
    }

    /// Goes through a sound window by window of its envelope and adds where there is speech.
    fn add_speech(&self, place: Place, envelope: &Envelope, speech: &mut Vec<Stretch>) {
        if envelope.db.is_empty() {
            return;
        }
        let fps = self.project.canvas.fps;
        let sound = &self.sounds.tracks[place.0][place.1];
        let window_at = |frame: Frame| (frame / fps * envelope.rate - SLACK).ceil().max(0.0);
        let threshold = self.settings.threshold_db;
        let threshold = threshold.unwrap_or_else(|| envelope.speech_threshold());
        let mut since = None;
        let (first, end) = (window_at(sound.from) as u64, window_at(sound.to) as u64);
        for window in first..end {
            let time = window as f64 / envelope.rate;
            if self.is_speech(place, time * fps - sound.start, envelope, threshold) {
                since.get_or_insert(time);
            } else if let Some(from) = since.take() {
                speech.push(Stretch { from, to: time });
            }
        }
        if let Some(from) = since {
            let to = end as f64 / envelope.rate;
            speech.push(Stretch { from, to });
        }
    }

    fn is_speech(
        &self,
        (track, place): Place,
        local: Frame,
        envelope: &Envelope,
        threshold: f64,
    ) -> bool {
        let own = &self.project.tracks[track];
        let sound = &self.sounds.tracks[track][place];
        let level = envelope.level_at(recorded_at(self.project, own, place, local));
        level.is_some_and(|level| level >= threshold)
            && sound.volume.at(local, 0.0) > 0.0
            && !sound.is_held(&own.items[place], local)
    }
}

impl DuckSettings {
    /// None for a track that ducks under nothing.
    fn of(track: &Track) -> Option<Self> {
        let effects = track.mixer.as_ref()?.effects.iter().flatten();
        let is_live = |entry: &&ModuleUse| entry.module == DUCK && entry.bypass != Some(true);
        let entry = effects.into_iter().find(is_live)?;
        let params = Params::new(entry.params.as_ref());
        let mut under: Vec<Id> = Vec::new();
        let named = params.get("under").and_then(Value::as_array);
        for id in named.into_iter().flatten().filter_map(Value::as_str) {
            if !under.iter().any(|other| other == id) {
                under.push(id.to_owned());
            }
        }
        let threshold = params.get("thresholdDb").and_then(Value::as_f64);
        Some(Self {
            under,
            amount_db: params.number("amountDb", -40.0..=0.0, -12.0),
            attack_ms: params.number("attackMs", 0.0..=2000.0, 250.0),
            release_ms: params.number("releaseMs", 0.0..=5000.0, 600.0),
            threshold_db: threshold.map(|threshold| threshold.clamp(-80.0, 0.0)),
        })
    }

    /// Down before each stretch of speech and up after it.
    fn keys_around(&self, speech: Vec<Stretch>, fps: f64) -> Vec<DuckKey> {
        if self.amount_db >= 0.0 {
            return Vec::new();
        }
        let (attack, release) = (self.attack_ms / 1000.0, self.release_ms / 1000.0);
        let mut speech = without_gaps(speech, HOLD);
        speech.retain(|stretch| stretch.to - stretch.from >= SHORTEST - SLACK);
        let speech = without_gaps(speech, HOLD.max(attack + release));
        let keys = speech.into_iter().flat_map(|Stretch { from, to }| {
            [
                (from - attack, 0.0),
                (from, self.amount_db),
                (to, self.amount_db),
                (to + release, 0.0),
            ]
        });
        keys.map(|(seconds, db)| DuckKey {
            frame: round(seconds * fps * 1e4) / 1e4,
            db,
        })
        .collect()
    }
}

/// Joins stretches with less than `gap` seconds between them.
fn without_gaps(mut stretches: Vec<Stretch>, gap: f64) -> Vec<Stretch> {
    stretches.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut joined: Vec<Stretch> = Vec::new();
    for stretch in stretches {
        match joined.last_mut() {
            Some(last) if stretch.from - last.to < gap - SLACK => {
                last.to = last.to.max(stretch.to);
            }
            _ => joined.push(stretch),
        }
    }
    joined
}

impl DuckCurve {
    /// dB at a frame of the timeline, 0 or less.
    pub fn at(&self, frame: Frame) -> f64 {
        let after = self.keys.partition_point(|key| key.frame <= frame);
        let before = after.checked_sub(1).map(|index| &self.keys[index]);
        match (before, self.keys.get(after)) {
            (Some(from), Some(to)) => between((from.frame, from.db), (to.frame, to.db), frame),
            (Some(last), None) if last.frame == frame => last.db,
            _ => 0.0,
        }
    }

    /// Why the ducking of `track` does less than its settings say.
    pub fn note(&self, project: &Project, track: &Track) -> Option<String> {
        let track = &track.name;
        if self.key_tracks.is_empty() {
            return Some(format!(
                "{track} ducks under nothing that is heard (the key track is muted or soloed out)."
            ));
        }
        let names = self.missing.iter().map(|id| {
            let media = project.media.iter().find(|media| media.id == *id);
            media.map_or(id.as_str(), |media| media.name.as_str())
        });
        let names = names.collect::<Vec<_>>().join(", ");
        (!self.missing.is_empty())
            .then(|| format!("{track}'s ducking waits for the loudness of {names} to be measured."))
    }
}
