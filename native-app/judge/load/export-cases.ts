import { join } from "node:path";

import type { ExportRequest } from "./app.ts";
import { OUTPUT, PROJECTS } from "./paths.ts";

/** One export that both apps make of the same project. */
export interface ExportCase {
  readonly name: string;
  readonly project: string;
  /** Which bar of judge/tolerances.toml its pictures have to meet. */
  readonly pictures: "footage" | "text";
  readonly request: Omit<ExportRequest, "output" | "overwrite">;
  /** Samples that the sound of the TypeScript app's export is early, for `EARLY_SOUND`. */
  readonly early?: number;
  /** The lane that builds what this export still leaves out. */
  readonly waits?: string;
}

/**
 * The TypeScript app reads a clip's sound from its beginning with `-ss 0`. In a file whose pictures
 * start at 0, ffmpeg then leaves out the first packet of AAC, and all of the sound is that much early.
 */
export const EARLY_SOUND = 1024;

const load = (name: string) => join(PROJECTS, `${name}.uncut`);
const frame = (name: string) => join(OUTPUT, "frames-sited", `${name}.uncut`);
const mix = (name: string) => join(OUTPUT, "mixes", `${name}.uncut`);
const footage = (name: string, project: string, request: ExportCase["request"]): ExportCase => ({ name, project, pictures: "footage", request });

const mixCase = (name: string, loudness: ExportRequest["loudness"]) => footage(`mix-${name}`, mix(name), { quality: "draft", loudness, video: { codec: "prores422" } });

const FIVE_SECONDS = { from: 0, to: 300 };
const TWO_SECONDS = { from: 0, to: 120 };
const early = EARLY_SOUND;

export const EXPORT_CASES: ReadonlyArray<ExportCase> = [
  { ...footage("draft", load("footage"), { quality: "draft", loudness: "off", range: FIVE_SECONDS }), early },
  footage("standard", load("footage"), { quality: "standard", loudness: "off", range: { from: 90, to: 390 } }),
  { ...footage("high-software", load("footage"), { quality: "high", loudness: "off", range: { from: 0, to: 90 } }), early },
  { ...footage("high-hevc", load("footage"), { quality: "high", loudness: "off", range: TWO_SECONDS, video: { codec: "hevc", encoder: "hardware" } }), early },
  { ...footage("standard-24-fps", load("footage"), { quality: "standard", loudness: "off", range: FIVE_SECONDS, video: { fps: 24, shortSide: 720 } }), early },
  {
    ...footage("standard-25-fps-software", load("footage"), {
      quality: "standard",
      loudness: "off",
      range: FIVE_SECONDS,
      video: { fps: 25, shortSide: 480, encoder: "software", bitrateMbps: 6 },
    }),
    early,
  },
  footage("hlg", frame("video-hlg"), { quality: "high", loudness: "off" }),
  footage("pq-mastered", frame("video-pq-mastered"), { quality: "standard", loudness: "off" }),
  footage("speed-ramp", frame("video-speed-ramp"), { quality: "high", loudness: "off", video: { encoder: "hardware" } }),
  footage("half-opacity-prores-hq", frame("video-half-opacity"), { quality: "high", loudness: "off", video: { codec: "prores422hq" } }),
  { name: "title-prores-4444", project: frame("text-title"), pictures: "text", request: { quality: "high", loudness: "off", video: { codec: "prores4444" } } },
  { name: "typed-title", project: frame("text-title-animated"), pictures: "text", request: { quality: "standard", loudness: "off" } },
  ...["gain-fades-pan", "gain-keys-speed", "eq-compressor", "ducking", "limiter-master"].map((name) => mixCase(name, "off")),
  mixCase("loudness-normal", "normal"),
  footage("mix-gain-fades-pan-aac", mix("gain-fades-pan"), { quality: "standard", loudness: "off" }),
];
