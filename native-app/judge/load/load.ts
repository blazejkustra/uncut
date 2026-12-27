import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { loadavg, tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

import { appUnderTest, type AppUnderTest, type ExportRequest, type RunningApp } from "./app.ts";
import { RESULTS } from "./paths.ts";
import { drawWithScripts, prepareProjects, projectDir, type ProjectName } from "./projects.ts";
import { powerSource, stopOrphans, usageDuring, usageFor } from "./tools.ts";

const USAGE = `node load.ts <row> [--app typescript] [--runs 3]
rows: prepare, ROWS
UNCUT_LOAD_PROXIES=on lets the app play small copies of the footage.`;
const IDLE_SECONDS = 60;
const SETTLE_MS = 15_000;
const EDITS_PER_RUN = 20;
const SPLIT_FRAME = 7;
const COPY_LIMIT_MS = 5 * 60_000;
const USES_PROXIES = (process.env.UNCUT_LOAD_PROXIES ?? "off") !== "off";
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

type Sample = Record<string, unknown>;
interface Row {
  readonly shown: ReadonlyArray<string>;
  /** Runs before the counted ones, to fill caches. */
  readonly warmUps?: number;
  readonly run: (app: AppUnderTest, folder: string) => Promise<Sample>;
}

const EXPORTS: Record<string, { project: ProjectName; request: Omit<ExportRequest, "output" | "loudness"> }> = {
  "export-draft": { project: "footage", request: { quality: "draft" } },
  "export-standard": { project: "footage", request: { quality: "standard" } },
  "export-high": { project: "footage", request: { quality: "high" } },
  "export-high-hardware": { project: "footage", request: { quality: "high", video: { encoder: "hardware" } } },
  "export-stack": { project: "stack", request: { quality: "standard" } },
  "export-motion": { project: "motion", request: { quality: "high", motionBlur: false } },
  "export-motion-blur": { project: "motion", request: { quality: "high", motionBlur: true } },
};
const USAGE_SHOWN = ["cpuPercent", "gpuPercent", "peakRssMb", "peakFootprintMb", "watts"];

/** A copy of the project (its media stay where they are) without the last run's history, but with its caches. */
function workingCopy(app: AppUnderTest, name: ProjectName, folder: string) {
  const copy = join(folder, `${name}.uncut`);
  for (const file of ["history.db", "history.db-wal", "history.db-shm"]) rmSync(join(copy, file), { force: true });
  cpSync(projectDir(name), copy, { recursive: true });
  if (app.drawsScripts) drawWithScripts(copy);
  return copy;
}

async function withApp<T>(app: AppUnderTest, folder: string, name: ProjectName, work: (running: RunningApp, dir: string) => Promise<T>) {
  const dir = workingCopy(app, name, folder);
  const running = await app.launch(join(folder, "data"), [dir]);
  try {
    return await work(running, dir);
  } finally {
    await running.close();
    const orphans = stopOrphans();
    if (orphans) console.log(`${name}: the app left ${orphans} ffmpeg running after it quit`);
  }
}

/** Until a small copy is there and none is being made. */
async function untilCopied(dir: string) {
  const folder = join(dir, ".cache/proxies");
  for (const until = Date.now() + COPY_LIMIT_MS; Date.now() < until; await wait(1000)) {
    const files = existsSync(folder) ? readdirSync(folder) : [];
    if (files.length && files.every((file) => /^[^.].*\.mp4$/.test(file))) return wait(SETTLE_MS);
  }
  throw new Error("the footage never got its small copies");
}

const idle = (app: AppUnderTest, folder: string) =>
  withApp(app, folder, "heavy", async (running, dir) => {
    await running.openProject(dir);
    await wait(SETTLE_MS);
    await running.letGo();
    await wait(2000);
    return usageFor(running.pid, IDLE_SECONDS);
  });

const play = (name: ProjectName) => (app: AppUnderTest, folder: string) =>
  withApp(app, folder, name, async (running, dir) => {
    await running.openProject(dir);
    await wait(SETTLE_MS);
    if (USES_PROXIES) await untilCopied(dir);
    const { usage } = await usageDuring(running.pid, running.playThrough);
    return usage;
  });

const open = (name: ProjectName) => (app: AppUnderTest, folder: string) =>
  withApp(app, folder, name, async (running, dir) => ({ firstPictureMs: await running.openProject(dir) }));

const median = (values: ReadonlyArray<number>) => {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = sorted.length >> 1;
  return sorted.length % 2 ? sorted[middle]! : (sorted[middle - 1]! + sorted[middle]!) / 2;
};

async function editAndUndoTimes(edit: () => Promise<number>, undo: () => Promise<number>) {
  const edits: Array<number> = [];
  const undos: Array<number> = [];
  for (let i = 0; i < EDITS_PER_RUN; i++) {
    edits.push(await edit());
    await wait(200);
    undos.push(await undo());
    await wait(200);
  }
  return { edits, undos };
}

const editing = (app: AppUnderTest, folder: string) =>
  withApp(app, folder, "many-items", async (running, dir) => {
    await running.openProject(dir);
    await wait(SETTLE_MS);
    const split = { ops: [{ op: "split_item", item: "cut-500", at: SPLIT_FRAME, newId: "cut-500-b" }], summary: "Split" };
    const engine = await editAndUndoTimes(
      () => running.timedCall("project.edit", split),
      () => running.timedCall("project.undo", {}),
    );
    await running.placePlayhead(SPLIT_FRAME);
    const window = await editAndUndoTimes(running.splitAtPlayhead, running.undo);
    return {
      engineEditMs: median(engine.edits),
      engineUndoMs: median(engine.undos),
      paintedEditMs: median(window.edits),
      paintedUndoMs: median(window.undos),
      worstPaintedEditMs: Math.max(...window.edits),
      worstPaintedUndoMs: Math.max(...window.undos),
    };
  });

const exportRow = ({ project, request }: (typeof EXPORTS)[string]): Row => ({
  shown: ["wallSeconds", ...USAGE_SHOWN],
  run: (app, folder) =>
    withApp(app, folder, project, async (running, dir) => {
      await running.openProject(dir).catch(() => undefined);
      await wait(SETTLE_MS);
      const output = join(folder, "export.mp4");
      const { value, usage } = await usageDuring(running.pid, () => running.exportVideo({ ...request, output, loudness: "off", overwrite: true }));
      return { ...usage, ...value };
    }),
});

const ROWS: Record<string, Row> = {
  idle: { shown: ["cpuPercent", "gpuPercent", "idleWakeupsPerSecond", "interruptWakeupsPerSecond", "watts", "peakRssMb", "peakFootprintMb"], run: idle },
  play: { shown: USAGE_SHOWN, run: play("heavy") },
  "play-stack": { shown: USAGE_SHOWN, run: play("stack") },
  "play-motion": { shown: USAGE_SHOWN, run: play("motion") },
  launch: { shown: ["windowMs", "firstPaintMs", "lastPaintMs"], warmUps: 1, run: async (app, folder) => ({ ...(await app.timeLaunch(join(folder, "data"))) }) },
  "open-heavy": { shown: ["firstPictureMs"], warmUps: 1, run: open("heavy") },
  "open-many-items": { shown: ["firstPictureMs"], warmUps: 1, run: open("many-items") },
  edit: { shown: ["engineEditMs", "engineUndoMs", "paintedEditMs", "paintedUndoMs", "worstPaintedEditMs", "worstPaintedUndoMs"], run: editing },
  ...Object.fromEntries(Object.entries(EXPORTS).map(([name, spec]) => [name, exportRow(spec)])),
};

const round = (value: number) => Math.round(value * 100) / 100;

function summary(row: Row, samples: ReadonlyArray<Sample>) {
  return Object.fromEntries(
    row.shown.map((key) => {
      const values = samples.map((sample) => Number(sample[key]));
      return [key, { median: round(median(values)), min: round(Math.min(...values)), max: round(Math.max(...values)) }];
    }),
  );
}

async function measure(name: string, appName: string, runs: number) {
  const row = ROWS[name];
  if (!row) throw new Error(`unknown row ${name}`);
  const app = await appUnderTest(appName);
  const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-load-")));
  const samples: Array<Sample> = [];
  try {
    for (let i = -(row.warmUps ?? 0); i < runs; i++) {
      const sample = { loadBefore: loadavg().map(round), power: powerSource(), ...(await row.run(app, folder)) };
      console.log(`${name} ${i < 0 ? "warm-up" : `run ${i + 1}`}: ${JSON.stringify(sample)}`);
      if (i >= 0) samples.push(sample);
    }
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
  const result = { row: name, app: appName, at: new Date().toISOString(), summary: summary(row, samples), samples };
  mkdirSync(join(RESULTS, appName), { recursive: true });
  writeFileSync(join(RESULTS, appName, `${name}.json`), JSON.stringify(result, null, 2));
  console.log(`${name} summary: ${JSON.stringify(result.summary)}`);
}

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { app: { type: "string", default: "typescript" }, runs: { type: "string", default: "3" } },
});
if (!positionals.length) throw new Error(USAGE.replace("ROWS", Object.keys(ROWS).join(", ")));
for (const name of positionals) {
  if (name === "prepare") prepareProjects();
  else await measure(name, values.app, Number(values.runs));
}
process.exit(0);
