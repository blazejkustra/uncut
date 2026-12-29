use std::f64::consts::TAU;

use uncut_media::{SoundInfo, SoundSource};

use super::*;

/// Numbers that look random and are the same in every run.
fn chance(seed: u64, index: u64) -> f64 {
    let mut mixed = (seed << 32 ^ index).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    mixed = (mixed ^ mixed >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (mixed >> 40) as f64 / (1 << 24) as f64
}

/// Something that goes on in a room, at any moment.
#[derive(Clone, Copy)]
enum Room {
    Talk(u64),
    /// The same two seconds again and again.
    Beat,
}

impl Room {
    fn sounds_at(self, seconds: f64) -> f64 {
        const SYLLABLE: f64 = 0.21;
        let (seed, seconds) = match self {
            Self::Talk(seed) => (seed, seconds),
            Self::Beat => (77, seconds.rem_euclid(2.0)),
        };
        let index = (seconds / SYLLABLE).floor();
        let within = seconds - index * SYLLABLE;
        let of = |what: u64| chance(seed, (index as i64 as u64).wrapping_mul(8) ^ what);
        let begins = of(0) * 0.08;
        let lasts = 0.05 + of(1) * 0.08;
        if of(2) < 0.2 || within < begins || within > begins + lasts {
            return 0.0;
        }
        let swell = ((within - begins) / lasts * TAU / 2.0).sin();
        let tones = [
            250.0 + 500.0 * of(3),
            900.0 + 1500.0 * of(4),
            2600.0 + 2500.0 * of(5),
        ];
        let voice = tones.iter().map(|tone| (tone * seconds * TAU).sin());
        swell * (0.3 + 0.7 * of(6)) * voice.sum::<f64>() / 3.0
    }
}

/// A recorder in that room.
#[derive(Clone, Copy)]
struct Recorder {
    room: Room,
    rate: u32,
    begins: f64,
    seconds: f64,
    /// The seconds that pass for each one of its clock.
    clock: f64,
    level: f64,
    noise: f64,
}

const GOOD: Recorder = Recorder {
    room: Room::Talk(1),
    rate: 48_000,
    begins: 0.0,
    seconds: 100.0,
    clock: 1.0,
    level: 0.5,
    noise: 0.001,
};

impl SoundSource for Recorder {
    fn info(&self) -> SoundInfo {
        SoundInfo {
            rate: self.rate,
            channels: 1,
            samples: (self.seconds * f64::from(self.rate)) as u64,
        }
    }

    fn read(&mut self, at: u64, into: &mut [f32]) -> Result<usize, MediaError> {
        let count = (self.info().samples - at).min(into.len() as u64) as usize;
        for (index, sample) in into[..count].iter_mut().enumerate() {
            let number = at + index as u64;
            let seconds = self.begins + number as f64 / f64::from(self.rate) * self.clock;
            let noise = (chance(self.rate.into(), number) - 0.5) * 2.0 * self.noise;
            *sample = (self.room.sounds_at(seconds) * self.level + noise) as f32;
        }
        Ok(count)
    }
}

fn heard(recorders: &[Recorder]) -> Vec<Option<SameSound>> {
    let trace = |recorder: &Recorder| {
        SoundTrace::of(&mut recorder.clone(), &Cancel::default(), &mut |_| {}).unwrap()
    };
    let traces: Vec<_> = recorders.iter().map(trace).collect();
    let traces: Vec<_> = traces.iter().collect();
    let found = heard_together(&traces, &Cancel::default(), &mut |_| {}).unwrap();
    let with_first = |found: Option<(usize, SameSound)>| found.filter(|(with, _)| *with == 0);
    found
        .into_iter()
        .map(|it| Some(with_first(it)?.1))
        .collect()
}

fn assert_near(found: Option<SameSound>, at: f64, expected: f64) {
    let found = found.expect("they heard the same").at(at);
    assert!((found - expected).abs() < 0.008, "{found} for {expected}");
}

#[test]
fn a_quiet_noisy_camera_at_another_rate_is_placed_to_a_fraction_of_a_frame() {
    let camera = Recorder {
        rate: 44_100,
        begins: 41.2345,
        seconds: 90.0,
        level: 0.02,
        noise: 0.01,
        ..GOOD
    };
    let second = Recorder {
        begins: 101.0,
        seconds: 60.0,
        ..GOOD
    };
    let found = heard(&[GOOD, camera, second]);
    assert_near(found[1], 0.0, 41.2345);
    // The last one began after the first had ended. The camera heard both.
    assert_near(found[2], 0.0, 101.0);
    assert_near(heard(&[camera, GOOD])[1], 0.0, -41.2345);
}

#[test]
fn a_clock_that_runs_slow_is_measured() {
    for (seconds, clock) in [
        (290.0, 1.0004),
        (290.0, 1.002),
        (60.0, 1.001),
        (60.0, 0.998),
    ] {
        let slow = Recorder {
            rate: 16_000,
            begins: 12.0,
            seconds,
            clock,
            noise: 0.05,
            ..GOOD
        };
        let good = Recorder {
            rate: 16_000,
            seconds: seconds + 13.0,
            ..GOOD
        };
        let found = heard(&[good, slow])[1];
        assert_near(found, 0.0, 12.0);
        assert_near(found, seconds, 12.0 + seconds * clock);
    }
}

#[test]
fn each_recording_is_told_with_which_one_it_goes() {
    let other = Recorder {
        room: Room::Talk(2),
        ..GOOD
    };
    let alone = Recorder {
        room: Room::Talk(3),
        ..GOOD
    };
    let later = |of: Recorder| Recorder { begins: 9.0, ..of };
    let recorders = [GOOD, other, alone, later(other), later(GOOD)];
    let traces =
        recorders.map(|mut of| SoundTrace::of(&mut of, &Cancel::default(), &mut |_| {}).unwrap());
    let traces: Vec<_> = traces.iter().collect();
    let found = heard_together(&traces, &Cancel::default(), &mut |_| {}).unwrap();
    let with: Vec<_> = found.iter().map(|it| it.map(|(with, _)| with)).collect();
    assert_eq!(with, [Some(0), Some(1), None, Some(1), Some(0)]);
}

#[test]
fn what_could_be_anywhere_or_nowhere_is_left_alone() {
    let other_talk = Recorder {
        room: Room::Talk(2),
        ..GOOD
    };
    let beat = Recorder {
        room: Room::Beat,
        ..GOOD
    };
    let part_of_beat = Recorder {
        begins: 30.0,
        seconds: 40.0,
        ..beat
    };
    let silence = Recorder {
        level: 0.0,
        noise: 0.0,
        ..GOOD
    };
    let found = heard(&[GOOD, other_talk, beat, silence]);
    assert_eq!(found[1..], [None, None, None]);
    assert_eq!(heard(&[beat, part_of_beat])[1], None);
}
