import { copyFileSync, cpSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import type { Item, Media, Project } from "../../../packages/core/src/timeline/types.ts";
import { runExport } from "./export-job.ts";
import { withEditingFfmpeg } from "./ffmpeg-shim.ts";
import { ffmpeg } from "./media.ts";
import { connect, startReferenceServer } from "./reference-server.ts";

/**
 * Stills as the TypeScript app exports them. The projects, their media and the pictures are committed.
 * The app lays layers over each other in 8-bit YUV, which is up to 3 levels off for a half transparent
 * picture. It finds an ffmpeg that does the same with 10 bits.
 */
const IN_10_BITS = ["s/format=yuva444p/&10le/g", "s/format=yuv444p/&10le/g", "s/format=yuv444:/format=yuv444p10:/g", "s/10le10le/10le/g"];

const [mediaSet] = process.argv.slice(2);
if (!mediaSet) throw new Error("usage: still-exports.ts <folder that make-set.ts printed>");
const OUTPUT = resolve(import.meta.dirname, "../pictures");
const FRAME = 10;
const DRAWING = `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 400 300">
  <defs>
    <linearGradient id="sky" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffcf70"/><stop offset="1" stop-color="#c02f6b"/></linearGradient>
    <clipPath id="hole"><circle cx="280" cy="150" r="70"/></clipPath>
    <path id="wave" d="M20 220 C 80 120 140 320 200 220 S 320 120 380 220" fill="none"/>
  </defs>
  <rect width="400" height="300" rx="30" fill="url(#sky)"/>
  <g clip-path="url(#hole)"><rect x="200" y="60" width="170" height="90" fill="#123a5c"/><rect x="200" y="150" width="170" height="90" fill="#fff" opacity="0.5"/></g>
  <use xlink:href="#wave" stroke="#fff" stroke-width="10" stroke-linecap="round" stroke-dasharray="30 16"/>
  <path d="M60 60h80v80h-80z M80 80h40v40h-40z" fill="#0c1a2b" fill-rule="evenodd"/>
</svg>
`;

interface StillCase {
  readonly name: string;
  readonly file: string;
  readonly size: readonly [number, number];
  readonly item?: Partial<Item>;
}

const boxed = (transform: NonNullable<Item["transform"]>) => ({ transform });
const CASES: ReadonlyArray<StillCase> = [
  { name: "still-plain", file: "still.png", size: [640, 360] },
  { name: "still-clear", file: "clear.png", size: [200, 100], item: boxed({ x: 160, y: 90, w: 640, h: 320 }) },
  { name: "still-turned", file: "turned.jpg", size: [600, 800] },
  { name: "still-mirrored", file: "mirrored.jpg", size: [800, 600] },
  { name: "still-drawing", file: "drawing.svg", size: [400, 300], item: boxed({ x: 500, y: 60, w: 400, h: 420, fit: "contain" }) },
  { name: "still-drawing-cut", file: "drawing.svg", size: [400, 300], item: boxed({ x: 120, y: 100, w: 640, h: 300, radius: 40 }) },
];

function writeMedia(file: string, to: string) {
  if (file === "drawing.svg") return writeFileSync(to, DRAWING);
  if (file !== "mirrored.jpg") return copyFileSync(join(mediaSet!, file), to);
  const picture = readFileSync(join(mediaSet!, "turned.jpg"));
  const tag = picture.indexOf(Buffer.from("0112000300000001", "hex"));
  picture.writeUInt16BE(2, tag + 8);
  writeFileSync(to, picture);
}

function writeCase({ name, file, size: [width, height], item }: StillCase): string {
  const folder = join(OUTPUT, `${name}.uncut`);
  mkdirSync(join(folder, "media"), { recursive: true });
  writeMedia(file, join(folder, "media", file));
  const media: Media = { id: "picture", kind: "image", name: file, path: `media/${file}`, probe: { width, height } };
  const ground: Item = { id: "ground", type: "component", component: "component.solid", duration: 20, props: { color: "#1b3a57", to: "#5a2a4d", angle: 135 } };
  const still: Item = { id: "still", type: "clip", media: "picture", start: 0, in: 0, duration: 20, ...item };
  const project: Project = {
    format: "uncut/0",
    name,
    canvas: { width: 960, height: 540, fps: 30, background: "#20242c" },
    textLooks: 1,
    media: [media],
    tracks: [
      { id: "over", kind: "video", name: "Over", items: [still] },
      { id: "main", kind: "video", role: "main", name: "Main", items: [ground] },
    ],
  };
  writeFileSync(join(folder, "project.json"), JSON.stringify(project, null, 1));
  return folder;
}

const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-stills-")));
const server = await withEditingFfmpeg(folder, IN_10_BITS, () => startReferenceServer(folder));
const client = await connect(server.ready.port, server.ready.token);
try {
  for (const entry of CASES) {
    const copy = join(folder, `${entry.name}.uncut`);
    cpSync(writeCase(entry), copy, { recursive: true });
    await client.ok("project.open", { dir: copy });
    const output = join(folder, `${entry.name}.mov`);
    const job = await runExport(client, { output, quality: "high", loudness: "off", overwrite: true, video: { codec: "prores4444" } });
    await client.ok("project.close");
    const toRgb = "scale=in_color_matrix=bt709:in_range=tv:out_range=pc:flags=accurate_rnd+full_chroma_int,format=rgb24";
    ffmpeg(["-i", output, "-vf", `select=eq(n\\,${FRAME}),${toRgb}`, "-frames:v", "1", join(OUTPUT, `${entry.name}.png`)]);
    console.log(entry.name, (job.warnings ?? []).join(" "));
  }
} finally {
  client.close();
  await server.stop();
  rmSync(folder, { recursive: true, force: true });
}
