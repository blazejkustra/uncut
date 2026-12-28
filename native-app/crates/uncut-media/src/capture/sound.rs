use super::Timing;

pub const SOUND_RATE: u32 = 48_000;

/// A device's clock runs a little faster or slower than the computer's. Up to this far it's left
/// alone.
const SLACK: i64 = SOUND_RATE as i64 / 1000;
/// A sound further than this from its place has a hole before it, or was there already. macOS sends
/// its own sound in pieces of 20 ms, and one that is missing counts however the clocks differ.
const HOLE: i64 = SOUND_RATE as i64 / 50 - 2 * SLACK;
/// One sample in this many is left out or said twice until the sound is back in its place.
const NUDGE_EVERY: usize = 480;

/// What comes next in the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Silence(u64),
    Samples(Vec<[f32; 2]>),
}

/// Puts the sound of a device where it belongs in the take, whatever its clock says.
#[derive(Default)]
pub struct SoundLine {
    written: u64,
}

impl SoundLine {
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Samples whose first was heard at `at` of the computer's clock.
    pub fn place(&mut self, at: f64, samples: &[[f32; 2]], timing: &Timing) -> Vec<Piece> {
        let rate = f64::from(SOUND_RATE);
        let to = at + samples.len() as f64 / rate;
        let mut pieces = Vec::new();
        for (from, length, place) in timing.parts_of(at, to) {
            let first = ((from - at) * rate).round() as usize;
            let count = (length * rate).round() as usize;
            let last = (first + count).min(samples.len());
            if first < last {
                let place = (place * rate).round() as i64;
                self.put(place, &samples[first..last], &mut pieces);
            }
        }
        pieces
    }

    /// What is missing until the take has `seconds`, and nothing beyond them.
    pub fn end(&mut self, seconds: f64) -> Option<Piece> {
        let end = (seconds * f64::from(SOUND_RATE)).round() as u64;
        let missing = end
            .checked_sub(self.written)
            .filter(|missing| *missing > 0)?;
        self.written = end;
        Some(Piece::Silence(missing))
    }

    fn put(&mut self, place: i64, samples: &[[f32; 2]], pieces: &mut Vec<Piece>) {
        let ahead = place - self.written.cast_signed();
        let placed = if self.written == 0 || ahead.abs() > HOLE {
            if ahead > 0 {
                pieces.push(Piece::Silence(ahead.unsigned_abs()));
                self.written += ahead.unsigned_abs();
            }
            let doubled = usize::try_from(-ahead).unwrap_or_default();
            samples[doubled.min(samples.len())..].to_vec()
        } else {
            nudged(samples, ahead)
        };
        self.written += placed.len() as u64;
        if !placed.is_empty() {
            pieces.push(Piece::Samples(placed));
        }
    }
}

/// `ahead` samples should come before these.
fn nudged(samples: &[[f32; 2]], ahead: i64) -> Vec<[f32; 2]> {
    let mut left = (ahead.abs() - SLACK).max(0);
    if left == 0 {
        return samples.to_vec();
    }
    let mut placed = Vec::with_capacity(samples.len() + samples.len() / NUDGE_EVERY + 1);
    for (index, sample) in samples.iter().enumerate() {
        let is_turn = left > 0 && index % NUDGE_EVERY == NUDGE_EVERY / 2;
        if !is_turn {
            placed.push(*sample);
            continue;
        }
        left -= 1;
        if ahead > 0 {
            placed.extend([*sample, *sample]);
        }
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(pieces: &[Piece]) -> Vec<f32> {
        let mut heard = Vec::new();
        for piece in pieces {
            match piece {
                Piece::Silence(count) => heard.extend(vec![0.0; *count as usize]),
                Piece::Samples(samples) => heard.extend(samples.iter().map(|sample| sample[0])),
            }
        }
        heard
    }

    #[test]
    fn sound_stays_where_it_was_heard_through_a_pause_and_a_hole() {
        let mut timing = Timing::default();
        timing.run(10.0);
        timing.hold(10.5);
        timing.run(20.0);
        let mut line = SoundLine::default();
        let second = vec![[1.0; 2]; SOUND_RATE as usize];
        let early = all(&line.place(9.9, &second, &timing));
        assert_eq!(early.len(), 24_000);
        let after = all(&line.place(20.25, &second, &timing));
        assert_eq!(after.len(), 12_000 + 48_000);
        assert_eq!((after[11_999], after[12_000]), (0.0, 1.0));
        assert_eq!(line.end(2.0), Some(Piece::Silence(12_000)));
        assert_eq!(line.written(), 96_000);
    }

    #[test]
    fn a_lost_piece_becomes_silence_at_once_wherever_the_clock_is_by_then() {
        const PIECE: usize = 960;
        let mut timing = Timing::default();
        timing.run(0.0);
        let samples = vec![[0.5; 2]; PIECE];
        for drift in [-SLACK, 0, SLACK] {
            let mut line = SoundLine::default();
            line.place(0.0, &samples, &timing);
            let after = 2 * PIECE as i64 + drift;
            let at = after as f64 / f64::from(SOUND_RATE);
            let pieces = line.place(at, &samples, &timing);
            let missing = (PIECE as i64 + drift).unsigned_abs();
            assert!(pieces[0] == Piece::Silence(missing), "{drift}");
            assert_eq!(line.written(), after.unsigned_abs() + PIECE as u64);
        }
    }

    #[test]
    fn a_device_with_a_fast_clock_stays_in_time_for_an_hour() {
        let mut timing = Timing::default();
        timing.run(0.0);
        let mut line = SoundLine::default();
        let samples = vec![[0.5; 2]; 480];
        let real = 0.01 * (1.0 - 100e-6);
        for index in 0..360_000 {
            let pieces = line.place(f64::from(index) * real, &samples, &timing);
            assert!(
                !pieces
                    .iter()
                    .any(|piece| matches!(piece, Piece::Silence(_)))
            );
        }
        let off = line.written() as f64 / f64::from(SOUND_RATE) - 360_000.0 * real;
        assert!(off.abs() < 0.002, "{off}");
    }
}
