export interface SoundFault {
  readonly name: string;
  /** Under crates/uncut-audio/src. */
  readonly file: string;
  readonly find: string;
  readonly replace: string;
  /** The case that has to notice, or a part of its name. */
  readonly caughtBy: string;
}

/** Mistakes a mix engine could make, one at a time in a copy of its source. */
export const SOUND_FAULTS: ReadonlyArray<SoundFault> = [
  { name: "the master volume is left out", file: "mix/mod.rs", find: "out[side] += sample * master;", replace: "out[side] += sample * master.max(1.0);", caughtBy: "master-quiet" },
  { name: "every item is 0.75 dB louder", file: "mix/voice.rs", find: "(self.first + self.slope * k as f64) as f32", replace: "((self.first + self.slope * k as f64) * 1.09) as f32", caughtBy: "gain-fades-pan" },
  { name: "fades go along a square", file: "mix/voice.rs", find: "Self { first, slope }", replace: "Self { first: first * first, slope: slope * 2.0 * first }", caughtBy: "crossfade-and-dip" },
  { name: "the pan is of equal power on both sides", file: "mix/mod.rs", find: "pan_gains(track_pan(track)).map(|side| side as f32)", replace: "pan_gains(track_pan(track)).map(|side| side.sqrt() as f32)", caughtBy: "gain-fades-pan" },
  { name: "one block late", file: "mix/mod.rs", find: "voice.add(stretch.start, ramp,", replace: "voice.add(stretch.start.saturating_sub(BLOCK as u64).max(voice.passage().start), ramp,", caughtBy: "gain-fades-pan" },
  { name: "the limiter does nothing", file: "master/mod.rs", find: "(*sample, reduction) = limiter.next(*sample);", replace: "(_, reduction) = limiter.next(*sample);", caughtBy: "limiter-bursts" },
  { name: "the limiter's delay isn't taken back", file: "finished.rs", find: "self.late = master.delay();", replace: "self.late = 0;", caughtBy: "limiter-bursts" },
  { name: "the limiter works at its ceiling without a margin", file: "master/mod.rs", find: "const MARGIN_DB: f64 = 1.0;", replace: "const MARGIN_DB: f64 = 0.0;", caughtBy: "limiter-bursts" },
  { name: "the sides are swapped", file: "mix/stereo.rs", find: "_ => [&[0], &[1]],", replace: "_ => [&[1], &[0]],", caughtBy: "pan-hard" },
  { name: "a loop starts again one frame early", file: "mix/score.rs", find: "(frames * self.samples_per_frame).round()", replace: "((frames - 1.0) * self.samples_per_frame).round()", caughtBy: "loop" },
  { name: "another rate is played as if it were 48 kHz", file: "mix/voice.rs", find: "self.speed * f64::from(rate) / f64::from(RATE)", replace: "self.speed", caughtBy: "rate-44100" },
];
