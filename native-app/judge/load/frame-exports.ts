import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import type { Media } from "../../../packages/core/src/timeline/types.ts";
import type { ExportRequest } from "./app.ts";
import { runExport, type Client } from "./export-job.ts";
import { ffmpeg } from "./media.ts";
import type { FrameCase, MixCase } from "./reference-cases.ts";
import type { MediaId } from "./reference-media.ts";

export type MediaSet = Record<MediaId, Media>;

export function writeCase(folder: string, entry: FrameCase | MixCase, media: MediaSet) {
  const dir = join(folder, `${entry.name}.uncut`);
  mkdirSync(join(dir, "media"), { recursive: true });
  writeFileSync(join(dir, "project.json"), JSON.stringify({ ...entry.project, media: entry.uses.map((id) => media[id]) }, null, 1));
  return dir;
}

export async function exportProject(client: Client, dir: string, request: ExportRequest) {
  await client.ok("project.open", { dir });
  const job = await runExport(client, request);
  await client.ok("project.close");
  return job.warnings ?? [];
}

export function savePicture(movie: string, frame: number, picture: string) {
  const toRgb = "scale=in_color_matrix=bt709:in_range=tv:out_range=pc:flags=accurate_rnd+full_chroma_int,format=rgb24";
  ffmpeg(["-i", movie, "-vf", `select=eq(n\\,${frame}),${toRgb}`, "-frames:v", "1", picture]);
}

/** Writes each case's project and its picture into `to`. The movies go to `scratch`. */
export async function exportFrames(client: Client, cases: ReadonlyArray<FrameCase>, media: MediaSet, to: string, scratch: string) {
  const index: Array<unknown> = [];
  for (const entry of cases) {
    const movie = join(scratch, "frame.mov");
    const warnings = await exportProject(client, writeCase(to, entry, media), {
      output: movie,
      quality: "high",
      loudness: "off",
      overwrite: true,
      video: { codec: "prores4444" },
    });
    savePicture(movie, entry.frame, join(to, `${entry.name}.png`));
    index.push({ name: entry.name, frame: entry.frame, warnings });
    console.log(entry.name, warnings.join(" "));
  }
  writeFileSync(join(to, "index.json"), JSON.stringify(index, null, 1));
}
