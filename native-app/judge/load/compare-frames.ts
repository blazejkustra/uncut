import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import type { ExportCase } from "./export-cases.ts";
import { picturesOf } from "./export-likeness.ts";
import { exportCase, fileOf } from "./export-runs.ts";
import { pictureFaults } from "./export-verdict.ts";
import { savePicture } from "./frame-exports.ts";
import { startNativeServer } from "./native-server.ts";
import { OUTPUT } from "./paths.ts";

/**
 * Exports each project of native-reference/frames-sited with uncut-server --release and compares the
 * picture with the one of the TypeScript app's export. All of the picture counts, also for texts.
 */
const FRAMES = join(OUTPUT, "frames-sited");
const only = process.argv[2] ?? "";

const projectOf = (name: string): ExportCase => ({
  name,
  project: join(FRAMES, `${name}.uncut`),
  pictures: "footage",
  request: { quality: "high", loudness: "off", video: { codec: "prores4444" } },
});

const frames = JSON.parse(readFileSync(join(FRAMES, "index.json"), "utf8")) as ReadonlyArray<{ name: string; frame: number }>;
const chosen = frames.filter(({ name }) => name.includes(only));
const scratch = realpathSync(mkdtempSync(join(tmpdir(), "uncut-frames-")));
const folder = join(scratch, "native");
mkdirSync(folder);
const server = await startNativeServer(folder);
let agreeing = 0;
try {
  for (const { name, frame } of chosen) {
    const entry = projectOf(name);
    const warnings = await exportCase(server.client, entry, folder);
    const own = join(scratch, `${name}.png`);
    savePicture(fileOf(entry, folder), frame, own);
    const pictures = picturesOf(join(FRAMES, `${name}.png`), own, scratch);
    const faults = pictureFaults(entry.pictures, pictures);
    agreeing += faults.length ? 0 : 1;
    const numbers = `SSIM ${pictures.leastSimilarity.toFixed(4)}, colour ${pictures.colour}`;
    console.log([faults.length ? "FAIL" : "ok  ", name, numbers, ...faults, ...warnings].join("  "));
    rmSync(fileOf(entry, folder));
  }
} finally {
  server.client.close();
  await server.stop();
  rmSync(scratch, { recursive: true, force: true });
}
console.log(`${agreeing} of ${chosen.length} exported pictures agree`);
process.exit(agreeing === chosen.length ? 0 : 1);
