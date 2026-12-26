import { mix, sound, type SoundCase, track } from "./parts.ts";

const FEATURE = "export.loudness";

const bursts = track("bursts", [sound("bursts", { gainDb: -6 })]);
const speech = track("speech", [sound("speech", { gainDb: -20 })], { effects: [{ module: "audio.voice-enhance" }] });

export const LOUDNESS_CASES: ReadonlyArray<SoundCase> = [
  { ...mix("loudness-up-from-quiet", ["speech"], [speech], {}, FEATURE), targetLufs: -16 },
  { ...mix("loudness-broadcast", ["bursts", "music"], [bursts, track("music", [sound("music")])], {}, FEATURE), targetLufs: -23 },
  { ...mix("loudness-out-of-reach", ["bursts"], [bursts], { master: { effects: [{ module: "audio.limiter", params: { ceilingDb: -12 } }] } }, FEATURE), targetLufs: -5 },
  { ...mix("loudness-through-the-limiter", ["bursts"], [bursts], {}, FEATURE), targetLufs: -9 },
  { ...mix("loudness-without-a-limiter", ["music"], [track("music", [sound("music")])], { master: { effects: [{ module: "audio.limiter", bypass: true }] } }, FEATURE), targetLufs: -20 },
];
