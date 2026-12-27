import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import type { Item } from "../../../packages/core/src/timeline/types.ts";
import { startExactServer } from "./ffmpeg-shim.ts";
import { exportProject, savePicture, writeCase } from "./frame-exports.ts";
import { OUTPUT } from "./paths.ts";
import type { FrameCase } from "./reference-cases.ts";
import { makeReferenceMedia, type MediaId } from "./reference-media.ts";
import { connect } from "./reference-server.ts";

/** Pictures of every shader effect of the catalogue by the TypeScript app, and the lines of judge/shaders.tsv for them. */

const CATALOGUE = join(import.meta.dirname, "../../../plugins/catalog");
const PLUGINS = ["typegpu-effects", "uncut-example-kit", "_shader-template"];
const TO = join(OUTPUT, "shaders");
const FILM = "shaders";
const LENGTH = 60;
const MOMENT = 41;

type Values = Record<string, unknown>;
type Effect = NonNullable<Item["effects"]>[number];
interface Shader {
  readonly id: string;
  readonly name: string;
  readonly wgsl: string;
  readonly params: ReadonlyArray<unknown>;
}
interface Look {
  readonly name: string;
  readonly media: MediaId;
  readonly effects: ReadonlyArray<Effect>;
  readonly more?: Partial<Item>;
}

const shadersOf = (plugin: string): ReadonlyArray<Shader> => JSON.parse(readFileSync(join(CATALOGUE, plugin, "uncut.module.json"), "utf8")).contributes.shaders;
const SHADERS = PLUGINS.flatMap(shadersOf);

const nameOf = (shader: Shader) => shader.id.split(".").at(-1)!;
const effect = ({ id, name, wgsl, params }: Shader, values: Values = {}): Effect =>
  ({ module: "effect.shader", params: { shader: id, name, wgsl, fields: params, values } }) as Effect;
const named = (name: string, values?: Values) => effect(SHADERS.find((shader) => nameOf(shader) === name)!, values);

/** Values far from those a shader starts with. */
const STRONG: Record<string, Values> = {
  ripple: { amplitude: 0.04, wavelength: 0.3, centerX: 0.2, centerY: 0.8 },
  "rgb-shift": { amount: 30, breathe: 1, spin: 2 },
  halftone: { cell: 24, angle: 20, color: true },
  crt: { lines: 120, strength: 0.8, curve: 0.9, flicker: 0.2, glow: "#ff3c00" },
  spotlight: { strength: 1, radius: 0.3, tint: "#3a0b1a", breathe: true },
  duotone: { amount: 0.7, dark: "#003322", light: "#ff66d1" },
};
const COVERING: Partial<Item> = { transform: { x: 300, y: 60, w: 500, h: 600, radius: 40, fit: "cover" } };
const SLOW: Partial<Item> = { speed: 0.5, transform: { x: 160, y: 90, w: 960, h: 540, opacity: 0.7 } };

const LOOKS: ReadonlyArray<Look> = [
  ...SHADERS.map((shader): Look => ({ name: nameOf(shader), media: "pattern", effects: [effect(shader)] })),
  ...SHADERS.map((shader): Look => ({ name: `${nameOf(shader)}-strong`, media: "colours", effects: [effect(shader, STRONG[nameOf(shader)])] })),
  { name: "ripple-in-a-box", media: "pattern", effects: [named("ripple", { amplitude: 0.04 })], more: COVERING },
  { name: "crt-in-a-box", media: "portrait", effects: [named("crt")], more: COVERING },
  { name: "rgb-shift-slow", media: "pattern", effects: [named("rgb-shift")], more: SLOW },
  { name: "three-at-once", media: "colours", effects: [named("ripple"), named("duotone"), named("spotlight")] },
];

const item = ({ name, media, effects, more }: Look, index: number): Item => ({
  id: name,
  type: "clip",
  media,
  in: 30,
  start: index * LENGTH,
  duration: LENGTH,
  effects,
  ...more,
});

const film: FrameCase = {
  name: FILM,
  frame: 0,
  uses: [...new Set(LOOKS.map((look) => look.media))],
  project: {
    format: "uncut/0",
    name: FILM,
    canvas: { width: 1280, height: 720, fps: 30, background: "#20242c" },
    textLooks: 1,
    tracks: [
      { id: "over", kind: "video", name: "Over", items: LOOKS.map(item) },
      { id: "main", kind: "video", role: "main", name: "Main", items: [] },
    ],
  },
};

const media = makeReferenceMedia(join(OUTPUT, "media"));
const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-shaders-")));
const server = await startExactServer(folder);
const client = await connect(server.ready.port, server.ready.token);
try {
  mkdirSync(TO, { recursive: true });
  const movie = join(folder, "film.mov");
  const warnings = await exportProject(client, writeCase(TO, film, media), {
    output: movie,
    quality: "high",
    loudness: "off",
    overwrite: true,
    video: { codec: "prores4444" },
  });
  for (const warning of warnings) console.error(warning);
  for (const [index, { name }] of LOOKS.entries()) {
    const frame = index * LENGTH + MOMENT;
    savePicture(movie, frame, join(TO, `shader-${name}.png`));
    console.log([`shader-${name}`, frame, "effect", FILM].join("\t"));
  }
} finally {
  client.close();
  await server.stop();
  rmSync(folder, { recursive: true, force: true });
}
