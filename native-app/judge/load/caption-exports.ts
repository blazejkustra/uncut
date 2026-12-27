import { mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { CAPTION_STYLES, planMakeCaptions } from "../../../packages/core/src/text/captions.ts";
import type { Item, Project, Track } from "../../../packages/core/src/timeline/types.ts";
import { exportFrames } from "./frame-exports.ts";
import { OUTPUT } from "./paths.ts";
import type { FrameCase } from "./reference-cases.ts";
import { makeReferenceMedia, type MediaId } from "./reference-media.ts";
import { connect, startReferenceServer } from "./reference-server.ts";

/** Pictures of the eight caption styles by the TypeScript app, and the lines of judge/captions.tsv for them. */

const LENGTH = 60;
const FRAMES = [10, 34];
const SPEECH: MediaId = "speech";
const TO = join(OUTPUT, "captions");
const SAID = ["The", "harbour", "is", "quiet", "before", "dawn"];
const WORDS = SAID.map((text, index) => ({ text, start: index * 0.3, end: index * 0.3 + 0.28 }));
const TRANSCRIPT = { words: WORDS, segments: [{ start: 0, end: 1.78, words: [0, SAID.length] as const }], seconds: 2, language: "en" };

const media = makeReferenceMedia(join(OUTPUT, "media"));

function captions(project: Omit<Project, "media">, style: string): Item {
  const plan = planMakeCaptions({ ...project, media: [media[SPEECH]] }, { media: media[SPEECH].id, transcript: TRANSCRIPT, captionStyle: style });
  if ("problem" in plan) throw new Error(plan.problem);
  for (const op of plan.ops) if (op.op === "insert_item") return op.item;
  throw new Error(`no captions in the ${style} style`);
}

function film(style: string, frame: number): FrameCase {
  const ground: Item = {
    id: "ground",
    type: "component",
    component: "component.solid",
    duration: LENGTH,
    props: { color: "#1b3a57", to: "#5a2a4d", angle: 135 },
  };
  const voice: Item = { id: "voice", type: "audio", media: media[SPEECH].id, in: 0, start: 0, duration: LENGTH };
  const heard: ReadonlyArray<Track> = [
    { id: "main", kind: "video", role: "main", name: "Main", items: [ground] },
    { id: "voices", kind: "audio", name: "Voice", items: [voice] },
  ];
  const project = { format: "uncut/0", name: style, canvas: { width: 1920, height: 1080, fps: 30 }, textLooks: 1, tracks: heard } as const;
  const over: Track = { id: "captions", kind: "text", name: "Captions", items: [captions(project, style)] };
  return { name: `captions-${style}-${frame}`, frame, uses: [SPEECH], project: { ...project, tracks: [over, ...heard] } };
}

const cases = CAPTION_STYLES.flatMap(({ id }) => FRAMES.map((frame) => film(id, frame)));
const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-captions-")));
const server = await startReferenceServer(folder);
const client = await connect(server.ready.port, server.ready.token);
try {
  mkdirSync(TO, { recursive: true });
  await exportFrames(client, cases, media, TO, folder);
  for (const entry of cases) console.log([entry.name, entry.frame, "text"].join("\t"));
} finally {
  client.close();
  await server.stop();
  rmSync(folder, { recursive: true, force: true });
}
