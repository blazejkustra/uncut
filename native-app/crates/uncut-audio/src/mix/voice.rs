use std::sync::Arc;

use uncut_media::MediaError;

use super::reader::Reader;
use crate::RATE;
use crate::sinc::Sinc;

/// Longer loops are decoded again for each pass, shorter ones stay in memory. In seconds.
const LONGEST_KEPT_LOOP: f64 = 30.0;
/// How long before the end of a pass the next one is opened, in samples.
const NEXT_PASS_AHEAD: f64 = RATE as f64;
/// In seconds.
const SHORTEST_TURN: f64 = 5.0;

/// Which moment of its media an item plays when. Moments of the media are in samples at 48 kHz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passage {
    /// The first sample of the project it's heard at, and the first it isn't any more.
    pub start: u64,
    pub end: u64,
    /// The moment heard at `start`.
    pub origin: f64,
    pub speed: f64,
    /// The length of a pass of a looped item.
    pub pass: Option<f64>,
}

impl Passage {
    pub fn moment(&self, sample: u64) -> f64 {
        let moment = self.origin + (sample - self.start) as f64 * self.speed;
        self.pass.map_or(moment, |pass| moment % pass)
    }

    /// How many samples in a row it plays on from a moment without going back.
    fn run(&self, moment: f64, count: usize) -> usize {
        let left = self
            .pass
            .map_or(f64::INFINITY, |pass| (pass - moment) / self.speed);
        count.min(left.ceil().max(1.0) as usize)
    }

    /// Samples of a file it plays for each one of the project.
    pub fn step(&self, rate: u32) -> f64 {
        self.speed * f64::from(rate) / f64::from(RATE)
    }

    /// The first sample of a file that has a part in what is heard at a moment.
    pub fn place(&self, moment: f64, rate: u32) -> i64 {
        let step = self.step(rate);
        let place = (moment * f64::from(rate) / f64::from(RATE)).floor() as i64;
        if step == 1.0 {
            place
        } else {
            place - Sinc::reach_of(step) as i64
        }
    }

    pub fn keeps_its_loop(&self) -> bool {
        let longest = LONGEST_KEPT_LOOP * f64::from(RATE);
        self.pass.is_some_and(|pass| pass <= longest)
    }
}

/// An item that sounds.
#[derive(Debug)]
pub struct Voice {
    passage: Passage,
    reader: Reader,
    next_pass: Option<Reader>,
    /// None when the file's samples are played as they are.
    sinc: Option<Arc<Sinc>>,
}

impl Voice {
    pub fn new(passage: Passage, reader: Reader, sinc: Option<Arc<Sinc>>) -> Self {
        Self {
            passage,
            reader,
            next_pass: None,
            sinc,
        }
    }

    pub fn into_reader(self) -> Reader {
        self.reader
    }

    pub fn passage(&self) -> &Passage {
        &self.passage
    }

    /// Whether the next pass of its loop has to be opened now, to be there in time.
    pub fn wants_next_pass(&self, sample: u64) -> bool {
        let Some(pass) = self
            .passage
            .pass
            .filter(|_| !self.reader.keeps_everything())
        else {
            return false;
        };
        let is_playing = (self.passage.start..self.passage.end).contains(&sample);
        let left = || (pass - self.passage.moment(sample)) / self.passage.speed;
        self.next_pass.is_none() && is_playing && left() < NEXT_PASS_AHEAD
    }

    pub fn set_next_pass(&mut self, reader: Reader) {
        self.next_pass = Some(reader);
    }

    /// Adds what it plays from a sample of the project on.
    pub fn add(
        &mut self,
        sample: u64,
        gain: Ramp,
        into: &mut [[f32; 2]],
    ) -> Result<(), MediaError> {
        let mut done = 0;
        while done < into.len() {
            let moment = self.passage.moment(sample + done as u64);
            let count = self.passage.run(moment, into.len() - done);
            self.turn_back(moment);
            let part = &mut into[done..done + count];
            let gain = gain.after(done);
            match self.sinc.clone() {
                None => self.add_as_is(moment as i64, gain, part)?,
                Some(sinc) => self.add_between(&sinc, moment, gain, part)?,
            }
            done += count;
        }
        Ok(())
    }

    fn add_as_is(
        &mut self,
        place: i64,
        gain: Ramp,
        into: &mut [[f32; 2]],
    ) -> Result<(), MediaError> {
        let sound = self.reader.read(place, into.len())?;
        for (k, (out, sample)) in into.iter_mut().zip(sound).enumerate() {
            add_scaled(out, *sample, gain.at(k));
        }
        Ok(())
    }

    fn add_between(
        &mut self,
        sinc: &Sinc,
        moment: f64,
        gain: Ramp,
        into: &mut [[f32; 2]],
    ) -> Result<(), MediaError> {
        let scale = f64::from(self.reader.rate()) / f64::from(RATE);
        let place = |k: usize| (moment + k as f64 * self.passage.speed) * scale;
        let (before, after) = (sinc.reach() as i64 - 1, sinc.reach() as i64 + 1);
        let begin = place(0).floor() as i64 - before;
        let end = place(into.len() - 1).floor() as i64 + after;
        let sound = self.reader.read(begin, (end - begin) as usize)?;
        for (k, out) in into.iter_mut().enumerate() {
            let place = place(k);
            let whole = place.floor();
            let around = (whole as i64 - before - begin) as usize;
            add_scaled(out, sinc.at(&sound[around..], place - whole), gain.at(k));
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

/// A gain that goes straight from the first sample of a stretch to its last.
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    first: f64,
    slope: f64,
}

impl Ramp {
    pub fn new(first: f64, last: f64, count: usize) -> Self {
        let slope = (last - first) / (count.max(2) - 1) as f64;
        Self { first, slope }
    }

    fn at(&self, k: usize) -> f32 {
        (self.first + self.slope * k as f64) as f32
    }

    fn after(&self, count: usize) -> Self {
        Self {
            first: self.first + self.slope * count as f64,
            slope: self.slope,
        }
    }
}

fn add_scaled(out: &mut [f32; 2], sample: [f32; 2], gain: f32) {
    out[0] += sample[0] * gain;
    out[1] += sample[1] * gain;
}
