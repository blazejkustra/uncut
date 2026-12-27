import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { hostname, tmpdir } from "node:os";
import { join } from "node:path";

import { OUTPUT } from "./paths.ts";
import { makeReferenceMedia } from "./reference-media.ts";
import { recordedConnection, type Entry, type Json } from "./recorded-connection.ts";
import { startReferenceServer } from "./reference-server.ts";

type Rpc = Awaited<ReturnType<typeof recordedConnection>>;

const WEB = { targetLufs: -14 };
const BROADCAST = { targetLufs: -23 };
const ANALYSES = "analysis.jobs";
/** In milliseconds: the older question is being worked on by then, and takes several times as long. */
const BEGUN_AFTER = 20;
const CANVAS = { width: 1280, height: 720, fps: 30 };
const TITLE = { id: "title", type: "text", start: 0, duration: 60, text: "Hello", style: { preset: "text.title" } };
const DUCK = { module: "audio.duck", params: { under: ["voice"], amountDb: -12, attackMs: 250, releaseMs: 600 } };

const jobIn = (phase: string, jobId: string) => (jobs: Array<Json>) => jobs.some((job) => job.id === jobId && job.phase === phase);
const isMeasured = (jobs: Array<Json>) => jobs.length > 0 && jobs.every((job) => job.phase === "done");
const loudness = (rpc: Rpc, payload: Json = WEB) => rpc.call("export.loudness", payload);
const edit = (rpc: Rpc, ...ops: Array<Json>) => rpc.call("project.edit", { ops });
const setItem = (rpc: Rpc, item: string, set: Json) => edit(rpc, { op: "update_item", item, set });
const setMixer = (rpc: Rpc, track: string, mixer: Json) => edit(rpc, { op: "update_track", track, set: { mixer } });
const addTrack = (id: string, name: string) => ({ op: "add_track", track: { id, kind: "audio", name } });
const insertSound = (track: string, id: string, media: string) => ({ op: "insert_item", track, item: { id, type: "audio", media, in: 0, start: 0, duration: 300 } });

async function importSounds(rpc: Rpc, paths: ReadonlyArray<string>): Promise<Array<string>> {
  const imports = rpc.stream("media.jobs");
  const { jobId } = await rpc.call("media.import", { paths });
  await rpc.eventOf(imports, jobIn("done", jobId));
  const { project } = await rpc.call("project.get");
  return paths.map((path) => project.media.find((media: Json) => path.endsWith(`/${media.name}`)).id);
}

async function recordEmptyAndSilent(rpc: Rpc, root: string) {
  await loudness(rpc);
  await rpc.call("project.create", { parentDir: root, name: "Film", canvas: CANVAS });
  await loudness(rpc);
  await edit(rpc, { op: "insert_item", track: "text", item: TITLE });
  await loudness(rpc);
}

async function recordMusic(rpc: Rpc, music: string) {
  await edit(rpc, addTrack("voice", "Voice"), addTrack("music", "Music"), insertSound("music", "song", music));
  await loudness(rpc);
  await loudness(rpc, BROADCAST);
  await setItem(rpc, "song", { gainDb: -9, fadeIn: 60 });
  await loudness(rpc);
  await setItem(rpc, "song", { mute: true });
  await loudness(rpc);
  await setItem(rpc, "song", { mute: null });
  await setMixer(rpc, "music", { gainDb: -60 });
  await loudness(rpc);
}

/** The voice isn't measured until somebody asks for it, so the first answer is that of a mix without ducking. */
async function recordDucking(rpc: Rpc, voice: string) {
  await edit(rpc, insertSound("voice", "talk", voice));
  await setMixer(rpc, "music", { gainDb: 6, effects: [DUCK] });
  await loudness(rpc);
  const analyses = rpc.stream(ANALYSES);
  await rpc.call("analysis.start", { mediaId: voice });
  await rpc.eventOf(analyses, isMeasured);
  await loudness(rpc);
}

async function recordSuperseded(rpc: Rpc) {
  const older = loudness(rpc);
  await new Promise((resolve) => setTimeout(resolve, BEGUN_AFTER));
  const [answer] = await Promise.all([older, loudness(rpc, BROADCAST)]);
  if (!answer.cancelled) throw new Error("The older question was over before the newer one came");
  await loudness(rpc);
}

async function recordLoud(rpc: Rpc, loud: string) {
  await edit(rpc, { op: "delete_item", item: "talk" }, insertSound("voice", "noise", loud));
  await setMixer(rpc, "voice", { gainDb: 11.75 });
  await loudness(rpc);
  await loudness(rpc, { targetLufs: -6 });
  await rpc.call("project.close");
  await loudness(rpc);
}

/** How many states an analysis tells on the way depends on the time. */
function withoutTheWay(log: ReadonlyArray<Entry>): Array<Entry> {
  const analyses = log.find((entry) => entry.request?.method === ANALYSES)?.id;
  return log.filter((entry) => entry.id !== analyses || !("event" in entry) || isMeasured(entry.event as Array<Json>));
}

const withoutPaths = (log: ReadonlyArray<Entry>, root: string) =>
  log.map((entry) => JSON.stringify(entry).replaceAll(root, "<work>").replaceAll(OUTPUT, "<reference>").replaceAll(hostname(), "<host>")).join("\n");

const media = makeReferenceMedia(join(OUTPUT, "media"));
mkdirSync(join(OUTPUT, "rpc"), { recursive: true });
const root = realpathSync(mkdtempSync(join(tmpdir(), "uncut-rpc-")));
try {
  const server = await startReferenceServer(root);
  const log: Array<Entry> = [];
  const rpc = await recordedConnection("first", server.ready.port, server.ready.token, log);
  await recordEmptyAndSilent(rpc, root);
  const [music, speech, loud] = await importSounds(rpc, [media.music.path, media.speech.path, media.loud.path]);
  await recordMusic(rpc, music!);
  await recordDucking(rpc, speech!);
  await recordSuperseded(rpc);
  await recordLoud(rpc, loud!);
  rpc.close();
  await server.stop();
  writeFileSync(join(OUTPUT, "rpc", "loudness.jsonl"), `${withoutPaths(withoutTheWay(log), root)}\n`);
  console.log(`${withoutTheWay(log).length} lines`);
} finally {
  rmSync(root, { recursive: true, force: true });
}
process.exit(0);
