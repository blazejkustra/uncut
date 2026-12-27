use std::sync::Arc;

use uncut_media::MediaError;

use super::reader::Reader;
use crate::RATE;
use crate::pace::Pace;
use crate::sinc::Sinc;

/// How long before the end of a pass the next one is opened, in samples of a file at 48 kHz.
const NEXT_PASS_AHEAD: f64 = RATE as f64;
/// In seconds.
const SHORTEST_TURN: f64 = 5.0;
/// How finely a ramp follows its speed in what it keeps of the treble.
const SINCS_PER_OCTAVE: f64 = 4.0;

/// A sound in a file, read at its speed. Its samples are counted from where it begins.
#[derive(Clone, Debug, PartialEq)]
pub struct Reel {
    pub origin: f64,
    pub pace: Pace,
    /// Only one with a steady speed goes round.
    pub pass: Option<f64>,
}

impl Reel {
    pub fn moment(&self, sample: i64) -> f64 {
        let moment = self.origin + self.pace.at(sample as f64);
        self.pass.map_or(moment, |pass| moment % pass)
    }

    /// How many samples in a row it plays on from a moment without going back.
    pub fn run(&self, moment: f64, count: usize) -> usize {
        let left = self
            .pass
            .map_or(f64::INFINITY, |pass| (pass - moment) / self.pace.fastest());
        count.min(left.ceil().max(1.0) as usize)
    }

    /// The most samples of a file it plays for each one of its own.
    pub fn fastest_step(&self, rate: u32) -> f64 {
        self.pace.fastest() * f64::from(rate) / f64::from(RATE)
    }

    /// Where it is some samples after `from`, which plays `moment`.
    fn after(&self, moment: f64, from: i64, samples: usize) -> f64 {
        match &self.pace {
            Pace::Steady(speed) => moment + samples as f64 * speed,
            Pace::Ramp(_) => self.moment(from + samples as i64),
        }
    }
}

/// Reads between the samples of a file, each time with what suits the speed.
#[derive(Debug)]
pub struct Resampler {
    /// For ever longer steps.
    sincs: Vec<Arc<Sinc>>,
}

impl Resampler {
    pub fn new(sincs: Vec<Arc<Sinc>>) -> Self {
        Self { sincs }
    }

    pub fn steady(sinc: Arc<Sinc>) -> Self {
        Self { sincs: vec![sinc] }
    }

    /// The steps that a ramp up to `fastest` needs a sinc for.
    pub fn steps_up_to(fastest: f64) -> impl Iterator<Item = f64> {
        (0..=Self::place_of(fastest)).map(|place| 2.0_f64.powf(place as f64 / SINCS_PER_OCTAVE))
    }

    fn widest_reach(pace: &Pace, step: f64) -> i64 {
        let widest = match pace {
            Pace::Steady(_) => step,
            Pace::Ramp(_) => Self::steps_up_to(step).last().unwrap_or(step),
        };
        Sinc::reach_of(widest) as i64
    }

    fn place_of(step: f64) -> usize {
        (step.max(1.0).log2() * SINCS_PER_OCTAVE - 1e-9).ceil() as usize
    }

    fn sinc_for(&self, step: f64) -> &Sinc {
        &self.sincs[Self::place_of(step).min(self.sincs.len() - 1)]
    }

    fn reach(&self) -> i64 {
        self.sincs.last().map_or(0, |sinc| sinc.reach() as i64)
    }
}

/// Reads a reel.
#[derive(Debug)]
pub struct Line {
    reel: Reel,
    reader: Reader,
    next_pass: Option<Reader>,
    /// None when the file's samples are played as they are.
    resampler: Option<Resampler>,
    /// The sample after the last one read.
    position: i64,
}

impl Line {
    pub fn new(reel: Reel, reader: Reader, resampler: Option<Resampler>) -> Self {
        Self {
            reel,
            reader,
            next_pass: None,
            resampler,
            position: 0,
        }
    }

    pub fn into_reader(self) -> Reader {
        self.reader
    }

    pub fn wants_next_pass(&self) -> bool {
        let pass = self.reel.pass.filter(|_| !self.reader.keeps_everything());
        let is_near = |pass| {
            let left = pass - self.reel.moment(self.position);
            left < NEXT_PASS_AHEAD * self.reel.pace.fastest().max(1.0)
        };
        self.next_pass.is_none() && pass.is_some_and(is_near)
    }

    pub fn set_next_pass(&mut self, reader: Reader) {
        self.next_pass = Some(reader);
    }

    /// The first sample of a file that has a part in what is heard at a moment.
    pub fn first_place(reel: &Reel, moment: f64, rate: u32) -> i64 {
        let step = reel.fastest_step(rate);
        let place = (moment * f64::from(rate) / f64::from(RATE)).floor() as i64;
        if step == 1.0 && matches!(reel.pace, Pace::Steady(_)) {
            place
        } else {
            place - Resampler::widest_reach(&reel.pace, step)
        }
    }

    pub fn read(&mut self, from: i64, into: &mut [[f32; 2]]) -> Result<(), MediaError> {
        let mut done = 0;
        while done < into.len() {
            let at = from + done as i64;
            let moment = self.reel.moment(at);
            let count = self.reel.run(moment, into.len() - done);
            self.turn_back(moment);
            let part = &mut into[done..done + count];
            if self.resampler.is_none() {
                part.copy_from_slice(self.reader.read(moment as i64, count)?);
            } else {
                self.read_between(at, moment, part)?;
            }
            done += count;
        }
        self.position = from + into.len() as i64;
        Ok(())
    }

    fn read_between(
        &mut self,
        from: i64,
        moment: f64,
        into: &mut [[f32; 2]],
    ) -> Result<(), MediaError> {
        let Some(resampler) = &self.resampler else {
            return Ok(());
        };
        let reel = &self.reel;
        let scale = f64::from(self.reader.rate()) / f64::from(RATE);
        let place = |k: usize| reel.after(moment, from, k) * scale;
        let begin = place(0).floor() as i64 - (resampler.reach() - 1);
        let end = place(into.len() - 1).floor() as i64 + resampler.reach() + 1;
        let sound = self.reader.read(begin, (end - begin) as usize)?;
        for (k, out) in into.iter_mut().enumerate() {
            let place = place(k);
            let whole = place.floor();
            let step = reel.pace.speed_at((from + k as i64) as f64) * scale;
            let sinc = resampler.sinc_for(step);
            let around = whole as i64 - (sinc.reach() as i64 - 1) - begin;
            *out = sinc.at(&sound[around as usize..], place - whole);
        }
        Ok(())
    }

    /// Goes over to the reader of the next pass once the loop is back at its beginning. An edit
    /// also goes back, but never this far.
    fn turn_back(&mut self, moment: f64) {
        let rate = f64::from(self.reader.rate());
        let place = (moment / f64::from(RATE) + SHORTEST_TURN) * rate;
        if place < self.reader.last_read() as f64
            && let Some(next) = self.next_pass.take()
        {
            self.reader = next;
        }
    }
}
