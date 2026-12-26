import type { ModuleUse, Track } from "../lib/core.ts";
import type { MediaId } from "./media.ts";
import { mix, sound, type SoundCase, track } from "./parts.ts";

type Params = NonNullable<ModuleUse["params"]>;

const use = (module: string, params: Params = {}): ModuleUse => ({ module: `audio.${module}`, params });
const eq = (params: Params) => use("eq", params);
const compressor = (params: Params) => use("compressor", params);

/** One track of a media with effects. A gain keeps what they make louder under the limiter. */
const effects = (name: string, feature: string, media: MediaId, list: ReadonlyArray<ModuleUse>, gainDb = 0, mixer: Track["mixer"] = {}): SoundCase =>
  mix(name, [media], [track(media, [sound(media, { gainDb })], { ...mixer, effects: list })], {}, feature);

const EQ: ReadonlyArray<SoundCase> = [
  effects("eq-cuts-close-in", "mod.audio.eq", "sweep", [eq({ lowCutHz: 1000, highCutHz: 1000 })]),
  effects("eq-cuts-at-the-edges", "mod.audio.eq", "hiss", [eq({ lowCutHz: 20, highCutHz: 20_000 })]),
  effects("eq-most", "mod.audio.eq", "sweep", [eq({ lowGainDb: 24, lowHz: 400, midGainDb: 24, midHz: 2000, midQ: 10, highGainDb: 24, highHz: 4000 })], -30),
  effects("eq-least", "mod.audio.eq", "hiss", [eq({ lowGainDb: -24, lowHz: 1000, midGainDb: -24, midHz: 3000, midQ: 0.1, highGainDb: -24, highHz: 16_000 })], 9),
  effects("eq-out-of-range", "mod.audio.eq", "sweep", [eq({ lowCutHz: 1, lowGainDb: -90, lowHz: 5, midGainDb: 50, midHz: 20, midQ: 0, highGainDb: 6, highHz: 90_000, highCutHz: 90_000 })], -30),
];

const COMPRESSOR: ReadonlyArray<SoundCase> = [
  effects("compressor-hardest", "mod.audio.compressor", "bursts", [compressor({ thresholdDb: -60, ratio: 20, attackMs: 1, releaseMs: 10, makeupDb: 24 })]),
  effects("compressor-slowest", "mod.audio.compressor", "bursts", [compressor({ thresholdDb: -30, ratio: 4, attackMs: 500, releaseMs: 1000, makeupDb: 6 })], -6),
  effects("compressor-as-it-comes", "mod.audio.compressor", "loud", [compressor({})], -4),
  effects("compressor-only-louder", "mod.audio.compressor", "speech", [compressor({ ratio: 1, makeupDb: 5 })]),
];

const VOICE: ReadonlyArray<SoundCase> = [
  effects("voice-none", "mod.audio.voice-enhance", "voice", [use("voice-enhance", { amount: 0 })]),
  effects("voice-full", "mod.audio.voice-enhance", "voice", [use("voice-enhance", { amount: 1 })], -4),
];

const DENOISE: ReadonlyArray<SoundCase> = [
  effects("denoise-least", "mod.audio.denoise", "noisy", [use("denoise", { amount: 0 })]),
  effects("denoise-half", "mod.audio.denoise", "noisy", [use("denoise")]),
  effects("denoise-most", "mod.audio.denoise", "noisy", [use("denoise", { amount: 1 })]),
  effects("denoise-only-noise", "mod.audio.denoise", "hiss", [use("denoise", { amount: 1 })]),
  effects("denoise-without-noise", "mod.audio.denoise", "music", [use("denoise", { amount: 1 })]),
  effects("denoise-sweep", "mod.audio.denoise", "sweep", [use("denoise", { amount: 0.5 })]),
];

const LOUD_MIDDLE = eq({ midGainDb: 12, midHz: 440, midQ: 2 });
const SQUEEZE = compressor({ thresholdDb: -24, ratio: 8 });
const CHAINS: ReadonlyArray<SoundCase> = [
  effects("chain-eq-then-compressor", "audio.fx-ui", "bursts", [LOUD_MIDDLE, SQUEEZE], -8),
  effects("chain-compressor-then-eq", "audio.fx-ui", "bursts", [SQUEEZE, LOUD_MIDDLE], -8),
  effects("chain-one-bypassed", "audio.fx-ui", "bursts", [{ ...LOUD_MIDDLE, bypass: true }, SQUEEZE], -8),
  effects("chain-of-all", "audio.fx-ui", "noisy", [use("denoise"), LOUD_MIDDLE, use("voice-enhance"), SQUEEZE], -6),
  effects("chain-then-fader-and-pan", "audio.mixer", "music", [SQUEEZE], 0, { gainDb: -9, pan: -0.6 }),
  mix(
    "duck-before-the-compressor",
    ["music", "speech"],
    [
      track("speech", [sound("speech")], { effects: [use("voice-enhance")] }),
      track("music", [sound("music", { fadeIn: 30, fadeOut: 40 })], { effects: [use("duck", { under: ["speech-track"], amountDb: -18 }), SQUEEZE] }),
    ],
    {},
    "mod.audio.duck",
  ),
];

export const EFFECT_CASES: ReadonlyArray<SoundCase> = [...EQ, ...COMPRESSOR, ...VOICE, ...DENOISE, ...CHAINS];
