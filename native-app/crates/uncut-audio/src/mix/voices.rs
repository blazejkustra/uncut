use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use uncut_media::MediaError;
use uncut_model::{Id, Item};

use super::backwards::Backwards;
use super::line::{Line, Reel, Resampler};
use super::reader::Reader;
use super::score::Score;
use super::voice::{Passage, Ramp, Voice};
use super::{OpenSound, Tape, Way};
use crate::RATE;
use crate::pace::Pace;
use crate::sinc::Sinc;

/// How long a sound that isn't heard any more stays open, in samples. An edit while playing goes
/// back a little, and a cut clip goes on in the same file.
const BEHIND: u64 = RATE as u64 / 2;

/// The sounds that play and the files they are read from.
pub struct Voices {
    open: OpenSound,
    /// By item. None for one that can't be read.
    by_item: HashMap<Id, Option<Voice>>,
    /// Open files no item asks for since an edit or a seek, until a sample.
    spare: Vec<(Tape, Reader)>,
    spare_until: u64,
    sincs: HashMap<u64, Arc<Sinc>>,
    errors: Vec<(Id, MediaError)>,
    /// The media whose error has been told.
    reported: HashSet<Id>,
}

impl Voices {
    pub fn new(open: OpenSound) -> Self {
        Self {
            open,
            by_item: HashMap::new(),
            spare: Vec::new(),
            spare_until: 0,
            sincs: HashMap::new(),
            errors: Vec::new(),
            reported: HashSet::new(),
        }
    }

    pub fn close(&mut self) {
        self.by_item.clear();
        self.spare.clear();
    }

    pub fn take_errors(&mut self) -> Vec<(Id, MediaError)> {
        std::mem::take(&mut self.errors)
    }

    /// Stops them all. Their files stay open for those that play from `sample` on.
    pub fn set_aside(&mut self, score: &Score, sample: u64) {
        let items = score.project().tracks.iter().flat_map(|track| &track.items);
        for item in items {
            let Some(Some(voice)) = self.by_item.remove(&item.id) else {
                continue;
            };
            if let Some(tape) = score.tape(item) {
                self.spare.push((tape, voice.into_line().into_reader()));
            }
        }
        self.by_item.clear();
        self.spare_until = sample + BEHIND;
    }

    pub fn close_passed(&mut self, sample: u64) {
        self.by_item.retain(|_, voice| {
            let end = voice.as_ref().map(|voice| voice.passage().end);
            end.is_none_or(|end| end + BEHIND > sample)
        });
        if sample > self.spare_until {
            self.spare.clear();
        }
    }

    /// Adds what an item plays from a sample of the project on.
    pub fn add(&mut self, item: &Item, sample: u64, gain: Ramp, into: &mut [[f32; 2]]) {
        let Some(Some(voice)) = self.by_item.get_mut(&item.id) else {
            return;
        };
        if let Err(error) = voice.add(sample, gain, into) {
            self.report(item, error);
            self.by_item.insert(item.id.clone(), None);
        }
    }

    /// Gets an item ready to play from a sample of the project on.
    pub fn open(&mut self, score: &Score, item: &Item, sample: u64) {
        if self.by_item.contains_key(&item.id) {
            return;
        }
        let Some(passage) = score.passage(item) else {
            return;
        };
        let opened = self.voice(score.tape(item), passage, sample);
        let voice = opened.unwrap_or_else(|error| {
            self.report(item, error);
            None
        });
        self.by_item.insert(item.id.clone(), voice);
    }

    /// Opens the next pass of a loop that is about to go back to its beginning.
    pub fn open_next_pass(&mut self, score: &Score, sample: u64) {
        let mut voices = self
            .by_item
            .iter()
            .filter_map(|(id, voice)| Some((id, voice.as_ref()?)));
        let wanting = voices.find(|(_, voice)| voice.wants_next_pass(sample));
        let Some((id, voice)) = wanting.map(|(id, voice)| (id.clone(), voice)) else {
            return;
        };
        let mut items = score.project().tracks.iter().flat_map(|track| &track.items);
        let Some(item) = items.find(|item| item.id == id) else {
            return;
        };
        let reel = voice.passage().reel();
        let opened = self.reader(score.tape(item), |rate| Line::first_place(&reel, 0.0, rate));
        if let (Ok(Some(reader)), Some(Some(voice))) = (opened, self.by_item.get_mut(&id)) {
            voice.line().set_next_pass(reader);
        }
    }

    fn voice(
        &mut self,
        tape: Option<Tape>,
        passage: Passage,
        sample: u64,
    ) -> Result<Option<Voice>, MediaError> {
        let reel = passage.reel();
        let is_kept = passage.keeps_its_loop();
        let from = if is_kept {
            0.0
        } else {
            reel.moment(passage.first_needed(sample))
        };
        let place = |rate: u32| Line::first_place(&reel, from, rate);
        let reader = match self.take_spare(tape.as_ref(), is_kept, &place) {
            Some(reader) => Some(reader),
            None => self.reader(tape, place)?,
        };
        let Some(reader) = reader else {
            return Ok(None);
        };
        let reader = if is_kept {
            reader.keeping_everything()
        } else {
            reader.keeping_for(passage.pace.fastest())
        };
        let resampler = self.resampler(&reel, reader.rate());
        Ok(Some(Voice::new(
            passage,
            Line::new(reel, reader, resampler),
        )))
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
    fn reader(
        &self,
        tape: Option<Tape>,
        place: impl Fn(u32) -> i64,
    ) -> Result<Option<Reader>, MediaError> {
        let Some(tape) = tape else {
            return Ok(None);
        };
        let copy = match tape.way {
            Way::Copy(range) => Some(range),
            Way::Forwards | Way::Backwards(_) => None,
        };
        let source = (self.open)(&tape.media, copy)?;
        Ok(source.map(|source| {
            let from = place(source.info().rate);
            match tape.way {
                Way::Backwards(seconds) => {
                    Reader::of_parts(Box::new(Backwards::new(source, seconds)), from)
                }
                Way::Forwards | Way::Copy(_) => Reader::new(source, from),
            }
        }))
    }

    /// None when the file's samples are played as they are.
    fn resampler(&mut self, reel: &Reel, rate: u32) -> Option<Resampler> {
        match &reel.pace {
            Pace::Steady(_) => {
                let step = reel.fastest_step(rate);
                (step != 1.0).then(|| Resampler::steady(self.sinc(step)))
            }
            Pace::Ramp(_) => {
                let steps = Resampler::steps_up_to(reel.fastest_step(rate));
                Some(Resampler::new(steps.map(|step| self.sinc(step)).collect()))
            }
        }
    }

    fn sinc(&mut self, step: f64) -> Arc<Sinc> {
        let sinc = self.sincs.entry(step.to_bits());
        Arc::clone(sinc.or_insert_with(|| Arc::new(Sinc::new(step))))
    }

    fn report(&mut self, item: &Item, error: MediaError) {
        let media = item.media.clone().unwrap_or_default();
        if self.reported.insert(media.clone()) {
            self.errors.push((media, error));
        }
    }
}
