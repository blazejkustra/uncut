export interface SoundFault {
  readonly name: string;
  /** From crates/uncut-audio/src. */
  readonly file: string;
  readonly find: string;
  readonly replace: string;
  /** The case that has to notice, or a part of its name. */
  readonly caughtBy: string;
}

const SETTINGS = "../../uncut-core/src/sound/effects.rs";

/** Mistakes a mix engine could make, one at a time in a copy of its source. */
export const SOUND_FAULTS: ReadonlyArray<SoundFault> = [
  {
    name: "the master volume is left out",
    file: "mix/mod.rs",
    find: "master_gain(project) as f32",
    replace: "(master_gain(project) as f32).max(1.0)",
    caughtBy: "master-quiet",
  },
  {
    name: "every item is 0.75 dB louder",
    file: "mix/voice.rs",
    find: "(self.first + self.slope * k as f64) as f32",
    replace: "((self.first + self.slope * k as f64) * 1.09) as f32",
    caughtBy: "gain-fades-pan",
  },
  {
    name: "fades go along a square",
    file: "mix/voice.rs",
    find: "Self { first, slope }",
    replace: "Self { first: first * first, slope: slope * 2.0 * first }",
    caughtBy: "crossfade-and-dip",
  },
  {
    name: "the pan is of equal power on both sides",
    file: "mix/mod.rs",
    find: "pan_gains(track_pan(track)).map(|side| side as f32)",
    replace: "pan_gains(track_pan(track)).map(|side| side.sqrt() as f32)",
    caughtBy: "gain-fades-pan",
  },
  {
    name: "one block late",
    file: "mix/voices.rs",
    find: "voice.add(sample, gain, into)",
    replace: "voice.add(sample.saturating_sub(480).max(voice.passage().start), gain, into)",
    caughtBy: "gain-fades-pan",
  },
  {
    name: "the limiter does nothing",
    file: "master/mod.rs",
    find: "(*sample, reduction) = limiter.next(*sample);",
    replace: "(_, reduction) = limiter.next(*sample);",
    caughtBy: "limiter-bursts",
  },
  {
    name: "the limiter's delay isn't taken back",
    file: "finished.rs",
    find: "self.late = master.delay();",
    replace: "self.late = 0;",
    caughtBy: "limiter-bursts",
  },
  {
    name: "the limiter works at its ceiling without a margin",
    file: "master/mod.rs",
    find: "LIMITER_MARGIN_DB: f64 = 1.0;",
    replace: "LIMITER_MARGIN_DB: f64 = 0.0;",
    caughtBy: "limiter-bursts",
  },
  { name: "the sides are swapped", file: "mix/stereo.rs", find: "_ => [&[0], &[1]],", replace: "_ => [&[1], &[0]],", caughtBy: "pan-hard" },
  {
    name: "a loop starts again one frame early",
    file: "mix/score.rs",
    find: "(frames * self.samples_per_frame).round()",
    replace: "((frames - 1.0) * self.samples_per_frame).round()",
    caughtBy: "loop",
  },
  {
    name: "another rate is played as if it were 48 kHz",
    file: "mix/line.rs",
    find: "let scale = f64::from(self.reader.rate()) / f64::from(RATE);",
    replace: "let scale = 1.0;",
    caughtBy: "rate-44100",
  },
  { name: "a shelf has another slope", file: SETTINGS, find: "(sin / SQRT_2)", replace: "sin", caughtBy: "eq-most" },
  { name: "a band is as wide as any other", file: SETTINGS, find: "sin / (2.0 * self.q)", replace: "sin / 2.0", caughtBy: "eq-most" },
  { name: "the high cut is left out", file: SETTINGS, find: "high_cut.map(", replace: "high_cut.filter(|_| false).map(", caughtBy: "eq-cuts-close-in" },
  {
    name: "only the left side is filtered",
    file: "effects/filter.rs",
    find: "zip(&mut self.sides)",
    replace: "zip(self.sides.iter_mut().take(1))",
    caughtBy: "eq-cuts-close-in",
  },
  {
    name: "attack and release are swapped",
    file: "effects/compressor.rs",
    find: "loudest > self.level",
    replace: "loudest < self.level",
    caughtBy: "compressor-hardest",
  },
  {
    name: "the compressor is four times as slow",
    file: "effects/compressor.rs",
    find: "TIME_CONSTANTS: f64 = 4.0",
    replace: "TIME_CONSTANTS: f64 = 1.0",
    caughtBy: "compressor-slowest",
  },
  {
    name: "the compressor hears only the left side",
    file: "effects/compressor.rs",
    find: "sample[0].abs().max(sample[1].abs())",
    replace: "sample[0].abs()",
    caughtBy: "compressor-hardest",
  },
  {
    name: "the make-up gain is left out",
    file: "effects/compressor.rs",
    find: "side * gain * numbers.makeup",
    replace: "side * gain",
    caughtBy: "compressor-only-louder",
  },
  {
    name: "the ratio is that of a limiter",
    file: "effects/compressor.rs",
    find: "(1.0 / settings.ratio - 1.0)",
    replace: "(-1.0_f64)",
    caughtBy: "compressor-slowest",
  },
  {
    name: "the noise removal's delay isn't taken back",
    file: "effects/mod.rs",
    find: "Stage::Denoise(_) => Denoiser::DELAY,",
    replace: "Stage::Denoise(_) => 0,",
    caughtBy: "denoise-half",
  },
  {
    name: "noise is taken for 6 dB quieter",
    file: SETTINGS,
    find: "NOISE_ABOVE_PAUSES_DB: f64 = 6.0",
    replace: "NOISE_ABOVE_PAUSES_DB: f64 = 0.0",
    caughtBy: "denoise-most",
  },
  { name: "noise goes down half as far", file: SETTINGS, find: "6.0 + 24.0 * self.amount", replace: "3.0 + 12.0 * self.amount", caughtBy: "denoise-most" },
  {
    name: "noise under a sound is taken out too",
    file: "effects/denoise.rs",
    find: "COVERED: f32 = 0.04;",
    replace: "COVERED: f32 = 0.0;",
    caughtBy: "denoise-most",
  },
  {
    name: "effects work in the opposite order",
    file: "effects/mod.rs",
    find: "stages.iter().map(Step::new)",
    replace: "stages.iter().rev().map(Step::new)",
    caughtBy: "chain-",
  },
  {
    name: "a bypassed effect works",
    file: SETTINGS,
    find: "    effect.bypass != Some(true)",
    replace: "    effect.bypass != Some(true) || effect.module == EQ",
    caughtBy: "chain-one-bypassed",
  },
  {
    name: "the pitch follows the speed",
    file: "mix/voice.rs",
    find: "self.keeps_pitch && !is_as_recorded",
    replace: "!self.keeps_pitch && !is_as_recorded",
    caughtBy: "pitch-faster",
  },
  {
    name: "pieces of a stretched sound aren't fitted to each other",
    file: "stretch/mod.rs",
    find: "belongs + self.matcher.best_move(following, coming)",
    replace: "belongs + 0 * self.matcher.best_move(following, coming)",
    caughtBy: "pitch-half",
  },
  {
    name: "a stretched sound comes half a piece early",
    file: "stretch/mod.rs",
    find: "(pace.at(sample) - back)",
    replace: "(pace.at(sample + 0.5 * HOP as f64) - back)",
    caughtBy: "pitch-faster",
  },
  {
    name: "the loudness is reckoned without the limiter",
    file: "loudness/search.rs",
    find: "let closest = if is_limited {",
    replace: "let closest = if is_limited && target_lufs > 0.0 {",
    caughtBy: "loudness-out-of-reach",
  },
];
