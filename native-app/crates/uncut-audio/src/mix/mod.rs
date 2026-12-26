use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use uncut_core::sound::{master_gain, pan_gains, track_pan};
use uncut_core::source::ReversedRange;
use uncut_core::{Audible, DuckCurve, Timeline};
use uncut_media::{MediaError, SoundSource};
use uncut_model::{Id, Item};

mod reader;
mod score;
mod stereo;
mod voice;

use reader::Reader;
use score::Score;
use voice::{Passage, Ramp, Voice};

pub use score::Missing;

use crate::sinc::Sinc;
use crate::{BLOCK, Block, RATE};

/// How long before it's heard a sound is opened, in samples.
const AHEAD: u64 = RATE as u64;
/// How long a sound that isn't heard any more stays open, in samples. An edit while playing goes
/// back a little, and a cut clip goes on in the same file.
const BEHIND: u64 = RATE as u64 / 2;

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
    /// Its backwards copy of this part.
    reversed: Option<ReversedRange>,
}

/// Everything up to and with the master gain. The preview and the export each own one.
pub struct MixEngine {
    open: OpenSound,
    score: Option<Score>,
    position: u64,
    /// By item. None for one that can't be read.
    voices: HashMap<Id, Option<Voice>>,
    /// The first item of the score that hasn't been opened ahead.
    upcoming: usize,
    /// Open files no item asks for since an edit or a seek, until this sample.
    spare: Vec<(Tape, Reader)>,
    spare_until: u64,
    sincs: HashMap<u64, Arc<Sinc>>,
    errors: Vec<(Id, MediaError)>,
    /// The media whose error has been told.
    reported: HashSet<Id>,
    /// The sum of each track, by its place in the project.
    sums: BTreeMap<usize, Box<Block>>,
    levels: HashMap<Id, [f32; 2]>,
}

impl MixEngine {
    pub fn new(open: OpenSound) -> Self {
        Self {
            open,
            score: None,
            position: 0,
            voices: HashMap::new(),
            upcoming: 0,
            spare: Vec::new(),
            spare_until: 0,
            sincs: HashMap::new(),
            errors: Vec::new(),
            reported: HashSet::new(),
            sums: BTreeMap::new(),
            levels: HashMap::new(),
        }
    }

    /// Keeps sources that are still in use open. The position stays.
    pub fn set_timeline(&mut self, timeline: Arc<Timeline>, ducking: Arc<HashMap<Id, DuckCurve>>) {
        self.set_voices_aside();
        self.score = Some(Score::new(timeline, ducking));
        self.seek(self.position);
    }

    /// Samples from the project's start. Clears the tails of effects.
    pub fn seek(&mut self, sample: u64) {
        self.set_voices_aside();
        self.position = sample;
        self.spare_until = sample + BEHIND;
        let score = self.score.as_ref();
        self.upcoming = score.map_or(0, |score| score.first_after(sample));
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    /// Closes every file. The next read opens them again.
    pub fn close(&mut self) {
        self.voices.clear();
        self.spare.clear();
        self.seek(self.position);
    }

    /// Whether anything is ever heard.
    pub fn has_sound(&self) -> bool {
        self.score.as_ref().is_some_and(Score::has_sound)
    }

    /// What the project asks for and the mix leaves out, for as long as it can't do everything.
    pub fn missing(&self) -> Vec<Missing> {
        self.score.as_ref().map_or_else(Vec::new, Score::missing)
    }

    /// The next block. Silence past the end. A source that fails is silent and reported once.
    pub fn read(&mut self, into: &mut Block) {
        *into = [[0.0; 2]; BLOCK];
        self.levels.values_mut().for_each(|level| *level = [0.0; 2]);
        let Some(score) = self.score.take() else {
            return;
        };
        let block = self.position..self.position + BLOCK as u64;
        for stretch in score.stretches(block.clone()) {
            self.add_stretch(&score, stretch);
        }
        self.sum_up(&score, into);
        self.position = block.end;
        self.open_ahead(&score);
        self.close_passed();
        self.score = Some(score);
    }

    pub fn take_errors(&mut self) -> Vec<(Id, MediaError)> {
        std::mem::take(&mut self.errors)
    }

    /// Loudest sample of the last block, per track id, after its fader.
    pub fn levels(&self) -> &HashMap<Id, [f32; 2]> {
        &self.levels
    }

    /// Adds what is heard over a stretch, in which the same items are heard all the time, to the
    /// sums of their tracks.
    fn add_stretch(&mut self, score: &Score, stretch: Range<u64>) {
        let begin = score.heard(stretch.start);
        let end = score.heard(stretch.end - 1);
        for audible in &begin {
            self.open_voice(score, &audible.item);
        }
        for audible in &begin {
            let last = end.iter().find(|other| other.item.id == audible.item.id);
            let last = last.map_or(0.0, |last| last.gain);
            self.add_item(score, audible, last, &stretch);
        }
    }

    fn add_item(&mut self, score: &Score, first: &Audible, last: f64, stretch: &Range<u64>) {
        let tracks = &score.project().tracks;
        let track = tracks.iter().position(|track| track.id == first.track.id);
        let voice = self.voices.get_mut(&first.item.id);
        let (Some(track), Some(Some(voice))) = (track, voice) else {
            return;
        };
        let sum = self
            .sums
            .entry(track)
            .or_insert_with(|| Box::new([[0.0; 2]; BLOCK]));
        let at = (stretch.start - self.position) as usize;
        let count = (stretch.end - stretch.start) as usize;
        let ramp = Ramp::new(first.gain, last, count);
        if let Err(error) = voice.add(stretch.start, ramp, &mut sum[at..at + count]) {
            self.fail(&first.item, error);
        }
    }

    /// Track by track: the sum, its effects, the pan, and all of it at the master volume. The
    /// effects of lane 1c go before the pan, so they hear the track at the level of its fader.
    fn sum_up(&mut self, score: &Score, into: &mut Block) {
        let project = score.project();
        let master = master_gain(project) as f32;
        for (track, sum) in std::mem::take(&mut self.sums) {
            let track = &project.tracks[track];
            let pan = pan_gains(track_pan(track)).map(|side| side as f32);
            let mut peak = [0.0_f32; 2];
            for (out, sample) in into.iter_mut().zip(sum.iter()) {
                for side in 0..2 {
                    let sample = sample[side] * pan[side];
                    peak[side] = peak[side].max(sample.abs());
                    out[side] += sample * master;
                }
            }
            self.levels.insert(track.id.clone(), peak);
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
                self.open_voice(score, &audible.item);
                return;
            }
        }
        let position = self.position;
        let mut voices = self
            .voices
            .iter()
            .filter_map(|(id, voice)| Some((id, voice.as_ref()?)));
        let wanting = voices.find(|(_, voice)| voice.wants_next_pass(position));
        if let Some(id) = wanting.map(|(id, _)| id.clone()) {
            self.open_next_pass(score, &id);
        }
    }

    fn open_next_pass(&mut self, score: &Score, id: &Id) {
        let items = score.project().tracks.iter().flat_map(|track| &track.items);
        let Some(item) = items.into_iter().find(|item| item.id == *id) else {
            return;
        };
        let Some(Some(voice)) = self.voices.get(id) else {
            return;
        };
        let passage = *voice.passage();
        let opened = self.open_reader(score.tape(item), |rate| passage.place(0.0, rate));
        if let (Ok(Some(reader)), Some(Some(voice))) = (opened, self.voices.get_mut(id)) {
            voice.set_next_pass(reader);
        }
    }

    fn open_voice(&mut self, score: &Score, item: &Item) {
        if self.voices.contains_key(&item.id) {
            return;
        }
        let Some(passage) = score.passage(item) else {
            return;
        };
        let opened = self.voice(score.tape(item), passage);
        let voice = opened.unwrap_or_else(|error| {
            self.report(item, error);
            None
        });
        self.voices.insert(item.id.clone(), voice);
    }

    fn voice(&mut self, tape: Option<Tape>, passage: Passage) -> Result<Option<Voice>, MediaError> {
        let moment = passage.moment(self.position.max(passage.start));
        let is_kept = passage.keeps_its_loop();
        let from = if is_kept { 0.0 } else { moment };
        let place = |rate: u32| passage.place(from, rate);
        let spare = self.take_spare(tape.as_ref(), is_kept, &place);
        let reader = match spare {
            Some(reader) => reader,
            None => match self.open_reader(tape, place)? {
                Some(reader) if is_kept => reader.keeping_everything(),
                Some(reader) => reader,
                None => return Ok(None),
            },
        };
        let step = passage.step(reader.rate());
        let sinc = (step != 1.0).then(|| self.sinc(step));
        Ok(Some(Voice::new(passage, reader, sinc)))
    }

    fn take_spare(
        &mut self,
        tape: Option<&Tape>,
        is_kept: bool,
        place: &dyn Fn(u32) -> i64,
    ) -> Option<Reader> {
        let fits = |(spare, reader): &(Tape, Reader)| {
            Some(spare) == tape
                && reader.keeps_everything() == is_kept
                && reader.is_near(place(reader.rate()))
        };
        let found = self.spare.iter().position(fits)?;
        Some(self.spare.swap_remove(found).1)
    }

    /// `place` is where to start, by the file's rate.
    fn open_reader(
        &self,
        tape: Option<Tape>,
        place: impl Fn(u32) -> i64,
    ) -> Result<Option<Reader>, MediaError> {
        let Some(tape) = tape else {
            return Ok(None);
        };
        let source = (self.open)(&tape.media, tape.reversed)?;
        Ok(source.map(|source| {
            let from = place(source.info().rate);
            Reader::new(source, from)
        }))
    }

    fn sinc(&mut self, step: f64) -> Arc<Sinc> {
        let sinc = self.sincs.entry(step.to_bits());
        Arc::clone(sinc.or_insert_with(|| Arc::new(Sinc::new(step))))
    }

    fn fail(&mut self, item: &Item, error: MediaError) {
        self.report(item, error);
        self.voices.insert(item.id.clone(), None);
    }

    fn report(&mut self, item: &Item, error: MediaError) {
        let media = item.media.clone().unwrap_or_default();
        if self.reported.insert(media.clone()) {
            self.errors.push((media, error));
        }
    }

    fn set_voices_aside(&mut self) {
        let Some(score) = &self.score else {
            return;
        };
        let items = score.project().tracks.iter().flat_map(|track| &track.items);
        for item in items {
            let Some(Some(voice)) = self.voices.remove(&item.id) else {
                continue;
            };
            if let Some(tape) = score.tape(item) {
                self.spare.push((tape, voice.into_reader()));
            }
        }
        self.voices.clear();
    }

    fn close_passed(&mut self) {
        let position = self.position;
        self.voices.retain(|_, voice| {
            let end = voice.as_ref().map(|voice| voice.passage().end);
            end.is_none_or(|end| end + BEHIND > position)
        });
        if position > self.spare_until {
            self.spare.clear();
        }
    }
}
