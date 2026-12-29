import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, extname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { Random } from "./lib/random.ts";
import { indexInTypeScript, mutated, near } from "./media/reference.ts";
import { Probe } from "./store/probe.ts";

const USAGE = `node media-check.ts --server <built checkout of the TypeScript app> --probe <media_probe> [--set <folder>] [--mutations <n>] [--seed <n>]
Imports every file of the synthetic media set (judge/media/make-set.ts) into the TypeScript app, and
compares probes, refusals, sample tables, shown frames, waveforms and cache keys with the Rust crate.
Then damaged copies of the small files: both sides have to read or refuse the same.
Build the probe with: cargo build --release -p uncut-media --example media_probe`;

const { values } = parseArgs({
  options: {
    server: { type: "string" },
    probe: { type: "string" },
    set: { type: "string", default: resolve(import.meta.dirname, "../../target/media-set") },
    mutations: { type: "string", default: "2000" },
    seed: { type: "string", default: "1" },
  },
});
if (!values.server || !values.probe) {
  console.error(USAGE);
  process.exit(2);
}

/** Read by the Rust index only. The TypeScript app plays these with <video>. */
const ONLY_IN_RUST = /^(ap4h|ap4x|apch|apcn|apcs|apco|av01)$/;
/** ffmpeg 9 no longer tells the TypeScript app the size of a GIF. */
const SIZE_IS_MISSING = new Set(["moving.gif"]);

const root = resolve(values.server);
const probeBinary = resolve(values.probe);
const set = realpathSync(values.set);
const helper = join(root, "native/media/target/release/uncut-media");
process.chdir(root);
const { connect, killAll, startServer } = await import(pathToFileURL(join(root, "test/helpers/server.ts")).href);
const mp4 = await import(pathToFileURL(join(root, "packages/core/src/media/mp4index.ts")).href);
const rust = new Probe(probeBinary, "", "");
const random = new Random(Number(values.seed));
const counts: Record<string, number> = {};
let differences = 0;

function check(kind: string, name: string, expected: unknown, actual: unknown) {
  counts[kind] = (counts[kind] ?? 0) + 1;
  const found = near(expected, actual);
  if (!found) return;
  differences++;
  console.log(`DIFFERS ${kind} ${name} ${found}`);
}

function headersInTypeScript(path: string) {
  try {
    return JSON.parse(execFileSync(helper, ["probe", path], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }));
  } catch (error) {
    return JSON.parse((error as { stdout: string }).stdout);
  }
}

async function compareHeaders(name: string, path: string) {
  check("headers", name, headersInTypeScript(path), await rust.ask({ do: "headers", path }));
}

async function compareIndex(name: string, path: string) {
  const at = Array.from({ length: 40 }, () => random.next() * 9 - 0.5);
  const expected = await indexInTypeScript(mp4, readFileSync(path), at);
  const actual = await rust.ask({ do: "index", path, at });
  if (!expected && !actual) counts["index refused by both"] = (counts["index refused by both"] ?? 0) + 1;
  if (!expected && ONLY_IN_RUST.test(actual?.codec)) counts["index only in Rust"] = (counts["index only in Rust"] ?? 0) + 1;
  else check("index", name, expected, actual);
}

async function compareImports(files: ReadonlyArray<string>, scratch: string) {
  const server = await startServer({ env: { UNCUT_DATA_DIR: join(scratch, "data") } });
  const client = await connect(server.ready.port, server.ready.token);
  const { dir } = await client.ok("project.create", { parentDir: scratch, name: "Set" });
  const jobs = client.subscribe("media.jobs");
  const { jobId } = await client.ok("media.import", { paths: files });
  const isOver = (job: any) => job.id === jobId && (job.phase === "done" || job.phase === "failed");
  await jobs.until((list: Array<any>) => list.some(isOver), 180_000);
  const job = jobs.values.flat().find(isOver);
  if (!job.result) throw new Error(`The import failed: ${job.error}`);
  const { project } = await client.ok("project.get");
  for (const path of files) {
    const name = basename(path);
    const media = project.media.find((entry: any) => entry.path === path);
    const failed = job.result.failed.find((entry: any) => entry.path === path);
    const expected = media ? { kind: media.kind, probe: media.probe } : { failed: failed?.message };
    const actual = await rust.ask({ do: "import", path, fps: project.fps });
    if (SIZE_IS_MISSING.has(name)) for (const side of ["width", "height"]) delete actual.probe[side];
    check("import", name, expected, actual);
    if (media && media.kind !== "image" && media.probe.hasAudio) await compareWaveform(server.ready, dir, media.id, path);
  }
  client.close();
  await server.stop();
}

async function compareWaveform({ port, token }: { port: number; token: string }, dir: string, id: string, path: string) {
  const answer = await fetch(`http://127.0.0.1:${port}/media/waveform/${id}?token=${encodeURIComponent(token)}`);
  const expected = answer.status === 200 ? await answer.json() : answer.status === 404 ? "none" : "failed";
  check("waveform", basename(path), expected, await rust.ask({ do: "waveform", path }));
  const cached = readdirSync(join(dir, ".cache/waveforms")).find((file) => file.startsWith(`${id}--`));
  if (cached) check("cache key", basename(path), cached.slice(id.length + 2, -".json".length), await rust.ask({ do: "key", path }));
}

async function compareDamaged(files: ReadonlyArray<string>, scratch: string) {
  const seeds = files.map((path) => ({ path, bytes: readFileSync(path) })).filter(({ bytes }) => bytes.length < 3_000_000 && bytes.length > 0);
  for (let round = 0; round < Number(values.mutations); round++) {
    const seed = seeds[round % seeds.length]!;
    const path = join(scratch, `damaged${extname(seed.path)}`);
    writeFileSync(path, mutated(seed.bytes, random));
    const name = `${basename(seed.path)} round ${round}`;
    await compareIndex(name, path);
    if (round % 4 === 0) await compareHeaders(name, path);
  }
}

const scratch = realpathSync(mkdtempSync(join(tmpdir(), "judge-media-")));
try {
  const files = readdirSync(set)
    .filter((name) => name !== "stamp")
    .map((name) => join(set, name));
  for (const path of files) {
    await compareHeaders(basename(path), path);
    await compareIndex(basename(path), path);
  }
  await compareImports([...files, join(set, "missing.mp4"), set], scratch);
  await compareDamaged(
    files.filter((path) => /\.(mp4|mov|m4a|heic|png|jpg)$/.test(path)),
    scratch,
  );
} finally {
  killAll();
  await rust.stop();
  rmSync(scratch, { recursive: true, force: true });
}
console.log(`${JSON.stringify(counts)}, ${differences} differences`);
process.exit(differences ? 1 : 0);
