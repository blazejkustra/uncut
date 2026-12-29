use std::sync::Arc;

use uncut_audio::{AudioClock, BLOCK, Block, Cut, Feeder, HostTime, Playout, RATE, playout};

const LOUD: Block = [[0.5; 2]; BLOCK];
const OTHER: Block = [[-0.5; 2]; BLOCK];
const SOFT: Block = [[0.1; 2]; BLOCK];
const FADE: usize = 240;

/// A callback without a device: each fill comes when the one before has been played.
struct Bench {
    feeder: Feeder,
    playout: Playout,
    clock: Arc<AudioClock>,
    now: HostTime,
}

impl Bench {
    fn new(delay: f64) -> Self {
        let (feeder, playout, clock) = playout();
        clock.set_delay(delay);
        Self {
            feeder,
            playout,
            clock,
            now: HostTime(1_000_000_000),
        }
    }

    fn push(&mut self, from: u64, blocks: u64, block: &Block) {
        for k in 0..blocks {
            assert!(self.feeder.push(from + k * BLOCK as u64, block));
        }
    }

    fn fill(&mut self, count: usize) -> Vec<f32> {
        let mut out = vec![[9.0; 2]; count];
        self.playout.fill(&mut out, self.now);
        self.now = self.now.after(count as f64 / f64::from(RATE));
        out.iter().map(|sample| sample[0]).collect()
    }

    fn heard_in(&self, seconds: f64) -> Option<f64> {
        let heard = self.clock.heard(self.now.after(seconds));
        heard.map(|heard| heard.sample)
    }
}

fn largest_step(sound: &[f32]) -> f32 {
    let steps = sound.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f32::max)
}

#[test]
fn silent_within_one_callback_after_a_seek_or_a_pause() {
    for count in [128, 480, 512, 1024] {
        let mut bench = Bench::new(0.0);
        bench.push(0, 20, &LOUD);
        bench.fill(count);
        bench.fill(count);
        bench.feeder.cut(Cut::Silence);
        let fading = bench.fill(count);
        assert!(fading[0] > 0.4, "it fades and doesn't click");
        assert!(largest_step(&fading) < 0.01, "in {count}");
        assert!(fading[count.min(FADE)..].iter().all(|side| *side == 0.0));
        assert!(fading[count - 1].abs() < 0.01);
        assert!(bench.fill(count).iter().all(|side| *side == 0.0));
    }
}

#[test]
fn nothing_from_before_a_seek_is_heard_after_it() {
    let mut bench = Bench::new(0.0);
    bench.push(0, 20, &LOUD);
    bench.fill(480);
    bench.feeder.cut(Cut::Silence);
    bench.push(96_000, 5, &OTHER);
    let first = bench.fill(960);
    assert!(first[..FADE].iter().all(|side| *side >= 0.0));
    assert!(first[FADE..].iter().all(|side| *side <= 0.0));
    assert!(largest_step(&first) < 0.01);
    assert_eq!(bench.fill(480)[479], -0.5);
}

#[test]
fn goes_over_to_an_edit_in_a_few_milliseconds() {
    let mut bench = Bench::new(0.0);
    bench.push(0, 20, &LOUD);
    bench.fill(480);
    bench.fill(480);
    bench.feeder.cut(Cut::Replace);
    assert!(
        bench.fill(480).iter().all(|side| *side == 0.5),
        "the old mix goes on"
    );
    bench.push(960, 6, &OTHER);
    let over = bench.fill(480);
    assert!(over[0] > 0.45 && over[143] < -0.45 && largest_step(&over) < 0.02);
    assert!(over[144..].iter().all(|side| *side == -0.5));
    let before = bench.heard_in(0.0).unwrap();
    assert!(
        (before - 1920.0).abs() < 1.0,
        "the place doesn't jump: {before}"
    );
}

#[test]
fn an_edit_that_has_just_begun_does_not_hold_up_the_one_before_it() {
    let mut bench = Bench::new(0.0);
    bench.push(0, 20, &LOUD);
    bench.fill(480);
    bench.feeder.cut(Cut::Replace);
    bench.push(480, 3, &OTHER);
    bench.feeder.cut(Cut::Replace);
    bench.push(480, 1, &SOFT);
    let first = bench.fill(960);
    bench.push(960, 2, &SOFT);
    let second = bench.fill(480);
    assert_eq!((first[959], second[479]), (-0.5, 0.1));
    assert!(largest_step(&[first, second].concat()) < 0.02);
}

#[test]
fn an_empty_ring_is_silence_that_stops_the_time() {
    let mut bench = Bench::new(0.0);
    bench.push(0, 2, &LOUD);
    bench.fill(480);
    bench.fill(480);
    assert!(bench.fill(480).iter().all(|side| *side == 0.0));
    let stopped = bench.heard_in(0.0).unwrap();
    bench.fill(480);
    assert_eq!(bench.heard_in(0.0), Some(stopped));
    bench.push(960, 2, &LOUD);
    bench.fill(480);
    let going_on = bench.heard_in(0.0).unwrap();
    assert!((going_on - 1440.0).abs() < 1.0, "{going_on}");
}

#[test]
fn the_time_is_that_at_the_speaker() {
    let mut bench = Bench::new(0.150);
    bench.push(4800, 20, &LOUD);
    bench.fill(480);
    assert_eq!(bench.heard_in(0.0), None, "it is still on its way");
    let heard = bench.heard_in(0.150).unwrap();
    assert!((heard - 5280.0).abs() < 1e-3, "{heard}");
}

#[test]
fn a_seek_hides_the_time_until_something_after_it_is_heard() {
    let mut bench = Bench::new(0.050);
    bench.push(0, 20, &LOUD);
    for _ in 0..8 {
        bench.fill(480);
    }
    assert!(bench.heard_in(0.0).is_some());
    let epoch = bench.feeder.cut(Cut::Silence);
    assert_eq!(bench.heard_in(0.0), None);
    bench.push(48_000, 20, &LOUD);
    bench.fill(480);
    assert_eq!(bench.heard_in(0.0), None);
    let heard = bench.clock.heard(bench.now.after(0.050)).unwrap();
    assert_eq!(heard.epoch, epoch);
    assert!((heard.sample - 48_240.0).abs() < 1.0, "{heard:?}");
}

#[test]
fn a_change_of_delay_never_takes_the_time_back() {
    let mut bench = Bench::new(0.010);
    bench.push(0, 20, &LOUD);
    for _ in 0..5 {
        bench.fill(480);
    }
    let before = bench.heard_in(0.0).unwrap();
    bench.clock.set_delay(0.160);
    bench.fill(480);
    let after = bench.heard_in(0.0).unwrap();
    assert!(after >= before, "{before} then {after}");
    let heard = bench.heard_in(0.160).unwrap();
    assert!(
        (heard - 2880.0).abs() < 1.0,
        "the new delay counts: {heard}"
    );
}

#[test]
fn takes_no_more_than_200_ms_ahead() {
    let mut bench = Bench::new(0.0);
    assert_eq!(bench.feeder.room(), 20);
    bench.push(0, 20, &LOUD);
    assert!(!bench.feeder.push(9600, &LOUD));
    bench.feeder.cut(Cut::Silence);
    assert_eq!(
        bench.feeder.room(),
        20,
        "a seek needn't wait for the callback"
    );
}
