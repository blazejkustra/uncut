import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { isDeepStrictEqual, parseArgs } from "node:util";

import { clipsBackwards, createProject, importAll, PATIENCE_MS, startNative, startTypeScript, type Json, type Side } from "./copies-of-footage.ts";
import { picturesOf, soundsOf } from "./export-likeness.ts";
import { ffmpeg } from "./media.ts";
import { OUTPUT, PROJECTS } from "./paths.ts";

const USAGE = `node compare-copies.ts [--set <folder>] [--kept <folder>]
Gives the TypeScript app and uncut-server the same footage and the same clips played backwards, and compares
the copies both make: what media.proxies says, names, facts of the files, pictures, sound and answers over HTTP.
The copies stay in --kept, when it is given.`;

const { values: options } = parseArgs({
  options: {
    set: { type: "string", default: resolve(import.meta.dirname, "../../target/media-set") },
    kept: { type: "string" },
    help: { type: "boolean" },
  },
});
if (options.help) {
  console.log(USAGE);
  process.exit(0);
}

interface Copied {
  readonly states: ReadonlyArray<Json>;
  readonly phases: Record<string, ReadonlyArray<string>>;
  readonly project: string;
}

/**
 * Small copies lose more in the TypeScript app, which also tones HDR after it made it smaller. So these limits
 * only find wrong pictures; what each app's copies keep of the footage is compared by `copy_look --copies`.
 */
const LIMITS = { proxies: { alike: 0.9, colour: 14 }, reversed: { alike: 0.99, colour: 4 } };
const BACKWARDS = [
  { media: "pattern", in: 20, duration: 70 },
  { media: "h264-bframes", in: 0, duration: 40 },
  { media: "h264-29.97", in: 10, duration: 45 },
  { media: "portrait", in: 30, duration: 45, speed: 2 },
  { media: "hlg-tagged", in: 5, duration: 40 },
];
const FOLDERS = ["proxies", "reversed"] as const;
type Folder = (typeof FOLDERS)[number];
const FACTS = [
  "codec_name",
  "width",
  "height",
  "pix_fmt",
  "r_frame_rate",
  "nb_frames",
  "color_space",
  "color_transfer",
  "color_primaries",
  "sample_rate",
  "channels",
];

const inReference = (name: string) => join(OUTPUT, "media", `${name}.mp4`);
const inSet = (name: string) => join(options.set, name);

function makeShort4k(folder: string) {
  const file = join(folder, "short-4k60.mp4");
  ffmpeg(["-i", join(PROJECTS, "footage-4k60.mp4"), "-t", "3", "-c", "copy", file]);
  return file;
}

const footage = (folder: string) => [
  ...["hlg-tagged", "pq", "pq-mastered", "pattern", "portrait", "untagged"].map(inReference),
  ...["hevc-8bit.mp4", "hevc-10bit.mov", "h264-bframes.mp4", "h264-29.97.mp4", "prores-hq.mov"].map(inSet),
  makeShort4k(folder),
];

const nameOf = ({ mediaId, reverse }: Json) => (reverse ? `${mediaId}/${reverse.from}-${reverse.to}` : String(mediaId));
const byName = (a: Json, b: Json) => nameOf(a).localeCompare(nameOf(b));
const hasEnded = ({ phase }: Json) => phase === "done" || phase === "failed";

function phasesOf(events: ReadonlyArray<ReadonlyArray<Json>>) {
  const phases: Record<string, Array<string>> = {};
  for (const state of events.flat()) {
    const seen = (phases[nameOf(state)] ??= []);
    if (seen.at(-1) !== state.phase) seen.push(state.phase);
  }
  return phases;
}

/** Copies start in no set moment after the import, so a first look may already find one at work. */
const withoutQueue = (phases: ReadonlyArray<string>) => phases.filter((phase) => phase !== "queued");

async function makeCopies(side: Side, files: ReadonlyArray<string>): Promise<Copied> {
  const { client } = side;
  const project = await createProject(side);
  const copies = client.subscribe("media.proxies");
  const imported = await importAll(side, files);
  await client.ok("project.edit", { ops: clipsBackwards(imported, BACKWARDS) });
  const isComplete = (states: ReadonlyArray<Json>) => states.filter((state) => state.reverse).length === BACKWARDS.length && states.every(hasEnded);
  await copies.until(isComplete, PATIENCE_MS);
  return { states: [...copies.values.at(-1)].sort(byName), phases: phasesOf(copies.values), project };
}

async function answerTo({ port, token }: Side, path: string, headers: Record<string, string> = {}) {
  const answer = await fetch(`http://127.0.0.1:${port}/media/proxy/${path}`, { headers: { authorization: `Bearer ${token}`, ...headers } });
  const { length } = new Uint8Array(await answer.arrayBuffer());
  const kept = ["content-type", "accept-ranges", "access-control-allow-origin"].map((name) => [name, answer.headers.get(name)?.replace("; charset=utf-8", "")]);
  return { status: answer.status, hasBody: length > 0, isPart: length === 100, ...Object.fromEntries(kept) };
}

function factsOf(file: string) {
  const args = ["-v", "error", "-show_streams", "-show_format", "-of", "json", file];
  const { streams, format } = JSON.parse(execFileSync("ffprobe", args, { encoding: "utf8" }));
  const facts = streams.map((stream: Json) => Object.fromEntries(FACTS.map((name) => [name, stream[name]])));
  return { streams: facts, seconds: Math.round(Number(format.duration) * 20) / 20, size: Number(format.size) };
}

function keyframesOf(file: string) {
  const args = ["-v", "error", "-select_streams", "v:0", "-show_entries", "packet=flags", "-of", "csv=p=0", file];
  const flags = execFileSync("ffprobe", args, { encoding: "utf8" }).trim().split("\n");
  return flags.flatMap((flag, index) => (flag.startsWith("K") ? [index] : []));
}

let faults = 0;

function check(what: string, expected: unknown, own: unknown) {
  if (isDeepStrictEqual(expected, own)) return;
  faults++;
  console.log(`DIFFERS ${what}: ${JSON.stringify(own)}, the TypeScript app ${JSON.stringify(expected)}`);
}

/** The TypeScript app enlarges a small video to 1280, and the native app leaves it as it is. */
const isEnlarged = (expected: Json, own: Json) => own.width < 1280 && own.height < 1280 && (expected.width === 1280 || expected.height === 1280);

/** The native app always says that a copy is in BT.709, where the TypeScript app repeats what the footage says. */
const withColours = (stream: Json) => ({ ...stream, color_transfer: stream.color_transfer ?? "bt709", color_primaries: stream.color_primaries ?? "bt709" });

function checkFacts(name: string, expected: ReturnType<typeof factsOf>, own: ReturnType<typeof factsOf>) {
  const [theirs, ours] = [expected.streams[0], own.streams[0]];
  const enlarged = isEnlarged(theirs, ours);
  const compared = enlarged ? { ...ours, width: theirs.width, height: theirs.height } : ours;
  check(`${name} facts`, [withColours(theirs), ...expected.streams.slice(1)], [compared, ...own.streams.slice(1)]);
  check(`${name} seconds`, expected.seconds, own.seconds);
  return enlarged;
}

function checkPictures(folder: Folder, [expected, own]: ReadonlyArray<string>, scratch: string) {
  const { frames, leastSimilarity, meanSimilarity, colour } = picturesOf(expected!, own!, scratch);
  const isAlike = leastSimilarity >= LIMITS[folder].alike && colour <= LIMITS[folder].colour;
  if (!isAlike) faults++;
  const numbers = `${frames} pictures, SSIM ${leastSimilarity.toFixed(4)} at least and ${meanSimilarity.toFixed(4)} on average, colour off by ${colour} at most`;
  return `${isAlike ? "" : "DIFFERS "}${numbers}`;
}

function compareFile(name: string, folder: Folder, files: ReadonlyArray<string>, scratch: string) {
  const [expected, own] = files.map(factsOf);
  const enlarged = checkFacts(name, expected!, own!);
  check(`${name} keyframes`, keyframesOf(files[0]!), keyframesOf(files[1]!));
  const sounds = expected!.streams.length > 1 ? soundsOf(files[0]!, files[1]!, scratch) : undefined;
  for (const fault of sounds?.faults ?? []) check(`${name} sound`, "as today", fault);
  const pictures = enlarged ? "enlarged by the TypeScript app only" : checkPictures(folder, files, scratch);
  const sizes = `${(own!.size / 1e6).toFixed(2)} MB, the TypeScript app ${(expected!.size / 1e6).toFixed(2)} MB`;
  console.log(`${name}: ${pictures}; ${sizes}${sounds ? `; sound off by ${sounds.offset} samples and ${sounds.levelDb} dB` : ""}`);
}

function compareStates(theirs: Copied, ours: Copied) {
  check("states at the end", theirs.states, ours.states);
  const names = theirs.states.map(nameOf);
  for (const name of names) check(`phases of ${name}`, withoutQueue(theirs.phases[name]!), withoutQueue(ours.phases[name] ?? []));
}

function compareFiles(theirs: Copied, ours: Copied, scratch: string) {
  for (const folder of FOLDERS) {
    const [expected, own] = [theirs, ours].map(({ project }) => readdirSync(join(project, ".cache", folder)).sort());
    check(`names in ${folder}`, expected, own);
    for (const name of expected!.filter((each) => own!.includes(each))) {
      compareFile(
        `${folder}/${name}`,
        folder,
        [theirs, ours].map(({ project }) => join(project, ".cache", folder, name)),
        scratch,
      );
    }
  }
}

async function compareAnswers(sides: ReadonlyArray<Side>, { states }: Copied) {
  const small = states.find((state) => !state.reverse)!.mediaId;
  const backwards = nameOf(states.find((state) => state.reverse)!);
  const part = { range: "bytes=100-199" };
  const asked: ReadonlyArray<readonly [string, Record<string, string>?]> = [
    [small],
    [small, part],
    [backwards],
    [backwards, part],
    ["nobody"],
    [`${small}/0-1`],
    [`${small}/x`],
    ["..%2f..%2fproject.json"],
    [small, { authorization: "Bearer wrong" }],
  ];
  for (const [path, headers] of asked) {
    const [expected, own] = await Promise.all(sides.map((side) => answerTo(side, path, headers)));
    check(`GET /media/proxy/${path}`, expected, own);
  }
  return asked.length;
}

const scratch = realpathSync(options.kept ? (mkdirSync(options.kept, { recursive: true }), options.kept) : mkdtempSync(join(tmpdir(), "uncut-copies-")));
const files = footage(scratch);
const folders = ["typescript", "native"].map((name) => join(scratch, name));
for (const folder of folders) mkdirSync(folder);
const sides = [await startTypeScript(folders[0]!), await startNative(folders[1]!)];
try {
  const theirs = await makeCopies(sides[0]!, files);
  const ours = await makeCopies(sides[1]!, files);
  compareStates(theirs, ours);
  compareFiles(theirs, ours, scratch);
  const answers = await compareAnswers(sides, theirs);
  console.log(
    `${files.length} files and ${BACKWARDS.length} clips backwards: ${theirs.states.length} states, ${answers} answers over HTTP, ${faults} differences`,
  );
} finally {
  for (const { client, stop } of sides) {
    client.close();
    await stop();
  }
  if (!options.kept) rmSync(scratch, { recursive: true });
}
process.exit(faults ? 1 : 0);
