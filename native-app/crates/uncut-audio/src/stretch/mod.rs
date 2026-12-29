//! Plays a sound faster or slower at its own pitch: pieces of it are laid over each other at
//! another distance, each moved a little to where its waves go on from the last one (WSOLA,
//! Verhelst and Hejna 1993).

mod likeness;

use uncut_media::MediaError;

use likeness::{FARTHEST, Matcher};

use crate::pace::Pace;

/// Samples from the middle of a piece to that of the next one, 21 ms. Pieces are twice as long.
const HOP: usize = 1024;
/// What of the sound before the middle of a piece is held. A piece may lie almost a hop early, and
/// the one after it is compared with the last two hops before the middle it is planned at.
const BEFORE: i64 = 3 * HOP as i64;
/// Slower than this, a piece would sound more than twice, so it is done in two steps.
const SLOWEST: f64 = 0.5;

/// How much later all sound comes at half its speed, in hops, because sudden sounds are heard early
/// there. In the middle of what beeps, clicks and voices would need.
const LATER: f64 = 0.4;

/// Gives samples of the sound from a place on. Places before 0 are never asked for.
pub type Source<'a> = dyn FnMut(i64, &mut [[f32; 2]]) -> Result<(), MediaError> + 'a;

#[derive(Debug)]
pub struct Stretch {
    pace: Pace,
    /// Plays the sound at half its speed or slower for this one, when it has to be slower still.
    before: Option<Box<Stretch>>,
    matcher: Matcher,
    /// The piece whose way over to the next one is in `out`.
    piece: Option<i64>,
    /// The middle of the piece after it, in the sound.
    next: i64,
    out: Vec<[f32; 2]>,
    /// What of the sound is held, and where that begins.
    held: Vec<[f32; 2]>,
    held_from: i64,
}

impl Stretch {
    pub fn new(pace: &Pace) -> Self {
        let steps = steps_of(pace).into_iter();
        let made = steps.fold(None, |before, pace| {
            Some(Self::after(before.map(Box::new), pace))
        });
        made.expect("one step or more")
    }

    fn after(before: Option<Box<Self>>, pace: Pace) -> Self {
        Self {
            pace,
            before,
            matcher: Matcher::default(),
            piece: None,
            next: 0,
            out: vec![[0.0; 2]; HOP],
            held: Vec::new(),
            held_from: 0,
        }
    }

    /// The first place of the sound that is needed to play from a sample on.
    pub fn first_place(pace: &Pace, from: i64) -> i64 {
        let steps = steps_of(pace).into_iter().rev();
        steps.fold(from, |from, pace| {
            let piece = (from / HOP as i64 - 1).max(0);
            (middle_of(piece, &pace) - BEFORE).max(0)
        })
    }

    /// The samples from `from` on. Reading on from the last ones is cheap.
    pub fn read(
        &mut self,
        from: i64,
        into: &mut [[f32; 2]],
        source: &mut Source,
    ) -> Result<(), MediaError> {
        let mut done = 0;
        while done < into.len() {
            let at = from + done as i64;
            self.go_to(at / HOP as i64, source)?;
            let ready = &self.out[(at % HOP as i64) as usize..];
            let count = ready.len().min(into.len() - done);
            into[done..done + count].copy_from_slice(&ready[..count]);
            done += count;
        }
        Ok(())
    }

    fn go_to(&mut self, piece: i64, source: &mut Source) -> Result<(), MediaError> {
        if self.piece == Some(piece) {
            return Ok(());
        }
        if self.piece.is_none_or(|last| last + 1 != piece) {
            self.held.clear();
            let first = (piece - 1).max(0);
            self.next = middle_of(first, &self.pace);
            if first < piece {
                self.go_over(first, source)?;
            }
        }
        self.go_over(piece, source)
    }

    /// From a piece, whose middle is `next`, to the one after it.
    fn go_over(&mut self, piece: i64, source: &mut Source) -> Result<(), MediaError> {
        let hop = HOP as i64;
        let here = self.next;
        let belongs = middle_of(piece + 1, &self.pace);
        let earliest = belongs - FARTHEST - hop;
        let from = middle_of(piece, &self.pace) - BEFORE;
        self.hold(from, (here + hop).max(earliest + 2 * hop), source)?;
        let place = |at: i64| (at - from) as usize;
        let following = &self.held[place(here)..][..HOP];
        let coming = &self.held[place(earliest)..][..2 * HOP];
        self.next = belongs + self.matcher.best_move(following, coming);
        let going_on = &self.held[place(here)..][..HOP];
        let coming = &self.held[place(self.next - hop)..][..HOP];
        for (k, out) in self.out.iter_mut().enumerate() {
            let weight = fade(k);
            for side in 0..2 {
                out[side] = going_on[k][side] * (1.0 - weight) + coming[k][side] * weight;
            }
        }
        self.piece = Some(piece);
        Ok(())
    }

    /// Reads what is missing of a stretch of the sound, and lets go of what lies before it.
    fn hold(&mut self, from: i64, to: i64, source: &mut Source) -> Result<(), MediaError> {
        let end = self.held_from + self.held.len() as i64;
        if self.held.is_empty() || from < self.held_from || from > end {
            self.held.clear();
        } else {
            self.held.drain(..(from - self.held_from) as usize);
        }
        self.held_from = from;
        let known = self.held.len();
        let count = (to - from) as usize;
        if known >= count {
            return Ok(());
        }
        self.held.resize(count, [0.0; 2]);
        let start = from + known as i64;
        let silent = (-start).clamp(0, (count - known) as i64) as usize;
        let missing = &mut self.held[known + silent..];
        let start = start.max(0);
        let read = match &mut self.before {
            Some(before) => before.read(start, missing, source),
            None => source(start, missing),
        };
        if read.is_err() {
            self.held.clear();
        }
        read
    }
}

/// The paces that follow each other to make one, the first for the sound itself.
fn steps_of(pace: &Pace) -> Vec<Pace> {
    let mut steps = Vec::new();
    let mut left = pace.clone();
    while left.slowest() < SLOWEST {
        steps.push(Pace::Steady(SLOWEST));
        left = left.times(1.0 / SLOWEST);
    }
    steps.push(left);
    steps
}

/// Where in the sound the middle of a piece belongs. Played slower, a sudden sound is in pieces
/// before its moment and after it, and the first one is heard: that comes later by so much.
fn middle_of(piece: i64, pace: &Pace) -> i64 {
    let sample = piece as f64 * HOP as f64;
    let slowed = (1.0 - pace.speed_at(sample)).max(0.0);
    let back = LATER * HOP as f64 * slowed;
    (pace.at(sample) - back).max(0.0).round() as i64
}

/// How much of the next piece sounds, from none to all of it.
fn fade(k: usize) -> f32 {
    let turn = std::f32::consts::PI * k as f32 / HOP as f32;
    0.5 - 0.5 * turn.cos()
}

#[cfg(test)]
mod tests {
    use uncut_model::SpeedKey;
    use uncut_model::speed::SpeedCurve;

    use super::*;

    const RATE: f64 = 48_000.0;

    fn stretched(speed: f64, from: i64, count: usize, sound: impl Fn(f64) -> f64) -> Vec<f32> {
        at_pace(&Pace::Steady(speed), from, count, sound)
    }

    fn at_pace(pace: &Pace, from: i64, count: usize, sound: impl Fn(f64) -> f64) -> Vec<f32> {
        let mut stretch = Stretch::new(pace);
        let mut out = vec![[0.0; 2]; count];
        let mut source = |at: i64, into: &mut [[f32; 2]]| {
            assert!(at >= 0);
            for (k, sample) in into.iter_mut().enumerate() {
                *sample = [sound((at + k as i64) as f64 / RATE) as f32; 2];
            }
            Ok(())
        };
        stretch.read(from, &mut out, &mut source).unwrap();
        out.into_iter().map(|[left, _]| left).collect()
    }

    fn tone(hertz: f64) -> impl Fn(f64) -> f64 {
        move |seconds| (std::f64::consts::TAU * hertz * seconds).sin()
    }

    /// From its zero crossings.
    fn pitch_of(sound: &[f32]) -> f64 {
        let is_rising = |pair: &&[f32]| pair[0] < 0.0 && pair[1] >= 0.0;
        let rising = sound.windows(2).filter(is_rising).count();
        rising as f64 / sound.len() as f64 * RATE
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_level_at_every_speed() {
        for speed in [0.1, 0.25, 0.5, 0.8, 1.5, 2.0, 4.0, 10.0] {
            for hertz in [90.0, 440.0, 3000.0] {
                let sound = stretched(speed, 48_000, 48_000, tone(hertz));
                assert!((pitch_of(&sound) - hertz).abs() < 2.5, "{speed} {hertz}");
                let loudest = sound.iter().fold(0.0_f32, |most, it| most.max(it.abs()));
                assert!(
                    (0.98..1.02).contains(&loudest),
                    "{speed} {hertz}: {loudest}"
                );
                let steps = sound.windows(2).map(|pair| (pair[1] - pair[0]).abs());
                let steepest = std::f64::consts::TAU * hertz / RATE;
                let step = f64::from(steps.fold(0.0, f32::max));
                assert!(step < 1.3 * steepest, "{speed} {hertz}: {step}");
            }
        }
    }

    fn click(at: f64) -> impl Fn(f64) -> f64 {
        move |seconds| {
            let away = seconds - at;
            (-(away * 400.0).powi(2)).exp() * (away * 9000.0).cos()
        }
    }

    fn beep(at: f64) -> impl Fn(f64) -> f64 {
        move |seconds| {
            let away = seconds - at;
            let is_on = (0.0..0.15).contains(&away);
            if is_on { tone(1000.0)(away) } else { 0.0 }
        }
    }

    fn middle_of_power(sound: &[f32]) -> f64 {
        let power = |sample: &f32| f64::from(*sample).powi(2);
        let whole: f64 = sound.iter().map(power).sum();
        let moments = sound.iter().enumerate();
        moments.map(|(k, it)| power(it) * k as f64).sum::<f64>() / whole
    }

    fn first_loud(sound: &[f32]) -> f64 {
        sound.iter().position(|it| it.abs() > 0.2).unwrap() as f64
    }

    #[test]
    fn a_moment_is_heard_when_its_speed_says() {
        for speed in [0.3, 0.5, 0.7, 0.9, 1.1, 1.4, 3.0] {
            let (mut clicks, mut beeps) = (0.0, 0.0);
            let moments = (0..10).map(|n| 1.5 + 0.0537 * f64::from(n));
            for moment in moments {
                let from = ((moment / speed - 0.25) * RATE) as i64;
                let expected = moment / speed * RATE - from as f64;
                clicks += middle_of_power(&stretched(speed, from, 24_000, click(moment)));
                beeps += first_loud(&stretched(speed, from, 24_000, beep(moment)));
                clicks -= expected;
                beeps -= expected;
            }
            for late in [clicks, beeps].map(|late| late / 10.0 / RATE) {
                assert!(late.abs() < 0.015, "{speed}: {late}");
            }
        }
    }

    fn curve(keys: &[(f64, f64)]) -> SpeedCurve {
        let key = |(frame, speed): &(f64, f64)| SpeedKey::new(*frame, *speed);
        SpeedCurve::new(&keys.iter().map(key).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn a_ramp_keeps_the_pitch_and_its_moments() {
        let curve = curve(&[(0.0, 1.0), (30.0, 0.2), (60.0, 1.0)]);
        let pace = Pace::ramp(curve.clone(), 0.0, 1600.0);
        let sound = at_pace(&pace, 0, 96_000, tone(440.0));
        assert!((pitch_of(&sound) - 440.0).abs() < 2.5);
        for (frame, farthest) in [(5.0, 0.5), (30.0, 1.0), (50.0, 0.5), (58.0, 0.5)] {
            let moment = curve.source_frames(frame) / 30.0;
            let click = |seconds: f64| (-((seconds - moment) * 400.0).powi(2)).exp();
            let sound = at_pace(&pace, 0, 100_000, click);
            let loudest = (0..sound.len()).max_by(|a, b| sound[*a].total_cmp(&sound[*b]));
            let late = loudest.unwrap() as f64 / 1600.0 - frame;
            assert!(late.abs() < farthest, "{frame}: {late}");
        }
    }

    #[test]
    fn beeps_on_the_named_ramps_are_heard_on_their_frame() {
        for preset in uncut_core::plan::RAMP_PRESETS {
            let curve = SpeedCurve::new(&preset.keys(240.0)).unwrap();
            let pace = Pace::ramp(curve.clone(), 0.0, 1600.0);
            let late = |frame: f64| {
                let from = ((frame - 8.0) * 1600.0) as i64;
                let sound = beep(curve.source_frames(frame) / 30.0);
                (first_loud(&at_pace(&pace, from, 24_000, sound)) / 1600.0 - 8.0) / 30.0
            };
            let lates: Vec<_> = (1..=22).map(|n| late(f64::from(n) * 10.0)).collect();
            let mean = lates.iter().sum::<f64>() / lates.len() as f64;
            let is_near = lates.iter().all(|late| late.abs() < 0.055);
            assert!(mean.abs() < 0.02 && is_near, "{}: {lates:?}", preset.id);
        }
    }
}
