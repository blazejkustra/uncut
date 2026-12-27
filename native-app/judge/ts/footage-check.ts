import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { isDeepStrictEqual, parseArgs } from "node:util";

import { ANALYSIS_FORMAT, fingerprint } from "../../../apps/server/src/analysis/queue/cache.ts";
import { TRANSCRIPT_VERSION } from "../../../apps/server/src/analysis/transcription.ts";
import { FootageStore } from "../../../apps/server/src/footage/footageStore.ts";
import { FootageIndexer, projectMedia } from "../../../apps/server/src/footage/indexer.ts";
import { Random } from "./lib/random.ts";

const USAGE = `node footage-check.ts --native <footage> [--files 5000] [--seed 1]
Makes projects with that many files and their transcripts in a temporary folder. Both apps index
them and search in them. The hits have to be the same, in the same order, in the index each made and
in the one the TypeScript app made. Prints how long it took. Hold both slots of the machine.
Run it with the Electron that the TypeScript app ships in (ELECTRON_RUN_AS_NODE=1 <Electron>): a
node that has another SQLite, as Homebrew's has, rounds the scores another way.
Build the Rust side with: cargo build --release -p uncut-analysis --example footage`;

const FILES_A_PROJECT = 100;
const IDLE_SECONDS = 10;
const SHOWN_HITS = 30;
const SPOKEN = "2026-10-14T10:00:00.000Z";
const NAMES = ["Zürich", "Kraków", "Łódź", "São Paulo", "東京", "don't", "Müller's", "naïve", "Größe", "Привет", "co-op", "3.5", "2026", "İstanbul", "ﬁlm"];
const SYLLABLES = ["ka", "lo", "mi", "ra", "ten", "vor", "shi", "pel", "du", "har", "bo", "st"];

interface Asked {
  readonly query: string;
  readonly thisProject: boolean;
}
interface Told {
  readonly build: number;
  readonly lookAgain: number;
  readonly indexed: number;
  readonly searches: ReadonlyArray<number>;
  readonly found: ReadonlyArray<ReadonlyArray<unknown>>;
}

const { values } = parseArgs({ options: { native: { type: "string" }, files: { type: "string", default: "5000" }, seed: { type: "string", default: "1" }, told: { type: "string" } } });

const wordsOf = (random: Random) =>
  Array.from({ length: 3000 }, () => Array.from({ length: random.int(1, 4) }, () => random.pick(SYLLABLES)).join(""));

/** Few words are said often and most of them seldom, as in a language. */
const spoken = (random: Random, words: ReadonlyArray<string>) =>
  random.chance(0.02) ? random.pick(NAMES) : words[Math.floor(words.length * random.next() ** 3)]!;

async function makeProjects(folder: string, files: number, random: Random, words: ReadonlyArray<string>) {
  const recents = [];
  for (let start = 0; start < files; start += FILES_A_PROJECT) {
    const name = `Film ${start / FILES_A_PROJECT}`;
    const dir = join(folder, `${name}.uncut`);
    mkdirSync(join(dir, "media"), { recursive: true });
    const media = [];
    for (let at = start; at < Math.min(files, start + FILES_A_PROJECT); at++) {
      const file = join(dir, "media", `${at}.mp4`);
      writeFileSync(file, `the film ${at}`);
      const mark = await fingerprint(file);
      let seconds = 0;
      const said = Array.from({ length: random.int(0, 500) }, () => {
        const start = seconds + random.next() * 0.4;
        seconds = start + 0.1 + random.next() * 0.5;
        return { text: spoken(random, words) + random.pick(["", "", "", ",", "."]), start, end: seconds, p: random.next() };
      });
      const cache = join(dir, ".cache/analysis", mark);
      mkdirSync(cache, { recursive: true });
      const transcript = { format: ANALYSIS_FORMAT, analyzer: "transcript", version: TRANSCRIPT_VERSION, fingerprint: mark, createdAt: SPOKEN, result: { hasAudio: true, segments: [], words: said } };
      writeFileSync(join(cache, "transcript.json"), JSON.stringify(transcript));
      media.push({ id: `m${at}`, kind: "video", name: `Clip ${at}`, path: `media/${at}.mp4`, probe: { frames: 900, fps: 30, width: 1920, height: 1080, hasAudio: true } });
    }
    writeFileSync(join(dir, "project.json"), JSON.stringify({ format: "uncut/0", name, canvas: { width: 1920, height: 1080, fps: 30 }, media, tracks: [] }));
    recents.push({ dir, name });
  }
  return recents;
}

const queriesOf = (random: Random, words: ReadonlyArray<string>): Array<Asked> =>
  Array.from({ length: 300 }, (_, at) => {
    const said = Array.from({ length: random.int(1, 4) }, () => spoken(random, words));
    const cut = said.map((word) => (random.chance(0.2) ? word.slice(0, 3) : word)).join(" ");
    return { query: random.chance(0.15) ? `"${cut}"` : cut, thisProject: at % 5 === 0 };
  });

const since = (start: number) => performance.now() - start;

/** The TypeScript app's index of these projects, in a process of its own. */
async function tellOriginal(folder: string) {
  const recents = JSON.parse(readFileSync(join(folder, "recents.json"), "utf8"));
  const queries = JSON.parse(readFileSync(join(folder, "queries.json"), "utf8")) as Array<Asked>;
  const read = () => projectMedia(JSON.parse(readFileSync(join(recents[0].dir, "project.json"), "utf8")), recents[0].dir, recents[0].name);
  let open: ReturnType<typeof read> | undefined;
  const begun = performance.now();
  const store = new FootageStore(join(folder, "original.db"));
  const indexer = new FootageIndexer({
    store,
    open: () => open,
    recentDirs: async () => recents,
    request: () => Promise.reject(new Error("nothing is transcribed here")),
    cancelJob: () => {},
    onStatus: () => {},
    delayMs: 0,
  });
  indexer.schedule();
  await indexer.settled();
  open = read();
  indexer.projectChanged();
  await indexer.settled();
  const build = since(begun);
  const indexed = indexer.status().everywhere;
  open = undefined;
  const again = performance.now();
  indexer.projectChanged();
  await indexer.settled();
  const lookAgain = since(again);
  open = read();
  indexer.projectChanged();
  await indexer.settled();

  const searches = [];
  const found = [];
  for (const query of queries) {
    const start = performance.now();
    const hits = await indexer.search({ ...query, limit: SHOWN_HITS });
    searches.push(since(start));
    found.push(hits.map(({ kind: _kind, recent: _recent, ...hit }) => hit));
  }
  await indexer.close();
  store.close();
  return { build, lookAgain, indexed, searches, found };
}

const cpuSeconds = (process: ChildProcess) => {
  const parts = execFileSync("ps", ["-o", "cputime=", "-p", String(process.pid)], { encoding: "utf8" }).trim().split(":").map(Number);
  return parts.reduce((sum, part) => sum * 60 + part, 0);
};
const memory = (process: ChildProcess) => Number(execFileSync("ps", ["-o", "rss=", "-p", String(process.pid)], { encoding: "utf8" })) / 1024;

/** What a program tells in its first line, and what it costs while nobody asks it anything. */
async function told(program: string, args: ReadonlyArray<string>) {
  const child = spawn(program, args, { stdio: ["pipe", "pipe", "inherit"] });
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  const { value } = await lines.next();
  if (!value) throw new Error(`${program} told nothing`);
  const before = cpuSeconds(child);
  const megabytes = memory(child);
  await new Promise((done) => setTimeout(done, IDLE_SECONDS * 1000));
  const idle = cpuSeconds(child) - before;
  child.stdin.end();
  return { ...(JSON.parse(value) as Told), megabytes, idle };
}

const middle = (numbers: ReadonlyArray<number>, share: number) => [...numbers].sort((a, b) => a - b)[Math.floor(numbers.length * share)]!;

function report(name: string, one: Awaited<ReturnType<typeof told>>) {
  const columns = [
    `built in ${one.build.toFixed(0)} ms`,
    `looked again in ${one.lookAgain.toFixed(0)} ms`,
    `a search ${middle(one.searches, 0.5).toFixed(2)} ms, 95 % under ${middle(one.searches, 0.95).toFixed(2)} ms`,
    `${one.megabytes.toFixed(0)} MB`,
    `${one.idle.toFixed(2)} s of CPU in ${IDLE_SECONDS} idle seconds`,
  ];
  console.log(`${name}: ${one.indexed} clips, ${columns.join(", ")}`);
}

function differences(queries: ReadonlyArray<Asked>, expected: Told, actual: Told, where: string): number {
  const different = queries.filter((_, at) => !isDeepStrictEqual(expected.found[at], actual.found[at]));
  for (const query of different.slice(0, 5)) {
    const at = queries.indexOf(query);
    const place = expected.found[at]!.findIndex((hit, index) => !isDeepStrictEqual(hit, actual.found[at]![index]));
    console.log(`DIFFERS ${where} ${JSON.stringify(query)} at ${place}: ${JSON.stringify(expected.found[at]![place])} and ${JSON.stringify(actual.found[at]![place])}`);
  }
  console.log(`${where}: ${queries.length - different.length} of ${queries.length} searches find the same in the same order`);
  return different.length;
}

async function check(native: string) {
  const folder = realpathSync(mkdtempSync(join(tmpdir(), "footage-check-")));
  process.on("exit", () => rmSync(folder, { recursive: true, force: true }));
  const random = new Random(Number(values.seed));
  const words = wordsOf(random);
  const [recents, queries] = [join(folder, "recents.json"), join(folder, "queries.json")];
  writeFileSync(recents, JSON.stringify(await makeProjects(folder, Number(values.files), random, words)));
  const asked = queriesOf(random, words);
  writeFileSync(queries, JSON.stringify(asked));

  const original = await told(process.execPath, [import.meta.filename, "--told", folder]);
  report("TypeScript", original);
  const own = await told(native, [recents, queries, join(folder, "own.db")]);
  report("Rust", own);
  const shared = await told(native, [recents, queries, join(folder, "original.db")]);
  report("Rust on the TypeScript index", shared);
  const hits = original.found.reduce((sum, one) => sum + one.length, 0);
  console.log(`${hits} hits`);
  return differences(asked, original, own, "its own index") + differences(asked, original, shared, "the same index");
}

if (values.told) {
  console.log(JSON.stringify(await tellOriginal(values.told)));
  process.stdin.on("end", () => process.exit(0)).resume();
} else if (values.native) {
  process.exitCode = (await check(resolve(values.native))) ? 1 : 0;
} else {
  console.error(USAGE);
  process.exitCode = 2;
}
