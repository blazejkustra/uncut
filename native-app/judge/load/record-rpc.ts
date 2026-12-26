import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { homedir, hostname, tmpdir } from "node:os";
import { join } from "node:path";

import { OUTPUT } from "./paths.ts";
import { makeReferenceMedia } from "./reference-media.ts";
import { openSocket, startReferenceServer } from "./reference-server.ts";

const REPLY_TIMEOUT_MS = 60_000;
type Json = Record<string, any>;
type Entry = { connection: string; id: number; request?: { method: string; payload: unknown }; reply?: unknown; error?: unknown; event?: unknown };

/** One connection whose requests, answers and stream events are kept in the order they happened. */
async function recordedConnection(connection: string, port: number, token: string, log: Array<Entry>) {
  const socket = await openSocket(`ws://127.0.0.1:${port}/ws?token=${encodeURIComponent(token)}`);
  const answers = new Map<number, (entry: Omit<Entry, "connection">) => void>();
  const watchers: Array<() => void> = [];
  let lastId = 0;

  const keep = (entry: Omit<Entry, "connection">) => {
    log.push({ connection, ...entry });
    for (const check of [...watchers]) check();
  };
  socket.onmessage = ({ data }) => {
    const frame = JSON.parse(String(data)) as Json;
    const id = Number(frame.requestId);
    if (frame._tag === "Chunk") {
      for (const event of frame.values) keep({ id, event });
      socket.send(JSON.stringify({ _tag: "Ack", requestId: frame.requestId }));
    }
    if (frame._tag !== "Exit") return;
    const entry = frame.exit._tag === "Success" ? { id, reply: frame.exit.value ?? null } : { id, error: frame.exit.cause[0]?.error ?? frame.exit.cause };
    keep(entry);
    answers.get(id)?.(entry);
  };
  const send = (method: string, payload: unknown) => {
    const id = ++lastId;
    keep({ id, request: { method, payload } });
    socket.send(JSON.stringify({ _tag: "Request", id: String(id), tag: method, payload, headers: [] }));
    return id;
  };
  const call = (method: string, payload: unknown = {}) =>
    new Promise<any>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`${method}: no answer`)), REPLY_TIMEOUT_MS);
      answers.set(send(method, payload), (entry) => {
        clearTimeout(timer);
        resolve(entry.reply ?? entry.error);
      });
    });
  const eventOf = (id: number, wanted: (event: any) => boolean) =>
    new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`no such event on stream ${id}`)), REPLY_TIMEOUT_MS);
      const check = () => {
        if (!log.some((entry) => entry.connection === connection && entry.id === id && "event" in entry && wanted(entry.event))) return;
        clearTimeout(timer);
        watchers.splice(watchers.indexOf(check), 1);
        resolve();
      };
      watchers.push(check);
      check();
    });
  return { call, stream: (method: string) => send(method, {}), eventOf, close: () => socket.close() };
}

const jobIn = (phase: string, jobId: string) => (jobs: Array<Json>) => jobs.some((job) => job.id === jobId && job.phase === phase);

function writeBrokenProjects(root: string, valid: Json) {
  const broken = { invalid: { ...valid, tracks: "none" }, newer: { ...valid, format: "uncut/99" } };
  for (const [name, project] of Object.entries(broken)) {
    mkdirSync(join(root, `${name}.uncut`));
    writeFileSync(join(root, `${name}.uncut`, "project.json"), JSON.stringify(project));
  }
}

async function recordSession(root: string, media: ReturnType<typeof makeReferenceMedia>) {
  const log: Array<Entry> = [];
  const server = await startReferenceServer(root);
  const rpc = await recordedConnection("first", server.ready.port, server.ready.token, log);
  const dir = join(root, "Film.uncut");
  const output = join(root, "film.mp4");
  const title = { id: "title", type: "text", start: 0, duration: 60, text: "Hello", transform: { x: 100, y: 100 }, style: { preset: "text.title", size: 120 } };
  const insertTitle = { op: "insert_item", track: "text", item: title };
  const exportRequest = { output, quality: "draft", loudness: "normal" };

  await rpc.call("server.hello");
  await rpc.call("recents.list");
  await rpc.call("project.get");
  await rpc.call("project.edit", { ops: [insertTitle] });
  await rpc.call("project.undo");
  await rpc.call("project.redo");
  await rpc.call("media.import", { paths: [media.pattern.path] });
  await rpc.call("media.thumbnails");
  await rpc.call("export.start", exportRequest);

  rpc.stream("project.subscribe");
  const imports = rpc.stream("media.jobs");
  const exports = rpc.stream("export.jobs");

  await rpc.call("project.create", { parentDir: root, name: "a/b" });
  await rpc.call("project.create", { parentDir: join(root, "nowhere"), name: "Film" });
  await rpc.call("project.create", { parentDir: root, name: "Film", canvas: { width: 1280, height: 720, fps: 30 } });
  await rpc.call("project.create", { parentDir: root, name: "Film" });
  await rpc.call("project.get");
  await rpc.call("export.start", exportRequest);

  await rpc.call("project.edit", { ops: [insertTitle], summary: "Add a title" });
  await rpc.call("project.edit", { ops: [{ op: "update_item", item: "title", set: { text: "Hi" } }], baseRevision: 1 });
  await rpc.call("project.edit", { ops: [{ op: "split_item", item: "title", at: 30, newId: "title-2" }], summary: "Split" });
  await rpc.call("project.edit", { ops: [{ op: "delete_item", item: "nobody" }] });
  await rpc.call("project.edit", { ops: [{ op: "update_item", item: "title", set: { duration: -5 } }] });
  await rpc.call("project.edit", { ops: [{ op: "dance" }] });
  await rpc.call("project.edit", {
    ops: [
      { op: "delete_item", item: "title-2" },
      { op: "delete_item", item: "nobody" },
    ],
  });
  await rpc.call("project.undo");
  await rpc.call("project.redo");
  await rpc.call("project.redo");

  const { jobId: importId } = await rpc.call("media.import", { paths: [media.pattern.path, media.still.path, media.music.path, join(root, "missing.mp4")] });
  await rpc.eventOf(imports, jobIn("done", importId));
  await rpc.call("media.thumbnails");
  const { project } = await rpc.call("project.get");
  const videoId = project.media.find((entry: Json) => entry.kind === "video").id;
  await rpc.call("project.edit", {
    ops: [
      {
        op: "insert_item",
        track: project.tracks.find((track: Json) => track.role === "main").id,
        item: { id: "shot", type: "clip", media: videoId, in: 0, duration: 90 },
      },
    ],
  });

  await rpc.call("export.start", { ...exportRequest, output: "film.mp4" });
  await rpc.call("export.start", { ...exportRequest, output: join(dir, "project.json") });
  const { jobId: exportId } = await rpc.call("export.start", exportRequest);
  await rpc.eventOf(exports, jobIn("done", exportId));
  await rpc.call("export.start", exportRequest);
  const { jobId: cancelId } = await rpc.call("export.start", { ...exportRequest, quality: "high", overwrite: true });
  await rpc.call("export.cancel", { jobId: cancelId });
  await rpc.eventOf(exports, jobIn("cancelled", cancelId));
  await rpc.call("export.cancel", { jobId: "unknown" });

  const elsewhere = await startReferenceServer(root, "data-2");
  const second = await recordedConnection("second", elsewhere.ready.port, elsewhere.ready.token, log);
  await second.call("project.open", { dir });
  second.close();
  await elsewhere.stop();

  await rpc.call("project.close");
  await rpc.call("project.get");
  writeBrokenProjects(root, JSON.parse(readFileSync(join(dir, "project.json"), "utf8")));
  await rpc.call("project.open", { dir: join(root, "nowhere.uncut") });
  await rpc.call("project.open", { dir: join(root, "invalid.uncut") });
  await rpc.call("project.open", { dir: join(root, "newer.uncut") });
  await rpc.call("project.open", { dir });
  await rpc.call("project.undo");
  await rpc.call("recents.list");
  rpc.close();
  await server.stop();
  return log;
}

const withoutPaths = (log: ReadonlyArray<Entry>, root: string) =>
  log
    .map((entry) =>
      JSON.stringify(entry)
        .replaceAll(root, "<work>")
        .replaceAll(OUTPUT, "<reference>")
        .replaceAll(hostname(), "<host>")
        .replaceAll(homedir(), "<home>")
        .replace(/"graphicToken":"[^"]+"/, '"graphicToken":"<token>"'),
    )
    .join("\n");

const media = makeReferenceMedia(join(OUTPUT, "media"));
mkdirSync(join(OUTPUT, "rpc"), { recursive: true });
for (const run of [1, 2]) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "uncut-rpc-")));
  try {
    const log = await recordSession(root, media);
    writeFileSync(join(OUTPUT, "rpc", `session-${run}.jsonl`), `${withoutPaths(log, root)}\n`);
    console.log(`session ${run}: ${log.length} lines, methods ${new Set(log.flatMap((entry) => (entry.request ? [entry.request.method] : []))).size}`);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}
process.exit(0);
