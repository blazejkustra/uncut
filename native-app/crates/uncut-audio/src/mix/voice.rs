use uncut_media::MediaError;

use super::line::{Line, Reel};
use crate::pace::Pace;
use crate::stretch::Stretch;
use crate::{BLOCK, RATE};

/// Longer loops are decoded again for each pass, shorter ones stay in memory. In seconds.
const LONGEST_KEPT_LOOP: f64 = 30.0;
/// Samples between two moments that count as the same. Frames don't begin on whole samples.
const SAME_MOMENT: f64 = 2.0;
/// Two speeds that count as the same. A ramp is cut at a whole frame of the media.
const SAME_SPEED: f64 = 0.01;
/// A cut in a sound is a click without this short fade, of 3 ms.
const CUT_FADE: u64 = 3 * RATE as u64 / 1000;

/// Which moment of its media an item plays when. Moments of the media are in samples at 48 kHz.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    /// The first sample of the project it's heard at, and the first it isn't any more.
    pub start: u64,
    pub end: u64,
    /// The moment heard at `start`.
    pub origin: f64,
    pub pace: Pace,
    /// Another speed doesn't change its pitch.
    pub keeps_pitch: bool,
    /// The length of a pass of a looped item.
    pub pass: Option<f64>,
    /// Whether the sound was cut where it starts and where it ends.
    pub is_cut: (bool, bool),
}

impl Passage {
    pub fn is_stretched(&self) -> bool {
        let is_as_recorded =
            matches!(self.pace, Pace::Steady(speed) if (speed - 1.0).abs() <= 1e-9);
        self.keeps_pitch && !is_as_recorded
    }

    pub fn keeps_its_loop(&self) -> bool {
        let longest = LONGEST_KEPT_LOOP * f64::from(RATE);
        self.pass.is_some_and(|pass| pass <= longest)
    }

    /// Whether the next one plays on where this one ends, as after a split.
    pub fn goes_on_as(&self, next: &Self) -> bool {
        let count = (self.end - self.start) as f64;
        let last = self.origin + self.pace.at(count);
        let (speed, next_speed) = (self.pace.speed_at(count), next.pace.speed_at(0.0));
        self.end == next.start
            && (speed - next_speed).abs() < SAME_SPEED
            && (last - next.origin).abs() < SAME_MOMENT * speed
    }

    /// How loud a cut lets a sample of the project be.
    fn cut_gain(&self, sample: u64) -> f32 {
        let (is_start_cut, is_end_cut) = self.is_cut;
        let risen = if is_start_cut {
            sample - self.start + 1
        } else {
            CUT_FADE
        };
        let left = if is_end_cut {
            self.end.saturating_sub(sample)
        } else {
            CUT_FADE
        };
        risen.min(left).min(CUT_FADE) as f32 / CUT_FADE as f32
    }

    /// Its sound as it is read from the file: at its speed, or as recorded when a stretch makes
    /// the speed.
    pub fn reel(&self) -> Reel {
        Reel {
            origin: self.origin,
            pace: if self.is_stretched() {
                Pace::Steady(1.0)
            } else {
                self.pace.clone()
            },
            pass: self.pass,
        }
    }

    /// The first sample of its reel that is needed to play from a sample of the project on.
    pub fn first_needed(&self, sample: u64) -> i64 {
        let played = sample.saturating_sub(self.start) as i64;
        if self.is_stretched() {
            Stretch::first_place(&self.pace, played)
        } else {
            played
        }
    }
}

/// An item that sounds.
#[derive(Debug)]
pub struct Voice {
    passage: Passage,
    line: Line,
    stretch: Option<Stretch>,
}

impl Voice {
    pub fn new(passage: Passage, line: Line) -> Self {
        Self {
            stretch: passage.is_stretched().then(|| Stretch::new(&passage.pace)),
            passage,
            line,
        }
    }

    pub fn into_line(self) -> Line {
        self.line
    }

    pub fn line(&mut self) -> &mut Line {
        &mut self.line
    }

    pub fn passage(&self) -> &Passage {
        &self.passage
    }

    /// Whether the next pass of its loop has to be opened now, to be there in time.
    pub fn wants_next_pass(&self, sample: u64) -> bool {
        let is_playing = (self.passage.start..self.passage.end).contains(&sample);
        is_playing && self.line.wants_next_pass()
    }

    /// Adds what it plays from a sample of the project on.
    pub fn add(
        &mut self,
        sample: u64,
        gain: Ramp,
        into: &mut [[f32; 2]],
    ) -> Result<(), MediaError> {
        let played = (sample - self.passage.start) as i64;
        let mut sound = [[0.0; 2]; BLOCK];
        let sound = &mut sound[..into.len()];
        match &mut self.stretch {
            Some(stretch) => {
                let line = &mut self.line;
                stretch.read(played, sound, &mut |from, into| line.read(from, into))?;
            }
            None => self.line.read(played, sound)?,
        }
        for (k, (out, heard)) in into.iter_mut().zip(sound).enumerate() {
            let gain = gain.at(k) * self.passage.cut_gain(sample + k as u64);
            out[0] += heard[0] * gain;
            out[1] += heard[1] * gain;
        }
        Ok(())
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
}
