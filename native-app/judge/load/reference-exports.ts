import { existsSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import type { Client } from "./export-job.ts";
import { exportFrames, exportProject, writeCase } from "./frame-exports.ts";
import { ffmpeg } from "./media.ts";
import { OUTPUT } from "./paths.ts";
import { FRAME_CASES, MIX_CASES } from "./reference-cases.ts";
import { makeReferenceMedia } from "./reference-media.ts";
import { connect, startReferenceServer } from "./reference-server.ts";

const media = makeReferenceMedia(join(OUTPUT, "media"));

async function exportMixes(client: Client, folder: string) {
  const index: Array<unknown> = [];
  for (const entry of MIX_CASES) {
    const movie = join(folder, "mix.mov");
    const warnings = await exportProject(client, writeCase(join(OUTPUT, "mixes"), entry, media), {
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
  await exportFrames(client, FRAME_CASES, media, join(OUTPUT, "frames"), folder);
  await exportMixes(client, folder);
} finally {
  client.close();
  await server.stop();
  if (existsSync(folder)) rmSync(folder, { recursive: true, force: true });
}
