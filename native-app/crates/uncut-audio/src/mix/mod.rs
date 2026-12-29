use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use uncut_core::sound::{Measured, master_gain, pan_gains, track_pan, track_stages};
use uncut_core::source::ReversedRange;
use uncut_core::{Audible, Timeline};
use uncut_media::{MediaError, SoundSource};
use uncut_model::{Id, Track};

mod backwards;
mod bus;
mod line;
mod reader;
mod score;
mod stereo;
mod voice;
mod voices;

use bus::Bus;
use score::Score;
use voice::Ramp;
use voices::Voices;

pub use score::Missing;

use crate::{BLOCK, Block, Level, RATE};

/// How long before it's heard a sound is opened, in samples.
const AHEAD: u64 = RATE as u64;

/// Opens the sound of a media by id, or that of the backwards copy of a part of it. `None` when it
/// has none, or when there is no such copy. Called on the mix thread.
pub type OpenSound = Arc<
    dyn Fn(&Id, Option<ReversedRange>) -> Result<Option<Box<dyn SoundSource>>, MediaError>
        + Send
        + Sync,
>;

/// The file an item plays.
#[derive(Clone, Debug, PartialEq)]
struct Tape {
    media: Id,
    way: Way,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Forwards,
    /// The backwards copy of this part, which the pictures of a reversed clip need too.
    Copy(ReversedRange),
    /// The file itself from its end, which is after this many seconds.
    Backwards(f64),
}

/// Everything up to and with the master gain. The preview and the export each own one.
pub struct MixEngine {
    score: Option<Score>,
    position: u64,
    voices: Voices,
    /// The first item of the score that hasn't been opened ahead.
    upcoming: usize,
    /// The tracks with effects.
    buses: HashMap<Id, Bus>,
    levels: HashMap<Id, Level>,
}

/// The sums of tracks, by their place in the project.
type Sums = BTreeMap<usize, Box<Block>>;

impl MixEngine {
    pub fn new(open: OpenSound) -> Self {
        Self {
            score: None,
            position: 0,
            voices: Voices::new(open),
            upcoming: 0,
            buses: HashMap::new(),
            levels: HashMap::new(),
        }
    }

    /// Keeps sources that are still in use open, and what the effects remember. The position stays.
    pub fn set_timeline(&mut self, timeline: Arc<Timeline>, measured: Arc<Measured>) {
        self.set_voices_aside();
        self.set_up_buses(&timeline, &measured);
        self.score = Some(Score::new(timeline, measured));
        self.go_back(self.position);
    }

    /// Samples from the project's start. The effects begin anew.
    pub fn seek(&mut self, sample: u64) {
        self.buses.values_mut().for_each(Bus::forget);
        self.go_back(sample);
    }

    /// To a sample that was read a moment ago. The effects go on from what they had heard there.
    pub fn go_back(&mut self, sample: u64) {
        self.position = sample;
        self.set_voices_aside();
        self.buses.values_mut().for_each(|bus| bus.go_to(sample));
        let score = self.score.as_ref();
        self.upcoming = score.map_or(0, |score| score.first_after(sample));
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    /// Closes every file. The next read opens them again.
    pub fn close(&mut self) {
        self.voices.close();
        self.seek(self.position);
    }

    /// Whether anything is ever heard.
    pub fn has_sound(&self) -> bool {
        self.score.as_ref().is_some_and(Score::has_sound)
    }

    /// What the project asks for and the mix leaves out.
    pub fn missing(&self) -> Vec<Missing> {
        self.score.as_ref().map_or_else(Vec::new, Score::missing)
    }

    /// The next block. Silence past the end. A source that fails is silent and reported once.
    pub fn read(&mut self, into: &mut Block) {
        *into = [[0.0; 2]; BLOCK];
        let Some(score) = self.score.take() else {
            return;
        };
        let is_plain = |track: &Track| !self.buses.contains_key(&track.id);
        let mut sums = sums_of(&mut self.voices, &score, self.position, is_plain);
        self.add_effects(&score, &mut sums);
        self.sum_up(&score, &sums, into);
        self.position += BLOCK as u64;
        self.open_ahead(&score);
        self.voices.close_passed(self.position);
        self.score = Some(score);
    }

    pub fn take_errors(&mut self) -> Vec<(Id, MediaError)> {
        self.voices.take_errors()
    }

    /// Of the last block, per track id, after its fader.
    pub fn levels(&self) -> &HashMap<Id, Level> {
        &self.levels
    }

    fn set_up_buses(&mut self, timeline: &Timeline, measured: &Measured) {
        let mut before = std::mem::take(&mut self.buses);
        for track in &timeline.project().tracks {
            let noise_db = measured.noise_db.get(&track.id).copied();
            let stages = track_stages(track, noise_db);
            if stages.is_empty() || track.items.is_empty() {
                continue;
            }
            let mut bus = before.remove(&track.id).unwrap_or_default();
            bus.set(stages);
            self.buses.insert(track.id.clone(), bus);
        }
    }

    fn set_voices_aside(&mut self) {
        if let Some(score) = &self.score {
            self.voices.set_aside(score, self.position);
        }
    }

    /// Adds the tracks with effects, which are mixed as far ahead as their effects are late.
    fn add_effects(&mut self, score: &Score, sums: &mut Sums) {
        let end = self.position + BLOCK as u64;
        for (place, track) in score.project().tracks.iter().enumerate() {
            let Some(bus) = self.buses.get_mut(&track.id) else {
                continue;
            };
            while let Some(from) = bus.wants(end) {
                let is_own = |other: &Track| other.id == track.id;
                let own = sums_of(&mut self.voices, score, from, is_own).remove(&place);
                bus.feed(&own.unwrap_or_else(silence));
            }
            sums.insert(place, Box::new(bus.take(self.position)));
        }
    }

    /// Track by track: the sum with its effects, the pan, and all of it at the master volume.
    fn sum_up(&mut self, score: &Score, sums: &Sums, into: &mut Block) {
        self.levels.clear();
        let project = score.project();
        let master = master_gain(project) as f32;
        for (track, sum) in sums {
            let track = &project.tracks[*track];
            let pan = pan_gains(track_pan(track)).map(|side| side as f32);
            let panned = sum.map(|sample| [sample[0] * pan[0], sample[1] * pan[1]]);
            for (out, sample) in into.iter_mut().zip(&panned) {
                out[0] += sample[0] * master;
                out[1] += sample[1] * master;
            }
            let bus = self.buses.get(&track.id);
            let mut level = Level::of(&panned);
            level.reduction_db = bus.map_or(0.0, Bus::reduction_db);
            self.levels.insert(track.id.clone(), level);
        }
    }

    /// Opens at most one sound that is heard soon, so that no block waits for many.
    fn open_ahead(&mut self, score: &Score) {
        while let Some((id, span)) = score.item(self.upcoming)
            && span.start <= self.position + AHEAD
        {
            self.upcoming += 1;
            let heard = score.heard(span.start);
            if let Some(audible) = heard.iter().find(|audible| audible.item.id == *id) {
                self.voices.open(score, &audible.item, span.start);
                return;
            }
        }
        self.voices.open_next_pass(score, self.position);
    }
}

fn silence() -> Box<Block> {
    Box::new([[0.0; 2]; BLOCK])
}

/// What is heard on some of the tracks in the block that begins at a sample.
fn sums_of(
    voices: &mut Voices,
    score: &Score,
    from: u64,
    is_wanted: impl Fn(&Track) -> bool,
) -> Sums {
    let mut sums = Sums::new();
    for stretch in score.stretches(from..from + BLOCK as u64) {
        let begin = score.heard(stretch.start);
        let end = score.heard(stretch.end - 1);
        let place = (stretch.start - from) as usize..(stretch.end - from) as usize;
        for audible in begin.iter().filter(|audible| is_wanted(&audible.track)) {
            voices.open(score, &audible.item, stretch.start);
        }
        for audible in begin.iter().filter(|audible| is_wanted(&audible.track)) {
            let Some(track) = score.place_of(&audible.track) else {
                continue;
            };
            let sum = sums.entry(track).or_insert_with(silence);
            let gain = Ramp::new(audible.gain, last_gain(&end, audible), place.len());
            voices.add(&audible.item, stretch.start, gain, &mut sum[place.clone()]);
        }
    }
    sums
}

/// The gain of an item that is heard at the beginning of a stretch, at its end.
fn last_gain(end: &[Audible], audible: &Audible) -> f64 {
    let last = end.iter().find(|other| other.item.id == audible.item.id);
    last.map_or(0.0, |last| last.gain)
}
