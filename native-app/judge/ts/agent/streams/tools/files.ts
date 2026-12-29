import { execFileSync } from "node:child_process";
import { mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { keepSpeech } from "../measured.ts";
import type { Play } from "../play.ts";

const QUIET = ["-hide_banner", "-loglevel", "error", "-y", "-threads", "2", "-filter_threads", "2"];
/** Small films that don't say their colours are read as SMPTE-C by one app and as BT.709 by the other. */
const COLOURS = ["-vf", "scale=out_color_matrix=bt709:out_range=tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];
const PICTURE = [...COLOURS, "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-threads", "2"];
const SOUND = ["-c:a", "aac", "-b:a", "96k"];

const PICTURES = {
  take: "testsrc2=s=640x360:r=30:d=6",
  warm: "gradients=s=640x360:r=30:d=4:c0=0xd08040:c1=0x603018:x0=0:y0=0:x1=639:y1=359:speed=0.00001:seed=1",
  cool: "gradients=s=640x360:r=30:d=4:c0=0x4080d0:c1=0x183060:x0=0:y0=0:x1=639:y1=359:speed=0.00001:seed=1",
} as const;
const HUM = "sine=f=220:r=48000:d=6,volume=0.4";
const SONG = "sine=f=440:r=48000:d=12,tremolo=f=2:d=0.9,volume=0.7";

export type Made = keyof typeof PICTURES | "song" | "still";

function run(file: string, args: ReadonlyArray<string>) {
  mkdirSync(dirname(file), { recursive: true });
  execFileSync("ffmpeg", [...QUIET, ...args, file]);
}

function make(file: string, what: Made) {
  if (what === "song") return run(file, ["-f", "lavfi", "-i", SONG, "-ac", "2"]);
  if (what === "still") return run(file, ["-f", "lavfi", "-i", "color=c=0x3366cc:s=320x240", "-frames:v", "1"]);
  if (what !== "take") return run(file, ["-f", "lavfi", "-i", PICTURES[what], ...PICTURE]);
  run(file, ["-f", "lavfi", "-i", PICTURES.take, "-f", "lavfi", "-i", HUM, ...PICTURE, ...SOUND]);
}

/** Puts files that ffmpeg made at these places of the conversation's folder. */
export function putMedia(play: Play, files: Readonly<Record<string, Made>>) {
  for (const [name, what] of Object.entries(files)) make(play.path(name), what);
}

/** What is said over the test card. */
export const sayOverTake = (play: Play, name: string) =>
  keepSpeech(play, play.path(name), 6, [
    ["This", 0.2, 0.4],
    ["is", 0.4, 0.5],
    ["um", 0.6, 0.9],
    ["a", 1, 1.1],
    ["test", 1.1, 1.4],
    ["card.", 1.4, 1.8],
    ["It", 2.6, 2.7],
    ["counts", 2.7, 3.1],
    ["the", 3.1, 3.2],
    ["frames.", 3.2, 3.7],
  ]);

export function putText(play: Play, files: Readonly<Record<string, string>>) {
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(dirname(play.path(name)), { recursive: true });
    writeFileSync(play.path(name), text);
  }
}

export function putLink(play: Play, name: string, target: string) {
  mkdirSync(dirname(play.path(name)), { recursive: true });
  symlinkSync(target.startsWith("/") ? target : play.path(target), play.path(name));
}

/** Another project beside the film, with a brief, a graphic, footage and links that lead away. */
export function putOtherProject(play: Play) {
  const at = (name: string) => `Other.uncut/${name}`;
  const project = {
    format: "uncut/0",
    name: "Other",
    canvas: { width: 1080, height: 1920, fps: 25 },
    media: [],
    tracks: [
      { id: "main", kind: "video", name: "Main", items: [] },
      {
        id: "text",
        kind: "text",
        name: "Words",
        role: "captions",
        items: [{ id: "a", type: "text", start: 0, duration: 30, text: "Hi", style: { preset: "text.title" } }],
      },
    ],
  };
  putText(play, {
    [at("project.json")]: JSON.stringify(project),
    [at("brief.json")]: JSON.stringify({
      film: "Another film",
      audience: "Cyclists",
      duration: "30 s",
      formats: ["9:16"],
      assets: ["Bike"],
      notes: "secret plans",
    }),
    [at("graphics/card.html")]: "<div>Card</div>",
    [at("graphics/notes.txt")]: "not a graphic",
    [at("graphics/large.html")]: "x".repeat(70_000),
    [at("media/clip.txt")]: "footage",
    [at("agent/session.json")]: "{}",
    "home/secret.txt": "a secret",
  });
  putLink(play, at("graphics/away.html"), "home/secret.txt");
  putLink(play, at("graphics/nowhere.html"), "home/nothing.txt");
}

export const mediaOf = (play: Play, id: string, kind: "video" | "audio" | "image", file: string, probe: Record<string, unknown>) => ({
  op: "add_media",
  media: { id, kind, name: join(file).split("/").at(-1), path: play.path(file), probe },
});
