use std::sync::Arc;

use uncut_media::MediaError;

use super::reader::Reader;
use crate::RATE;
use crate::sinc::Sinc;

/// How long before the end of a pass the next one is opened, in samples of a file at 48 kHz.
const NEXT_PASS_AHEAD: f64 = RATE as f64;
/// In seconds.
const SHORTEST_TURN: f64 = 5.0;

/// A sound in a file, read at a steady speed. Its samples are counted from where it begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reel {
    pub origin: f64,
    pub speed: f64,
    pub pass: Option<f64>,
}

impl Reel {
    pub fn moment(&self, sample: i64) -> f64 {
        let moment = self.origin + sample as f64 * self.speed;
        self.pass.map_or(moment, |pass| moment % pass)
    }

    /// How many samples in a row it plays on from a moment without going back.
    pub fn run(&self, moment: f64, count: usize) -> usize {
        let left = self
            .pass
            .map_or(f64::INFINITY, |pass| (pass - moment) / self.speed);
        count.min(left.ceil().max(1.0) as usize)
    }

    /// Samples of a file it plays for each one of its own.
    pub fn step(&self, rate: u32) -> f64 {
        self.speed * f64::from(rate) / f64::from(RATE)
    }
}

/// Reads a reel.
#[derive(Debug)]
pub struct Line {
    reel: Reel,
    reader: Reader,
    next_pass: Option<Reader>,
    /// None when the file's samples are played as they are.
    sinc: Option<Arc<Sinc>>,
    /// The sample after the last one read.
    position: i64,
}

impl Line {
    pub fn new(reel: Reel, reader: Reader, sinc: Option<Arc<Sinc>>) -> Self {
        Self {
            reel,
            reader,
            next_pass: None,
            sinc,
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
            left < NEXT_PASS_AHEAD * self.reel.speed.max(1.0)
        };
        self.next_pass.is_none() && pass.is_some_and(is_near)
    }

    pub fn set_next_pass(&mut self, reader: Reader) {
        self.next_pass = Some(reader);
    }

    /// The first sample of a file that has a part in what is heard at a moment.
    pub fn first_place(reel: &Reel, moment: f64, rate: u32) -> i64 {
        let step = reel.step(rate);
        let place = (moment * f64::from(rate) / f64::from(RATE)).floor() as i64;
        if step == 1.0 {
            place
        } else {
            place - Sinc::reach_of(step) as i64
        }
    }

    pub fn read(&mut self, from: i64, into: &mut [[f32; 2]]) -> Result<(), MediaError> {
        let mut done = 0;
        while done < into.len() {
            let moment = self.reel.moment(from + done as i64);
            let count = self.reel.run(moment, into.len() - done);
            self.turn_back(moment);
            let part = &mut into[done..done + count];
            match self.sinc.clone() {
                None => part.copy_from_slice(self.reader.read(moment as i64, count)?),
                Some(sinc) => self.read_between(&sinc, moment, part)?,
            }
            done += count;
        }
        self.position = from + into.len() as i64;
        Ok(())
    }

    fn read_between(
        &mut self,
        sinc: &Sinc,
        moment: f64,
        into: &mut [[f32; 2]],
    ) -> Result<(), MediaError> {
        let scale = f64::from(self.reader.rate()) / f64::from(RATE);
        let speed = self.reel.speed;
        let place = |k: usize| (moment + k as f64 * speed) * scale;
        let (before, after) = (sinc.reach() as i64 - 1, sinc.reach() as i64 + 1);
        let begin = place(0).floor() as i64 - before;
        let end = place(into.len() - 1).floor() as i64 + after;
        let sound = self.reader.read(begin, (end - begin) as usize)?;
        for (k, out) in into.iter_mut().enumerate() {
            let place = place(k);
            let whole = place.floor();
            let around = (whole as i64 - before - begin) as usize;
            *out = sinc.at(&sound[around..], place - whole);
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
