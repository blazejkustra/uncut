import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { connect, type Socket } from "node:net";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

import type { AppUnderTest, ExportOutcome, ExportRequest, LaunchTimes, RunningApp } from "./app.ts";
import type { ExportJob } from "./export-job.ts";
import { windowSeen } from "./tools.ts";

const APP = process.env.UNCUT_NATIVE_APP ?? resolve(import.meta.dirname, "../../target/release/uncut");
const KEYS = { s: 1, z: 6, space: 49, home: 115, right: 124 } as const;
const EXPORT_TIMEOUT_MS = 20 * 60_000;
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

interface State {
  readonly frame: number;
  readonly playing: boolean;
  readonly firstDrawnAt: number | null;
  readonly player: { readonly drawn: number; readonly skipped: number; readonly late: number; readonly stalledMs: number; readonly slowestMs: number };
  readonly exports: ReadonlyArray<ExportJob>;
}

async function reach(socket: string): Promise<Socket> {
  for (const until = Date.now() + 20_000; Date.now() < until; await wait(20)) {
    const stream = connect(socket);
    const isOpen = await new Promise<boolean>((resolve) => stream.once("connect", () => resolve(true)).once("error", () => resolve(false)));
    if (isOpen) return stream;
  }
  throw new Error("the app never opened its driver");
}

/** Orders to the app, one line of JSON each, answered in turn. */
export async function driverAt(socket: string) {
  const stream = await reach(socket);
  const lines = createInterface({ input: stream })[Symbol.asyncIterator]();
  const ask = async <T>(order: object): Promise<T> => {
    stream.write(`${JSON.stringify(order)}\n`);
    const { value, done } = await lines.next();
    if (done) throw new Error("the app closed its driver");
    const answer = JSON.parse(value) as { ok: T; error?: string };
    if (answer.error) throw new Error(`${JSON.stringify(order)}: ${answer.error}`);
    return answer.ok;
  };
  return { ask, close: () => stream.destroy() };
}

/** App data as after onboarding, with these projects under Recent, and like the other app without smaller copies of footage. */
export function prepareDataDir(dataDir: string, projects: ReadonlyArray<string>) {
  mkdirSync(dataDir, { recursive: true });
  const usesProxies = (process.env.UNCUT_LOAD_PROXIES ?? "off") !== "off";
  writeFileSync(join(dataDir, "ui.json"), JSON.stringify({ usesProxies }));
  const recents = projects.map((dir) => ({ dir, name: dir.slice(dir.lastIndexOf("/") + 1, -".uncut".length), openedAt: new Date().toISOString() }));
  writeFileSync(join(dataDir, "recents.json"), JSON.stringify(recents));
}

export function start(dataDir: string) {
  const socket = join(dataDir, "driver");
  const child = spawn(APP, ["--data", dataDir, "--driver", socket], { stdio: ["ignore", "inherit", "inherit"] });
  const exited = new Promise<void>((resolve) => child.once("exit", () => resolve()));
  return { pid: child.pid!, socket, exited, kill: () => child.kill("SIGKILL") };
}

async function launch(dataDir: string, projects: ReadonlyArray<string>): Promise<RunningApp> {
  prepareDataDir(dataDir, projects);
  const app = start(dataDir);
  const { ask, close } = await driverAt(app.socket);
  await ask({ do: "waitIdle" });
  const state = () => ask<State>({ do: "state" });
  const key = (code: number) => ask({ do: "key", code });
  const timed = async (what: object) => (await ask<{ ms: number }>({ do: "time", what })).ms;

  const playThrough = async () => {
    await key(KEYS.home);
    await wait(1500);
    const before = await state();
    await key(KEYS.space);
    if (!(await state()).playing) throw new Error("it doesn't play");
    const played = await ask<object>({ do: "watchPlay" });
    const { player } = await state();
    const grown = (key: "drawn" | "skipped" | "late" | "stalledMs") => player[key] - before.player[key];
    const pictures = { drawn: grown("drawn"), skipped: grown("skipped"), late: grown("late"), stalledMs: grown("stalledMs"), slowestMs: player.slowestMs };
    console.log(`played: ${JSON.stringify({ ...played, pictures })}`);
  };

  const placePlayhead = async (frame: number) => {
    await key(KEYS.home);
    for (let i = 0; i < frame; i++) await key(KEYS.right);
    const { frame: now } = await state();
    if (now !== frame) throw new Error(`the playhead is at ${now} instead of ${frame}`);
  };

  const exportVideo = async (request: ExportRequest): Promise<ExportOutcome> => {
    const started = performance.now();
    const { answer } = await ask<{ answer: { jobId: string } }>({ do: "call", method: "export.start", payload: request });
    while (performance.now() - started < EXPORT_TIMEOUT_MS) {
      const job = (await state()).exports.find((job) => job.id === answer.jobId);
      if (job?.phase === "done") {
        const { warnings = [], encoder, codec } = job;
        return { wallSeconds: (performance.now() - started) / 1000, warnings, ...(encoder && { encoder }), ...(codec && { codec }) };
      }
      if (job?.phase === "failed" || job?.phase === "cancelled") throw new Error(`export ${job.phase}: ${job.error}`);
      await wait(50);
    }
    throw new Error("the export never ended");
  };

  return {
    pid: app.pid,
    openProject: (dir) => timed({ open: { dir } }),
    playThrough,
    placePlayhead,
    splitAtPlayhead: () => timed({ key: { code: KEYS.s } }),
    undo: () => timed({ key: { code: KEYS.z, held: { command: true } } }),
    timedCall: async (method, payload) => (await ask<{ ms: number }>({ do: "call", method, payload })).ms,
    exportVideo,
    // The driver only answers when asked, so it stays without a cost.
    letGo: async () => undefined,
    close: async () => {
      await ask({ do: "quit" }).catch(() => undefined);
      const isGone = await Promise.race([app.exited.then(() => true), wait(10_000).then(() => false)]);
      close();
      if (isGone) return;
      app.kill();
      throw new Error("the app didn't quit within 10 s");
    },
  };
}

async function timeLaunch(dataDir: string): Promise<LaunchTimes> {
  prepareDataDir(dataDir, []);
  const startedAt = Date.now();
  const app = start(dataDir);
  try {
    const windowAt = await windowSeen(app.pid);
    const { ask, close } = await driverAt(app.socket);
    await ask({ do: "waitIdle" });
    const { firstDrawnAt } = await ask<State>({ do: "state" });
    await ask({ do: "quit" });
    close();
    if (!firstDrawnAt) throw new Error("nothing was drawn");
    // The welcome screen comes whole with its first picture.
    return { windowMs: windowAt - startedAt, firstPaintMs: firstDrawnAt - startedAt, lastPaintMs: firstDrawnAt - startedAt };
  } finally {
    app.kill();
    await app.exited;
  }
}

export const nativeApp: AppUnderTest = { launch, timeLaunch, drawsScripts: true };
