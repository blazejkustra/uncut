import { execFileSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { parseArgs } from "node:util";

import type { ExportRequest } from "./app.ts";
import type { Client, ExportJob } from "./export-job.ts";
import { factsOf } from "./export-facts.ts";
import { startNativeServer } from "./native-server.ts";
import { projectDir } from "./projects.ts";

/**
 * How exports of uncut-server --release end when they don't end well: cancelled at any moment, killed
 * with the app, on a full disk, in a folder nobody may write to. Afterwards there must be no video, no
 * unfinished one and no process.
 */
const CANCELS = Number(parseArgs({ options: { cancels: { type: "string", default: "20" } } }).values.cancels);
const PATIENCE_MS = 5 * 60_000;
const MOST_BEFORE_CANCEL_MS = 6000;
const GONE_WITHIN_MS = 15_000;
const SMALL_DISK = "12m";
const ENDED = ["done", "failed", "cancelled"];
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const scratch = realpathSync(mkdtempSync(join(tmpdir(), "uncut-endings-")));
const videos = join(scratch, "videos");
mkdirSync(videos);
const project = join(scratch, "footage.uncut");
cpSync(projectDir("footage"), project, { recursive: true, filter: (path) => !basename(path).startsWith("history.db") });

const failures: Array<string> = [];
const require = (isSo: boolean, what: string) => {
  console.log(`${isSo ? "ok  " : "FAIL"} ${what}`);
  if (!isSo) failures.push(what);
};

function workersOf(server: number) {
  const rows = execFileSync("ps", ["-A", "-o", "pid=,ppid=,command="], { encoding: "utf8" }).split("\n");
  return rows
    .map((row) => /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(row))
    .filter((match) => match && Number(match[2]) === server)
    .map((match) => Number(match![1]));
}

/** Of any program, also one whose parent has gone: its command names the folder of the videos. */
const encodersLeft = () =>
  execFileSync("ps", ["-A", "-ww", "-o", "command="], { encoding: "utf8", maxBuffer: 2 ** 26 })
    .split("\n")
    .filter((command) => command.includes(videos));

const isAlive = (pid: number) => {
  try {
    return process.kill(pid, 0);
  } catch {
    return false;
  }
};

async function within(ms: number, isSo: () => boolean) {
  const until = Date.now() + ms;
  while (!isSo() && Date.now() < until) await wait(100);
  return isSo();
}

const request = (output: string, more: Partial<ExportRequest> = {}): ExportRequest => ({ output, quality: "standard", loudness: "off", ...more });

async function openServer(name: string) {
  const server = await startNativeServer(scratch, name);
  await server.client.ok("project.open", { dir: project });
  return { ...server, jobs: server.client.subscribe("export.jobs") };
}

type Jobs = ReturnType<Client["subscribe"]>;
const named = (list: ReadonlyArray<ExportJob>, id: string) => list.find((job) => job.id === id);
const jobWhen = async (jobs: Jobs, id: string, isSo: (job: ExportJob) => boolean) => {
  const reached = (list: ReadonlyArray<ExportJob>) => {
    const job = named(list, id);
    return !!job && isSo(job);
  };
  await jobs.until(reached, PATIENCE_MS);
  return named(jobs.values.findLast(reached), id)!;
};
const ended = (jobs: Jobs, id: string) => jobWhen(jobs, id, (job) => ENDED.includes(job.phase));

async function cancelled() {
  const { client, jobs, pid, stop } = await openServer("cancelled");
  const phases = new Map<string, number>();
  let caught = 0;
  for (let i = 0; caught < CANCELS; i++) {
    const more: Partial<ExportRequest> = i % 4 === 3 ? { quality: "high" } : {};
    const { jobId } = await client.ok("export.start", request(join(videos, `cancelled-${i}.mp4`), more));
    await wait(Math.random() * MOST_BEFORE_CANCEL_MS);
    const { phase } = named(jobs.values.at(-1), jobId)!;
    await client.ok("export.cancel", { jobId });
    const end = await ended(jobs, jobId);
    if (end.phase === "cancelled") caught++;
    phases.set(`${phase}, then ${end.phase}`, (phases.get(`${phase}, then ${end.phase}`) ?? 0) + 1);
    const isGone = await within(GONE_WITHIN_MS, () => !workersOf(pid).length && !encodersLeft().length);
    const left = readdirSync(videos).filter((file) => end.phase !== "done" || file !== `cancelled-${i}.mp4`);
    if (!isGone || left.length) require(false, `cancel ${i} while ${phase} left ${left.join(" ")}, processes ${workersOf(pid).join(" ")}`);
    for (const file of readdirSync(videos)) rmSync(join(videos, file), { recursive: true });
  }
  require(true, `${caught} exports cancelled: ${[...phases].map(([phase, count]) => `${count} while ${phase}`).join(", ")}`);
  await stop();
}

/** While ffmpeg writes the last pictures and moves the index to the front, it reads nothing. */
async function cancelledAtTheEnd() {
  const { client, jobs, pid, stop } = await openServer("at-the-end");
  const { jobId } = await client.ok("export.start", request(join(videos, "at-the-end.mp4"), { quality: "high", range: { from: 0, to: 90 } }));
  await jobWhen(jobs, jobId, (job) => (job.progress ?? 0) >= 0.95);
  const asked = performance.now();
  await client.ok("export.cancel", { jobId });
  const end = await ended(jobs, jobId);
  const seconds = ((performance.now() - asked) / 1000).toFixed(1);
  const left = [...readdirSync(videos), ...encodersLeft(), ...workersOf(pid)];
  require(end.phase === "cancelled" && !left.length, `cancelled while it finishes: ${end.phase} after ${seconds} s, left ${left.join(" ") || "nothing"}`);
  await stop();
}

async function queued() {
  const { client, jobs, pid, stop } = await openServer("queued");
  const range = { from: 0, to: 240 };
  const first = await client.ok("export.start", request(join(videos, "one.mp4"), { range }));
  const second = await client.ok("export.start", request(join(videos, "two.mp4"), { range }));
  await ended(jobs, first.jobId);
  const phaseIn = (list: ReadonlyArray<ExportJob>, id: string) => named(list, id)?.phase ?? "queued";
  const waited = jobs.values.filter((list) => !ENDED.includes(phaseIn(list, first.jobId))).map((list) => phaseIn(list, second.jobId));
  require(waited.every((phase) => phase === "queued"), "the second export waits until the first is done");
  const end = await ended(jobs, second.jobId);
  require(end.phase === "done" && ["one.mp4", "two.mp4"].every((file) => factsOf(join(videos, file))["video nb_read_packets"] === "240"), "both are finished");
  require(await within(GONE_WITHIN_MS, () => !workersOf(pid).length), "no process stays");
  await stop();
}

/** Every decoded picture and every packet of sound, as one number. */
const contentsOf = (file: string) =>
  execFileSync("ffmpeg", ["-v", "error", "-nostdin", "-threads", "2", "-i", file, "-f", "md5", "-"], { encoding: "utf8" }).trim();

async function twice() {
  const { client, jobs, stop } = await openServer("twice");
  for (const encoder of ["hardware", "software"] as const) {
    const contents: Array<string> = [];
    for (const name of ["first", "second"]) {
      const output = join(videos, `${name}-${encoder}.mp4`);
      const { jobId } = await client.ok("export.start", request(output, { range: { from: 0, to: 120 }, video: { encoder } }));
      await ended(jobs, jobId);
      contents.push(contentsOf(output));
    }
    require(contents[0] === contents[1], `the same project twice, ${encoder}: ${contents.join(" and ")}`);
  }
  await stop();
}

const isKeptAwake = () => execFileSync("pmset", ["-g", "assertions"], { encoding: "utf8" }).includes("Exporting a video");

async function killed(name: string, withWorker: boolean) {
  const { client, jobs, pid, stop } = await openServer(name);
  const output = join(videos, `${name}.mp4`);
  const { jobId } = await client.ok("export.start", request(output));
  await jobWhen(jobs, jobId, (job) => job.phase === "rendering");
  await wait(1500);
  const workers = workersOf(pid);
  require(isKeptAwake(), `${name}: the Mac is kept awake meanwhile`);
  if (withWorker) for (const worker of workers) process.kill(worker, "SIGKILL");
  process.kill(pid, "SIGKILL");
  const areGone = await within(GONE_WITHIN_MS, () => !workers.some(isAlive));
  await wait(500);
  await stop();
  require(!isKeptAwake(), `${name}: the Mac may sleep again`);
  require(workers.length > 0 && areGone, `${name}: its processes end`);
  require(!existsSync(output), `${name}: no video has the name that was asked for`);
  const left = readdirSync(videos).filter((file) => file.startsWith(".") || file.startsWith(name));
  require(withWorker ? left.every((file) => file.startsWith(".uncut-export-")) : !left.length, `${name}: left ${left.join(" ") || "nothing"}`);
}

async function sweptLater() {
  const { client, jobs, stop } = await openServer("later");
  const { jobId } = await client.ok("export.start", request(join(videos, "later.mp4"), { range: { from: 0, to: 60 } }));
  await ended(jobs, jobId);
  require(!readdirSync(videos).some((file) => file.startsWith(".")), "the next export clears what the killed one left");
  await stop();
}

async function fullDisk() {
  const image = join(scratch, "small.dmg");
  const disk = join(scratch, "small-disk");
  execFileSync("hdiutil", ["create", "-quiet", "-size", SMALL_DISK, "-fs", "APFS", "-volname", "small", image]);
  execFileSync("hdiutil", ["attach", "-quiet", "-nobrowse", "-mountpoint", disk, image]);
  const { client, jobs, stop } = await openServer("full");
  try {
    for (const encoder of ["hardware", "software"] as const) {
      const { jobId } = await client.ok("export.start", request(join(disk, `${encoder}.mp4`), { quality: "high", video: { encoder } }));
      const end = await ended(jobs, jobId);
      require(end.phase === "failed" && /space|full/i.test(end.error ?? ""), `full disk, ${encoder}: ${end.phase}, "${end.error}"`);
      const left = readdirSync(disk).filter((file) => file !== ".fseventsd" && file !== ".Trashes");
      require(!left.length, `full disk, ${encoder}: left ${left.join(" ") || "nothing"}`);
    }
  } finally {
    await stop();
    execFileSync("hdiutil", ["detach", "-quiet", "-force", disk]);
  }
}

async function refused() {
  const { client, jobs, stop } = await openServer("refused");
  const locked = join(scratch, "locked");
  mkdirSync(locked);
  chmodSync(locked, 0o555);
  const reasonFor = (asked: ExportRequest) => client.ok("export.start", asked).then(
    () => "accepted",
    (error: { reason?: string; message: string }) => `${error.reason}: ${error.message}`,
  );
  const readOnly = await reasonFor(request(join(locked, "film.mp4")));
  require(!readOnly.startsWith("accepted") && !readdirSync(locked).length, `read-only folder: ${readOnly}`);
  const mine = join(videos, "mine.mp4");
  writeFileSync(mine, "mine");
  const taken = await reasonFor(request(mine));
  require(taken.startsWith("exists"), `a name that is taken: ${taken}`);

  const late = join(videos, "late.mp4");
  const { jobId } = await client.ok("export.start", request(late, { range: { from: 0, to: 240 } }));
  writeFileSync(late, "came later");
  const end = await ended(jobs, jobId);
  const isKept = execFileSync("cat", [late], { encoding: "utf8" }) === "came later";
  require(end.phase === "failed" && isKept, `a file that takes the name meanwhile stays: ${end.phase}, "${end.error}"`);
  await stop();
}

const stages: Record<string, () => Promise<void>> = {
  cancelled,
  cancelledAtTheEnd,
  queued,
  twice,
  "app-killed": () => killed("app-killed", false),
  "app-and-worker-killed": () => killed("app-and-worker-killed", true),
  sweptLater,
  fullDisk,
  refused,
};
try {
  for (const stage of Object.values(stages)) await stage();
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
console.log(failures.length ? `${failures.length} FAILED` : "every export ended as it should");
process.exit(failures.length ? 1 : 0);
