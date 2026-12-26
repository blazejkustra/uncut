import { MIX_CASES } from "../../load/reference-cases.ts";
import type { Item, Project, Track } from "../lib/core.ts";
import { mediaOf, type MediaId } from "./media.ts";

export interface SoundCase {
  readonly name: string;
  readonly feature: string;
  readonly project: Project;
  readonly loudness: "off" | "normal";
}

const FRAMES = 180;
const CANVAS = { width: 1920, height: 1080, fps: 30 } as const;

const sound = (media: MediaId, more: Partial<Item> = {}): Item => ({ id: `${media}-item`, type: "audio", media, in: 0, start: 0, duration: FRAMES, ...more });
const clip = (id: string, media: MediaId, more: Partial<Item> = {}): Item => ({ id, type: "clip", media, in: 0, duration: FRAMES, ...more });
const track = (name: string, items: ReadonlyArray<Item>, mixer?: Track["mixer"]): Track => ({
  id: `${name}-track`,
  kind: "audio",
  name,
  items,
  ...(mixer ? { mixer } : {}),
});
const main = (items: ReadonlyArray<Item>): Track => ({ id: "main", kind: "video", role: "main", name: "Main", items });

function mix(name: string, uses: ReadonlyArray<MediaId>, tracks: ReadonlyArray<Track>, more: Partial<Project> = {}, feature = "audio.preview-mix"): SoundCase {
  const project = { format: "uncut/0", name, canvas: CANVAS, tracks, ...more, media: uses.map(mediaOf) } as Project;
  return { name, feature, project, loudness: "off" };
}

const RECORDED: ReadonlyArray<SoundCase> = MIX_CASES.map(({ name, uses, project, loudness }) => ({
  name,
  feature: "audio.preview-mix",
  project: { ...project, media: uses.map((id) => mediaOf(id as MediaId)) } as Project,
  loudness,
}));

/** The parts of recorded exports that need nothing but gains, for as long as the rest is missing. */
const PARTS: ReadonlyArray<SoundCase> = [
  mix(
    "gain-keys",
    ["sweep"],
    [
      track("sweep", [
        sound("sweep", {
          gainKeys: [
            { frame: 0, db: -30 },
            { frame: 90, db: 0 },
            { frame: 179, db: -12 },
          ],
        }),
      ]),
    ],
  ),
  mix("tape-slow", ["music"], [track("music", [sound("music", { speed: 0.8, keepPitch: false, gainDb: -10 })])]),
  mix("eq-compressor-without-effects", ["sweep", "loud"], [track("sweep", [sound("sweep")]), track("loud", [sound("loud", { gainDb: -8 })])]),
];

const FOUND: ReadonlyArray<SoundCase> = [
  mix("tape-fast", ["ticks"], [track("ticks", [sound("ticks", { speed: 1.5, keepPitch: false, in: 10, start: 7, duration: 150 })])]),
  mix("rate-44100", ["ticks44"], [track("ticks", [sound("ticks44", { in: 31, start: 3, duration: 170 })])]),
  mix("surround", ["surround"], [track("surround", [sound("surround")])]),
  mix("loop", ["short"], [track("short", [sound("short", { loop: true, in: 20 })])]),
  mix(
    "crossfade-and-dip",
    ["ticks", "music", "surround"],
    [
      main([
        clip("a", "ticks", { in: 40, duration: 60 }),
        clip("b", "music", { in: 60, duration: 50, transitionIn: { module: "transition.crossfade", duration: 20 }, fadeIn: 30 }),
        clip("c", "surround", { in: 30, duration: 70, transitionIn: { module: "transition.dip-to-black", duration: 24 }, fadeOut: 20 }),
      ]),
    ],
  ),
  mix("pan-hard", ["ticks", "speech"], [track("ticks", [sound("ticks")], { pan: 1 }), track("speech", [sound("speech")], { pan: -1 })]),
  mix(
    "solo-and-mute",
    ["ticks", "music", "speech"],
    [
      track("ticks", [sound("ticks")], { solo: true, gainDb: -3 }),
      track("music", [sound("music")]),
      track("speech", [sound("speech")], { solo: true, mute: true }),
    ],
  ),
  mix("cuts-between-blocks", ["ticks", "music"], [
    track("cuts", [
      sound("ticks", { id: "first", start: 1, duration: 37 }),
      sound("music", { id: "second", start: 38, duration: 23, in: 5 }),
      sound("ticks", { id: "third", start: 61, duration: 41, in: 38 }),
      sound("music", { id: "fourth", start: 110, duration: 3 }),
    ]),
  ]),
  mix("ntsc", ["ticks"], [track("ticks", [sound("ticks", { start: 11, in: 17, duration: 120 })])], { canvas: { ...CANVAS, fps: 29.97 } }),
  mix("master-quiet", ["music"], [track("music", [sound("music")])], { master: { gainDb: -9 } }),
  mix("limiter-bursts", ["bursts"], [track("bursts", [sound("bursts", { gainDb: 5 })])]),
  mix("limiter-off", ["bursts"], [track("bursts", [sound("bursts", { gainDb: -8 })])], { master: { effects: [{ module: "audio.limiter", bypass: true }] } }),
  mix("limiter-low-ceiling", ["bursts", "music"], [track("bursts", [sound("bursts", { gainDb: 9 })]), track("music", [sound("music", { gainDb: 4 })])], {
    master: { gainDb: 2, effects: [{ module: "audio.limiter", params: { ceilingDb: -9 } }] },
  }),
];

export const SOUND_CASES: ReadonlyArray<SoundCase> = [...RECORDED, ...PARTS, ...FOUND];
