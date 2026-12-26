import { mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { withEditingFfmpeg } from "./ffmpeg-shim.ts";
import { exportFrames } from "./frame-exports.ts";
import { OUTPUT } from "./paths.ts";
import { FRAME_CASES } from "./reference-cases.ts";
import { makeReferenceMedia } from "./reference-media.ts";
import { connect, startReferenceServer } from "./reference-server.ts";

/**
 * Frames exported by the TypeScript app with the place of the colour samples named to ffmpeg. Its
 * scale filter reads every 4:2:0 picture as if they lay in the middle, also when the frames say
 * "left", as H.264 and HEVC do. Its tone mapping looks up no place at all, so the samples are spread
 * before it. The app stays as it is: it finds an ffmpeg that completes its graphs.
 */
const NAME_THE_PLACE = [
  "s/scale=/scale=in_chroma_loc=left:/g",
  "s/scale=[^,]*intent=perceptual/scale=in_chroma_loc=left,format=yuv444p10le,&/g",
];

const KINDS = ["video-", "text-"];
const TO = join(OUTPUT, "frames-sited");

const media = makeReferenceMedia(join(OUTPUT, "media"));
const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-sited-")));
const server = await withEditingFfmpeg(folder, NAME_THE_PLACE, () => startReferenceServer(folder));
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
