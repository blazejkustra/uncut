import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import type { ExportRequest } from "./app.ts";
import { runExport, type Client } from "./export-job.ts";
import { ffmpeg } from "./media.ts";
import { OUTPUT } from "./paths.ts";
import { FRAME_CASES, MIX_CASES, type FrameCase, type MixCase } from "./reference-cases.ts";
import { makeReferenceMedia } from "./reference-media.ts";
import { connect, startReferenceServer } from "./reference-server.ts";

const media = makeReferenceMedia(join(OUTPUT, "media"));

function writeCase(kind: "frames" | "mixes", entry: FrameCase | MixCase) {
  const dir = join(OUTPUT, kind, `${entry.name}.uncut`);
  mkdirSync(join(dir, "media"), { recursive: true });
  writeFileSync(join(dir, "project.json"), JSON.stringify({ ...entry.project, media: entry.uses.map((id) => media[id]) }, null, 1));
  return dir;
}

async function exportProject(client: Client, dir: string, request: ExportRequest) {
  await client.ok("project.open", { dir });
  const job = await runExport(client, request);
  await client.ok("project.close");
  return job.warnings ?? [];
}

function savePicture(movie: string, frame: number, picture: string) {
  const toRgb = "scale=in_color_matrix=bt709:in_range=tv:out_range=pc:flags=accurate_rnd+full_chroma_int,format=rgb24";
  ffmpeg(["-i", movie, "-vf", `select=eq(n\\,${frame}),${toRgb}`, "-frames:v", "1", picture]);
}

async function exportFrames(client: Client, folder: string) {
  const index: Array<unknown> = [];
  for (const entry of FRAME_CASES) {
    const movie = join(folder, "frame.mov");
    const warnings = await exportProject(client, writeCase("frames", entry), {
      output: movie,
      quality: "high",
      loudness: "off",
      overwrite: true,
      video: { codec: "prores4444" },
    });
    savePicture(movie, entry.frame, join(OUTPUT, "frames", `${entry.name}.png`));
    index.push({ name: entry.name, frame: entry.frame, warnings });
    console.log(entry.name, warnings.join(" "));
  }
  writeFileSync(join(OUTPUT, "frames", "index.json"), JSON.stringify(index, null, 1));
}

async function exportMixes(client: Client, folder: string) {
  const index: Array<unknown> = [];
  for (const entry of MIX_CASES) {
    const movie = join(folder, "mix.mov");
    const warnings = await exportProject(client, writeCase("mixes", entry), {
      output: movie,
      quality: "draft",
      loudness: entry.loudness,
      overwrite: true,
      video: { codec: "prores422" },
    });
    ffmpeg(["-i", movie, "-vn", "-c:a", "copy", join(OUTPUT, "mixes", `${entry.name}.wav`)]);
    index.push({ name: entry.name, loudness: entry.loudness, warnings });
    console.log(entry.name, warnings.join(" "));
  }
  writeFileSync(join(OUTPUT, "mixes", "index.json"), JSON.stringify(index, null, 1));
}

const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-reference-")));
const server = await startReferenceServer(folder);
const client = await connect(server.ready.port, server.ready.token);
try {
  await exportFrames(client, folder);
  await exportMixes(client, folder);
} finally {
  client.close();
  await server.stop();
  if (existsSync(folder)) rmSync(folder, { recursive: true, force: true });
}
