import { chmodSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";

import { ANALYSIS_FORMAT, fingerprint } from "../../../apps/server/src/analysis/queue/cache.ts";
import { TRANSCRIPT_VERSION } from "../../../apps/server/src/analysis/transcription.ts";
import { OUTPUT, REFERENCE } from "./paths.ts";
import { recordedConnection, type Entry, type Json } from "./recorded-connection.ts";
import { makeReferenceMedia } from "./reference-media.ts";
import { startReferenceServer } from "./reference-server.ts";
import { startSoundSource, tone } from "./sound-source.ts";

type Rpc = Awaited<ReturnType<typeof recordedConnection>>;
type Placed = { path: string; text?: string; runs?: boolean };
type Line = Entry | { connection: string; id: 0; file: Placed };

const FEEDS_THAT_SETTLE = ["link.jobs", "footage.status"];
const LINK = "https://example.com/watch?v=1";
const YT_DLP = '#!/bin/sh\nexec node "$FAKE_YTDLP_PROGRAM" "$@"\n';

const JUDGE = resolve(import.meta.dirname, "../protocol");

const root = realpathSync(mkdtempSync(join(tmpdir(), "uncut-rpc-")));
const home = join(root, "home");
const log: Array<Line> = [];
const waitedFor = new Set<Line>();

/** Writes a file of the session. Without a text it is the tone of protocol/sounds.json. */
function place(path: string, text?: string, runs = false) {
  log.push({ connection: "first", id: 0, file: { path, ...(text !== undefined && { text }), ...(runs && { runs }) } });
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text ?? tone());
  if (runs) chmodSync(path, 0o755);
}

/** Of a feed that settles only what was waited for is kept: what comes before depends on the time. */
async function settled(rpc: Rpc, id: number, wanted: (event: any) => boolean) {
  await rpc.eventOf(id, wanted);
  waitedFor.add(log.find((line) => "event" in line && line.id === id && wanted(line.event))!);
}

const song = (id: number, name: string, more: string) =>
  `<key>${id}</key><dict><key>Track ID</key><integer>${id}</integer><key>Name</key><string>${name}</string><key>Artist</key><string>Zoë &#38; Co</string>${more}</dict>`;
const at = (path: string) => `<key>Track Type</key><string>File</string><key>Location</key><string>file://${path.split("/").map(encodeURIComponent).join("/")}</string>`;
const musicLibrary = (songs: ReadonlyArray<string>) =>
  `<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0">\n<dict>\n<key>Tracks</key>\n<dict>\n${songs.join("\n")}\n</dict>\n</dict>\n</plist>\n`;

async function recordSearches(rpc: Rpc) {
  await rpc.call("library.state");
  const searches = [
    { kind: "sfx", query: "whoosh" },
    { kind: "sfx", query: "  WHOOSH " },
    { kind: "sfx", query: "whoosh", license: "cc0", length: "short", page: 2 },
    { kind: "music", query: "calm piano", songs: true },
    { kind: "sfx", query: "vine boom" },
    { kind: "sfx", query: "the bruh sound" },
    { kind: "sfx", query: "quiet" },
    { kind: "sfx", query: "odd" },
    { kind: "sfx", query: "" },
    { kind: "sfx", query: "broken" },
    { kind: "sfx", query: "bruh", source: "freesound" },
  ];
  for (const search of searches) await rpc.call("library.search", search);
  await rpc.call("keys.set", { provider: "freesound", key: "not-a-real-key-0123456789" });
  await rpc.call("library.state");
  await rpc.call("library.search", { kind: "sfx", query: "bruh", source: "freesound" });
}

async function recordAdding(rpc: Rpc) {
  const whoosh = { id: "openverse:eab8a6e2-0ac8-4615-9e0d-ebde30523783" };
  await rpc.call("library.add", whoosh);
  await rpc.call("project.create", { parentDir: root, name: "Film", canvas: { width: 1280, height: 720, fps: 30 } });
  const ids = [
    whoosh.id,
    whoosh.id,
    "openverse:b0000000-0000-0000-0000-000000000001",
    "openverse:c0000000-0000-0000-0000-000000000002",
    "openverse:d0000000-0000-0000-0000-000000000001",
    "openverse:d0000000-0000-0000-0000-000000000002",
    "openverse:d0000000-0000-0000-0000-000000000009",
    "openverse:../../../etc/passwd",
    "freesound:534387",
    "sfx:impact-boom",
    "sfx:../../secret",
    "sfx:nothing",
    "nowhere:1",
    "",
  ];
  for (const id of ids) await rpc.call("library.add", { id });
}

async function recordFolders(rpc: Rpc) {
  const sounds = join(root, "My sounds");
  for (const name of ["b 10.wav", "b 2.WAV", "Ångström.wav", "deep/er/hit.wav"]) place(join(sounds, name));
  for (const name of [".hidden.wav", "notes.txt", "deep/.cache/x.wav"]) place(join(sounds, name), "no sound");
  await rpc.call("library.folders");
  const listed = await rpc.call("library.folderAdd", { path: sounds });
  await rpc.call("library.folderAdd", { path: `${sounds}/` });
  for (const path of [join(sounds, "notes.txt"), join(root, "nowhere"), "relative", ""]) await rpc.call("library.folderAdd", { path });
  await rpc.call("library.add", { id: `folder:${listed[0].sounds.find((sound: Json) => sound.name === "hit").id}` });
  place(join(sounds, "new.wav"));
  await rpc.call("library.folders", { rescan: true });

  await rpc.call("library.folderAdd", { path: "@music" });
  place(join(root, "songs/one two.wav"));
  place(
    join(home, "Music/Music/Library.xml"),
    musicLibrary([
      song(1, "One &#38; &lt;two&gt;", at(join(root, "songs/one two.wav"))),
      song(2, "Rented", `<key>Apple Music</key><true/>${at(join(root, "songs/one two.wav"))}`),
      song(3, "Gone", at(join(root, "songs/gone.wav"))),
      song(4, "Protected", at(join(root, "songs/old.m4p"))),
      song(5, "In the cloud", "<key>Track Type</key><string>Remote</string>"),
    ]),
  );
  const folders = await rpc.call("library.folders", { rescan: true });
  const music = folders.find((folder: Json) => folder.system === "music");
  await rpc.call("library.add", { id: `folder:${music.sounds[0].id}` });
  await rpc.call("library.folderRemove", { id: music.id });
  await rpc.call("library.folderRemove", { id: "nobody" });
  await rpc.call("library.folderRemove", { id: listed[0].id });
}

/** A file whose bytes are no film: the index only looks at its media, its size and its transcript. */
async function talk(rpc: Rpc, name: string, id: string, words: string) {
  const file = join(root, `footage/${id}.mp4`);
  place(file, `the film of ${id}`);
  await rpc.call("project.create", { parentDir: root, name, canvas: { width: 1280, height: 720, fps: 30 } });
  const mark = await fingerprint(file);
  const spoken = words.split(" ").map((text, start) => ({ text, start, end: start + 0.5, p: 1 }));
  const transcript = {
    ...{ format: ANALYSIS_FORMAT, analyzer: "transcript", version: TRANSCRIPT_VERSION, fingerprint: mark, createdAt: "2026-10-14T10:00:00.000Z" },
    result: { hasAudio: true, segments: [], words: spoken },
  };
  place(join(root, `${name}.uncut/.cache/analysis/${mark}/transcript.json`), JSON.stringify(transcript));
  const probe = { frames: 600, fps: 30, width: 1920, height: 1080, hasAudio: true };
  const source = { module: "capture.argent", device: "SIM-IPHONE-16", recordedAt: `2026-10-1${id.length}T10:00:00.000Z` };
  const media = { id, kind: "video", name: `The ${id}`, path: file, probe, source };
  await rpc.call("project.edit", { ops: [{ op: "add_media", media }] });
}

async function recordFootage(rpc: Rpc) {
  const status = rpc.stream("footage.status");
  await talk(rpc, "First", "talk", "we sail from the old harbour at dawn and the harbour lights stay on");
  await talk(rpc, "Second", "walks", "a long walk along the Harbour wall, then harbours of Zürich and more walking");
  await settled(rpc, status, (one) => one.everywhere === 2 && one.clips === 1 && one.indexed === 1);
  const searches = ["harbour", "HARBOUR walk", '"old harbour"', "zurich", "walk", "sail dawn", "nothing like it", "", '"', "NEAR(a b)", "har*", "a"];
  for (const query of searches) await rpc.call("footage.search", { query, thisProject: false });
  await rpc.call("footage.search", { query: "harbour", thisProject: true });
  await rpc.call("footage.search", { query: "harbour", thisProject: false, limit: 1 });
  await rpc.call("footage.start");
  await rpc.call("footage.cancel");

  const { entries } = await rpc.call("media.recent");
  for (const asked of [{ query: "talk" }, { query: "iphone first" }, { query: "zzz" }, { kind: "capture" }, { kind: "Video" }, { kind: "image" }, { limit: 1 }]) await rpc.call("media.recent", asked);
  await rpc.call("media.recentImport", { id: "0000000000000000" });
  await rpc.call("media.recentImport", { id: entries.find((entry: Json) => entry.name === "The talk").id });
}

async function recordLinks(rpc: Rpc) {
  const jobs = rpc.stream("link.jobs");
  const ended = (jobId: string) => settled(rpc, jobs, (all) => all.some((job: Json) => job.id === jobId && ["done", "failed", "cancelled"].includes(job.phase)));
  const video = { url: LINK, kind: "video" };
  await rpc.call("link.check");
  await rpc.call("link.start", video);
  await rpc.call("plugins.enable", { id: "uncut.link-import" });
  await rpc.call("link.start", video);
  const shown = (await rpc.call("plugins.list")).find((plugin: Json) => plugin.id === "uncut.link-import");
  await rpc.call("plugins.approve", { id: shown.id, dir: shown.dir, capabilities: shown.capabilities });
  await rpc.call("link.check");
  await rpc.call("link.start", video);
  place(join(root, "bin/yt-dlp"), YT_DLP, true);
  await rpc.call("link.check");
  for (const url of ["", "example.com/v", "file:///etc/passwd", "--exec=rm", "https://me:pw@example.com/v", "https://"]) await rpc.call("link.start", { ...video, url });

  await ended((await rpc.call("link.start", video)).jobId);
  await ended((await rpc.call("link.start", { ...video, quality: "720" })).jobId);
  await ended((await rpc.call("link.start", { url: LINK, kind: "audio", drop: { frame: 30 } })).jobId);
  await ended((await rpc.call("link.start", { ...video, url: "https://example.com/unsupported" })).jobId);
  const slow = (await rpc.call("link.start", { ...video, url: "https://example.com/slow" })).jobId;
  await rpc.call("link.cancel", { jobId: slow });
  await ended(slow);
  await rpc.call("link.cancel", { jobId: "nobody" });
  await rpc.call("project.get");
  await rpc.call("project.close");
  await rpc.call("link.start", video);
}

function recording(soundsAddress: string): string {
  const settling = new Set(log.flatMap((line) => ("request" in line && FEEDS_THAT_SETTLE.includes(line.request!.method) ? [line.id] : [])));
  const kept = log.filter((line) => !("event" in line) || !settling.has(line.id) || waitedFor.has(line));
  const lines = kept.map((line) =>
    JSON.stringify(line)
      .replaceAll(join(root, "data"), "<data>")
      .replaceAll(home, "<home>")
      .replaceAll(root, "<work>")
      .replaceAll(OUTPUT, "<reference>")
      .replaceAll(join(REFERENCE, "plugins"), "<bundled>")
      .replaceAll(JUDGE, "<judge>")
      .replaceAll(soundsAddress, "<sounds>"),
  );
  return `${lines.join("\n")}\n`;
}

const media = makeReferenceMedia(join(OUTPUT, "media"));
mkdirSync(join(OUTPUT, "rpc"), { recursive: true });
mkdirSync(join(home, "Music"), { recursive: true });
const sounds = await startSoundSource();
try {
  const server = await startReferenceServer(root, "data", {
    HOME: home,
    PATH: `${join(root, "bin")}:${process.env.PATH}`,
    UNCUT_PLUGINS_DIR: join(JUDGE, "plugins"),
    UNCUT_MUSIC_LIBRARY_DIR: join(home, "Music"),
    UNCUT_TEST_SOUNDS: "only from this computer",
    UNCUT_OPENVERSE_BASE: sounds.address,
    UNCUT_FREESOUND_BASE: sounds.address,
    FAKE_YTDLP_PROGRAM: resolve(import.meta.dirname, "../../../test/helpers/fake-yt-dlp.ts"),
    FAKE_YTDLP_VIDEO: media.pattern.path,
    FAKE_YTDLP_AUDIO: media.music.path,
    FAKE_YTDLP_TITLE: "Sunset: over/the sea",
  });
  const rpc = await recordedConnection("first", server.ready.port, server.ready.token, log as Array<Entry>);
  await recordSearches(rpc);
  await recordAdding(rpc);
  await recordFolders(rpc);
  await recordFootage(rpc);
  await recordLinks(rpc);
  await rpc.call("library.search", { kind: "sfx", query: "enough" });
  await rpc.call("library.state");
  rpc.close();
  await server.stop();
  writeFileSync(join(OUTPUT, "rpc", "library.jsonl"), recording(sounds.address));
  console.log(`${log.length} lines`);
} finally {
  sounds.stop();
  rmSync(root, { recursive: true, force: true });
}
process.exit(0);
