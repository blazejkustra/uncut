import { mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import type { Item, Project } from "../../../packages/core/src/timeline/types.ts";
import { COMPONENT_FILMS, LENGTH, type ComponentCase } from "./component-cases.ts";
import { exportProject, writeCase } from "./frame-exports.ts";
import { ffmpeg } from "./media.ts";
import { OUTPUT } from "./paths.ts";
import type { FrameCase } from "./reference-cases.ts";
import { makeReferenceMedia } from "./reference-media.ts";
import { connect, startReferenceServer } from "./reference-server.ts";

/** Pictures of every component by the TypeScript app, and the lines of judge/components.tsv for them. */

const CANVAS = { width: 1920, height: 1080, fps: 30, background: "#20242c" };
const TO = join(OUTPUT, "components");
const TO_RGB = "scale=in_color_matrix=bt709:in_range=tv:out_range=pc:flags=accurate_rnd+full_chroma_int,format=rgb24";

const item = (entry: ComponentCase, index: number): Item => {
  const [w, h] = entry.size;
  return {
    id: entry.name,
    type: "component",
    component: `component.${entry.component}`,
    start: index * LENGTH,
    duration: LENGTH,
    props: entry.props,
    transform: entry.transform ?? { x: (CANVAS.width - w) / 2, y: (CANVAS.height - h) / 2, w, h },
    animation: entry.animation,
    keys: entry.keys,
  };
};

function film(name: string, looks: ReadonlyArray<ComponentCase>): FrameCase {
  const ground: Item = {
    id: "ground",
    type: "component",
    component: "component.solid",
    duration: looks.length * LENGTH,
    props: { color: "#1b3a57", to: "#5a2a4d", angle: 135 },
  };
  const project: Omit<Project, "media"> = {
    format: "uncut/0",
    name,
    canvas: CANVAS,
    textLooks: 1,
    tracks: [
      { id: "over", kind: "video", name: "Over", items: looks.map(item) },
      { id: "main", kind: "video", role: "main", name: "Main", items: [ground] },
    ],
  };
  return { name, frame: 0, uses: [...new Set(looks.flatMap((look) => look.uses ?? []))], project };
}

function savePictures(movie: string, pictures: ReadonlyArray<{ frame: number; file: string }>) {
  for (const { frame, file } of pictures) ffmpeg(["-ss", String((frame - 0.25) / CANVAS.fps), "-i", movie, "-vf", TO_RGB, "-frames:v", "1", file]);
}

const [only = ""] = process.argv.slice(2);
const media = makeReferenceMedia(join(OUTPUT, "media"));
const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-components-")));
const server = await startReferenceServer(folder);
const client = await connect(server.ready.port, server.ready.token);
try {
  mkdirSync(TO, { recursive: true });
  for (const [index, looks] of COMPONENT_FILMS.entries()) {
    const name = `film-${index + 1}`;
    if (!name.includes(only)) continue;
    const movie = join(folder, "film.mov");
    const warnings = await exportProject(client, writeCase(TO, film(name, looks), media), {
      output: movie,
      quality: "high",
      loudness: "off",
      overwrite: true,
      video: { codec: "prores4444" },
    });
    for (const warning of warnings) console.error(`${name}: ${warning}`);
    const pictures = looks.flatMap((look, place) =>
      look.frames.map((frame) => ({ look: `${look.name}-${frame}`, frame: place * LENGTH + frame, file: join(TO, `${look.name}-${frame}.png`) })),
    );
    savePictures(movie, pictures);
    rmSync(movie);
    for (const picture of pictures) console.log([picture.look, picture.frame, "component", name].join("\t"));
  }
} finally {
  client.close();
  await server.stop();
  rmSync(folder, { recursive: true, force: true });
}
