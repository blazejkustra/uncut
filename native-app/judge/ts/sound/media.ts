import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, renameSync } from "node:fs";
import { join } from "node:path";

import type { Media } from "../lib/core.ts";

export function ffmpeg(args: ReadonlyArray<string>) {
  execFileSync("ffmpeg", ["-v", "error", "-y", "-filter_threads", "2", "-threads", "2", ...args], { stdio: ["ignore", "inherit", "inherit"] });
}

interface Recipe {
  readonly file: string;
  /** One formula of `t` per channel, for ffmpeg's aevalsrc. */
  readonly channels: ReadonlyArray<string>;
  readonly layout: string;
  readonly rate: number;
  readonly seconds: number;
}

const tone = (level: number, hertz: number) => `${level}*sin(2*PI*${hertz}*t)`;
const wav = (file: string, layout: string, channels: ReadonlyArray<string>, more: Partial<Recipe> = {}): Recipe => ({
  file,
  layout,
  channels,
  rate: 48_000,
  seconds: 10,
  ...more,
});

/** The first four are those of judge/load/reference-media.ts, which the recorded exports use. */
export const RECIPES = {
  music: wav("music.wav", "stereo", [`${tone(0.22, 220)}+${tone(0.12, 330)}`, `${tone(0.22, 220)}+${tone(0.12, 440)}`]),
  speech: wav("speech.wav", "mono", ["0.35*sin(2*PI*180*t)*between(mod(t\\,3)\\,0.5\\,1.9)*(0.7+0.3*sin(2*PI*4*t))"]),
  sweep: wav("sweep.wav", "mono", ["0.3*sin(2*PI*(60*t+440*t*t))"]),
  loud: wav("loud.wav", "mono", ["0.95*sin(2*PI*100*t)+0.3*sin(2*PI*1500*t)*between(mod(t\\,1)\\,0\\,0.1)"]),
  /** Short bursts of another pitch every quarter of a second: a shift in time shows at once. */
  ticks: wav("ticks.wav", "stereo", [
    "0.5*sin(2*PI*(500+200*floor(4*t))*t)*lt(mod(t\\,0.25)\\,0.05)",
    "0.4*sin(2*PI*(900+100*floor(4*t))*t)*lt(mod(t\\,0.25)\\,0.05)",
  ]),
  ticks44: wav(
    "ticks-44100.wav",
    "stereo",
    ["0.5*sin(2*PI*(500+200*floor(4*t))*t)*lt(mod(t\\,0.25)\\,0.05)", "0.4*sin(2*PI*(3000+400*floor(4*t))*t)*lt(mod(t\\,0.25)\\,0.05)"],
    { rate: 44_100 },
  ),
  surround: wav("surround.wav", "5.1", [220, 330, 1000, 50, 2500, 4100].map((hertz) => tone(0.2, hertz))),
  short: wav("short.wav", "stereo", [`${tone(0.4, 440)}*(1-t/1.5)`, `${tone(0.4, 660)}*t/1.5`], { seconds: 1.5 }),
  bursts: wav("bursts.wav", "stereo", [
    "(0.2+1.1*lt(mod(t\\,0.7)\\,0.02)+0.8*between(mod(t\\,1.3)\\,0.6\\,0.9))*sin(2*PI*440*t)",
    "(0.2+0.9*between(mod(t\\,1.1)\\,0.3\\,0.35))*sin(2*PI*310*t)+0.5*lt(mod(t\\,0.9)\\,0.2)*sin(2*PI*5200*t)",
  ]),
} satisfies Record<string, Recipe>;
export type MediaId = keyof typeof RECIPES;

const FPS = 30;

export const mediaOf = (id: MediaId): Media => {
  const { file, seconds } = RECIPES[id];
  return { id, name: file, path: file, kind: "audio", probe: { frames: seconds * FPS, hasAudio: true } } as Media;
};

/** What the Rust judge makes the same files with. */
export const recipesAsJson = () => Object.values(RECIPES).map((recipe: Recipe) => ({ file: recipe.file, arguments: argumentsOf(recipe) }));

const argumentsOf = ({ channels, layout, rate, seconds }: Recipe) => [
  ...["-f", "lavfi", "-i", `aevalsrc=exprs='${channels.join("|")}':channel_layout=${layout}:s=${rate}:d=${seconds}`],
  ...["-c:a", "pcm_s16le"],
];

export function makeMedia(folder: string) {
  mkdirSync(folder, { recursive: true });
  for (const { file, arguments: made } of recipesAsJson()) {
    const path = join(folder, file);
    if (existsSync(path)) continue;
    const unfinished = join(folder, `unfinished-${file}`);
    ffmpeg([...made, unfinished]);
    renameSync(unfinished, path);
  }
}
