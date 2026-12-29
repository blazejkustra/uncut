import type { Core, ModuleUse, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import type { Envelopes } from "../answer/frames.ts";
import type { Random } from "../lib/random.ts";
import type { Draft } from "./families.ts";

type Range = readonly [least: number, most: number];

const PARAMS: Readonly<Record<string, Readonly<Record<string, Range>>>> = {
  "audio.eq": {
    lowCutHz: [20, 1000],
    lowGainDb: [-24, 24],
    lowHz: [20, 1000],
    midGainDb: [-24, 24],
    midHz: [100, 10_000],
    midQ: [0.1, 10],
    highGainDb: [-24, 24],
    highHz: [1000, 16_000],
    highCutHz: [1000, 20_000],
  },
  "audio.compressor": { thresholdDb: [-60, 0], ratio: [1, 20], attackMs: [1, 500], releaseMs: [10, 1000], makeupDb: [0, 24] },
  "audio.voice-enhance": { amount: [0, 1] },
  "audio.denoise": { amount: [0, 1] },
};
const NOT_NUMBERS = ["3", null, true];
const TONES = [20, 100, 440, 1000, 3500, 8000, 16_000, 23_000];
const LEVELS = [-90, -60, -33.3, -20, -6, 0];

function valueIn([least, most]: Range, rng: Random): unknown {
  const choice = rng.int(0, 11);
  if (choice === 0) return least;
  if (choice === 1) return most;
  if (choice === 2) return least - rng.decimal(0, 50);
  if (choice === 3) return most + rng.decimal(0, 5000);
  if (choice === 4) return rng.pick(NOT_NUMBERS);
  return rng.decimal(least, most);
}

function randomEffect(rng: Random): ModuleUse {
  const module = rng.pick(Object.keys(PARAMS));
  const chosen = rng.some(Object.entries(PARAMS[module]!), 0.7);
  const params = Object.fromEntries(chosen.map(([name, range]) => [name, valueIn(range, rng)]));
  return { module, ...(rng.chance(0.9) ? { params } : {}), ...(rng.chance(0.1) ? { bypass: true } : {}) } as ModuleUse;
}

const randomLimiter = (rng: Random): ModuleUse =>
  ({ module: "audio.limiter", ...(rng.chance(0.7) ? { params: { ceilingDb: valueIn([-12, 0], rng) } } : {}), ...(rng.chance(0.2) ? { bypass: true } : {}) }) as ModuleUse;

/** A project's tracks and master with effects of all kinds and values, as a patch. */
function dress(core: Core, project: Project, rng: Random) {
  const dressed = structuredClone(project) as any;
  for (const track of dressed.tracks) {
    if (rng.chance(0.2)) continue;
    track.mixer = { ...track.mixer, effects: Array.from({ length: rng.int(1, 4) }, () => randomEffect(rng)) };
  }
  if (rng.chance(0.6)) dressed.master = { ...dressed.master, effects: [randomLimiter(rng)] };
  return core.patches.diff(project, asJson(dressed));
}

/** The TypeScript app takes a measured file without any window for a noisy one. No file measures so. */
const withWindows = (envelopes: Envelopes): Envelopes => Object.fromEntries(Object.entries(envelopes).filter(([, one]) => !one || one.runs.length > 0));

export function* effectDrafts(core: Core, project: Project, define: string, envelopes: Envelopes, seed: number, rng: Random): Generator<Draft> {
  const dressed = { base: define, patch: dress(core, project, rng) };
  const measured = rng.chance(0.7) ? { envelopes: withWindows(envelopes) } : {};
  yield { id: `audio.stages.${seed}`, fn: "audio.stages", input: { project: dressed, ...measured }, tolerance: "float" };
  yield { id: `audio.responseDb.${seed}`, fn: "audio.responseDb", input: { project: dressed, hz: TONES, levels: LEVELS }, tolerance: "float" };
}
