import { mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { startSitedServer } from "./ffmpeg-shim.ts";
import { exportFrames } from "./frame-exports.ts";
import { OUTPUT } from "./paths.ts";
import { FRAME_CASES } from "./reference-cases.ts";
import { makeReferenceMedia } from "./reference-media.ts";
import { connect } from "./reference-server.ts";

const KINDS = ["video-", "text-"];
const TO = join(OUTPUT, "frames-sited");

const media = makeReferenceMedia(join(OUTPUT, "media"));
const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-sited-")));
const server = await startSitedServer(folder);
const client = await connect(server.ready.port, server.ready.token);
try {
  mkdirSync(TO, { recursive: true });
  const cases = FRAME_CASES.filter((entry) => KINDS.some((kind) => entry.name.startsWith(kind)));
  await exportFrames(client, cases, media, TO, folder);
} finally {
  client.close();
  await server.stop();
  rmSync(folder, { recursive: true, force: true });
}
