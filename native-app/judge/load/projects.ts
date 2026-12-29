import { spawnSync } from "node:child_process";
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";

import type { Item, Media, Project } from "../../../packages/core/src/timeline/types.ts";
import { BACKGROUND_4K, makeFootage4k, makePlain720 } from "./media.ts";
import { PROJECTS, REFERENCE } from "./paths.ts";

const FOOTAGE_FRAMES = 20 * 60;
const MANY = { cuts: 1000, titles: 500, overlays: 300, sounds: 200, cutFrames: 15, mediaSeconds: 60 };
const MOTION_PAGE = "graphics/motion.html";
const MOTION_SCRIPT = "graphics/motion.js";
const MOTION = { seconds: 28, fps: 60, width: 1080, height: 1350 } as const;

export type ProjectName = "heavy" | "many-items" | "footage" | "stack" | "motion";
export const projectDir = (name: ProjectName) => join(PROJECTS, `${name}.uncut`);

const footageMedia = (path: string): Media => ({
  id: "footage",
  kind: "video",
  name: BACKGROUND_4K.file,
  path,
  probe: {
    frames: BACKGROUND_4K.seconds * BACKGROUND_4K.fps,
    fps: BACKGROUND_4K.fps,
    width: BACKGROUND_4K.width,
    height: BACKGROUND_4K.height,
    hasAudio: true,
    colour: { transfer: "bt709", primaries: "bt709", matrix: "bt709", bitDepth: 10 },
  },
});

function footageProject(path: string): Project {
  return {
    format: "uncut/0",
    name: "Footage",
    canvas: { width: 3840, height: 2160, fps: 60 },
    textLooks: 1,
    media: [footageMedia(path)],
    tracks: [
      { id: "main", kind: "video", role: "main", name: "Main", items: [{ id: "clip", type: "clip", media: "footage", in: 0, duration: FOOTAGE_FRAMES }] },
    ],
  };
}

function stackProject(path: string): Project {
  const overlay = (index: number) => ({
    id: `overlay-${index}`,
    kind: "video" as const,
    name: `Overlay ${index}`,
    items: [
      {
        id: `layer-${index}`,
        type: "clip" as const,
        media: "footage",
        in: index * 45,
        start: 0,
        duration: FOOTAGE_FRAMES,
        mute: true,
        transform: { x: 120 + ((index - 1) % 2) * 1860, y: 120 + Math.floor((index - 1) / 2) * 1000, w: 1720, h: 920, fit: "cover" as const, radius: 40 },
        effects: [
          { module: "effect.look", params: { look: "film" } },
          { module: "effect.sharpen", params: { amount: 0.6 } },
        ],
      },
    ],
  });
  const title = (id: string, start: number, y: number): Item => ({
    id,
    type: "text",
    start,
    duration: FOOTAGE_FRAMES / 2,
    text: "Five layers at once",
    transform: { x: 400, y },
    style: { preset: "text.title", size: 180 },
  });
  const base = footageProject(path);
  return {
    ...base,
    name: "Stack",
    tracks: [
      { id: "text", kind: "text", name: "Text", items: [title("title-1", 0, 900), title("title-2", FOOTAGE_FRAMES / 2, 1500)] },
      ...[1, 2, 3, 4].map(overlay),
      ...base.tracks,
    ],
  };
}

function manyItemsProject(path: string): Project {
  const length = MANY.cuts * MANY.cutFrames;
  const mediaFrames = MANY.mediaSeconds * 30;
  const spread = (count: number, index: number) => 60 + Math.floor((index * (length - 120)) / count);
  const inPoint = (index: number) => (index * 37) % (mediaFrames - 60);
  const cuts = Array.from({ length: MANY.cuts }, (_, i): Item => ({ id: `cut-${i}`, type: "clip", media: "plain", in: inPoint(i), duration: MANY.cutFrames }));
  const titles = Array.from({ length: MANY.titles }, (_, i): Item => ({
    id: `title-${i}`,
    type: "text",
    start: spread(MANY.titles, i),
    duration: 20,
    text: `Line ${i}`,
    style: { preset: "text.title", size: 96 },
  }));
  const overlays = Array.from({ length: MANY.overlays }, (_, i): Item => ({
    id: `overlay-${i}`,
    type: "clip",
    media: "plain",
    in: inPoint(i),
    start: spread(MANY.overlays, i),
    duration: 30,
    mute: true,
    transform: { x: 1280, y: 60, w: 560, h: 315, fit: "cover" },
  }));
  const sounds = Array.from({ length: MANY.sounds }, (_, i): Item => ({
    id: `sound-${i}`,
    type: "audio",
    media: "plain",
    in: inPoint(i),
    start: spread(MANY.sounds, i),
    duration: 45,
    gainDb: -12,
  }));
  return {
    format: "uncut/0",
    name: "Many items",
    canvas: { width: 1920, height: 1080, fps: 30 },
    textLooks: 1,
    media: [{ id: "plain", kind: "video", name: "plain-720p30.mp4", path, probe: { frames: mediaFrames, fps: 30, width: 1280, height: 720, hasAudio: true } }],
    tracks: [
      { id: "text", kind: "text", name: "Text", items: titles },
      { id: "overlay", kind: "video", name: "Overlay", items: overlays },
      { id: "main", kind: "video", role: "main", name: "Main", items: cuts },
      { id: "sound", kind: "audio", name: "Sound", items: sounds },
    ],
  };
}

function motionProject(): Project {
  const duration = MOTION.seconds * MOTION.fps;
  return {
    format: "uncut/0",
    name: "Motion",
    canvas: { width: MOTION.width, height: MOTION.height, fps: MOTION.fps },
    media: [],
    tracks: [
      { id: "graphics", kind: "video", name: "Graphics", items: [{ id: "film", type: "graphic", src: MOTION_PAGE, start: 0, duration }] },
      {
        id: "main",
        kind: "video",
        role: "main",
        name: "Main",
        items: [{ id: "ground", type: "component", component: "component.solid", duration, props: { color: "#000000" } }],
      },
    ],
  };
}

/** The same film as a script instead of HTML, which the native app doesn't draw. */
export function drawWithScripts(dir: string) {
  const file = join(dir, "project.json");
  const text = readFileSync(file, "utf8");
  if (!text.includes(MOTION_PAGE)) return;
  writeFileSync(file, text.replaceAll(MOTION_PAGE, MOTION_SCRIPT));
  cpSync(join(import.meta.dirname, "../scenes/motion-film.js"), join(dir, MOTION_SCRIPT));
}

function writeProject(name: ProjectName, project: Project) {
  const dir = projectDir(name);
  mkdirSync(join(dir, "media"), { recursive: true });
  if (!existsSync(join(dir, "project.json"))) writeFileSync(join(dir, "project.json"), JSON.stringify(project, null, 1));
  return dir;
}

/** The scene of heavy-scene-app.test.ts, taken from a run of that test. */
export function adoptHeavyProject(kept: string) {
  const media = join(PROJECTS, "heavy-media");
  mkdirSync(media, { recursive: true });
  const project = JSON.parse(readFileSync(join(kept, "project.json"), "utf8")) as Project;
  const moved = project.media.map((entry) => {
    const path = join(media, basename(entry.path));
    copyFileSync(entry.path, path);
    return { ...entry, path };
  });
  writeProject("heavy", { ...project, media: moved });
}

function makeHeavyProject() {
  const env = { ...process.env, UNCUT_BENCH_KEEP: "1", UNCUT_HEAVY_PROXIES: "off", UNCUT_HEAVY_SEEKS: "0" };
  const run = spawnSync("node", ["--test", "test/app/heavy-scene-app.test.ts"], { cwd: REFERENCE, env, encoding: "utf8" });
  const kept = /heavy project kept at (.+)$/m.exec(run.stdout)?.[1];
  if (!kept) throw new Error(`the heavy scene test kept no project:\n${run.stdout.slice(-2000)}`);
  adoptHeavyProject(kept);
  console.log(`the heavy scene was copied; its first copy can go: ${kept}`);
}

export function prepareProjects() {
  mkdirSync(PROJECTS, { recursive: true });
  const footage = makeFootage4k(PROJECTS);
  const plain = makePlain720(PROJECTS, MANY.mediaSeconds);
  writeProject("footage", footageProject(footage));
  writeProject("stack", stackProject(footage));
  writeProject("many-items", manyItemsProject(plain));
  const motion = writeProject("motion", motionProject());
  mkdirSync(join(motion, "graphics"), { recursive: true });
  cpSync(join(import.meta.dirname, "motion-graphic.html"), join(motion, MOTION_PAGE));
  if (!existsSync(projectDir("heavy"))) makeHeavyProject();
}
