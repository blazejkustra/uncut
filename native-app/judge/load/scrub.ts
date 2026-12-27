import { cpSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

import { driverAt, prepareDataDir, start } from "./app-native.ts";
import { REFERENCE, RESULTS, TYPESCRIPT_APP } from "./paths.ts";
import { projectDir } from "./projects.ts";
import { stopOrphans, usageDuring } from "./tools.ts";

const SECONDS = 15;
const MOVES_PER_SECOND = 60;
const SETTLE_MS = 15_000;
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

interface Place {
  readonly x: number;
  readonly y: number;
  readonly width: number;
}

interface Pointer {
  readonly pid: number;
  /** Of the ruler. */
  readonly place: Place;
  readonly down: (x: number, y: number) => Promise<unknown>;
  /** Milliseconds the window took for the move, where the app says. */
  readonly drag: (x: number, y: number) => Promise<number | undefined>;
  readonly up: (x: number, y: number) => Promise<unknown>;
  /** Pictures shown so far, where the app says. */
  readonly drawn?: () => Promise<number>;
  readonly close: () => Promise<void>;
}

/** Holds the playhead and moves it to and fro over the ruler, one way in four seconds. */
async function scrub({ place, down, drag, up, drawn }: Pointer) {
  const y = place.y;
  const at = (seconds: number) => {
    const way = (seconds / 4) % 2;
    return place.x + place.width * (0.05 + 0.9 * (way < 1 ? way : 2 - way));
  };
  await down(at(0), y);
  const drawnBefore = await drawn?.();
  const started = performance.now();
  const times: Array<number> = [];
  let moves = 0;
  while (performance.now() - started < SECONDS * 1000) {
    times.push((await drag(at((performance.now() - started) / 1000), y)) ?? 0);
    moves += 1;
    await wait(Math.max(0, started + (moves * 1000) / MOVES_PER_SECOND - performance.now()));
  }
  const pictures = drawnBefore === undefined ? undefined : (await drawn!()) - drawnBefore;
  await up(at(SECONDS), y);
  times.sort((a, b) => a - b);
  const windowMs = pictures === undefined ? undefined : { median: times[times.length >> 1], p99: times[Math.floor(times.length * 0.99)], worst: times.at(-1) };
  return { moves, pictures, windowMs };
}

async function nativePointer(dataDir: string, project: string): Promise<Pointer> {
  prepareDataDir(dataDir, [project]);
  const app = start(dataDir);
  const { ask, close } = await driverAt(app.socket);
  await ask({ do: "waitIdle" });
  await ask({ do: "time", what: { open: { dir: project } } });
  const { lanesAt } = await ask<{ lanesAt: ReadonlyArray<number> }>({ do: "state" });
  const [x = 0, top = 0, width = 0] = lanesAt;
  const pointer = (kind: string) => (x: number, y: number) => ask({ do: "pointer", kind, x, y, clicks: 1, held: {} });
  const drag = async (x: number, y: number) => (await ask<{ ms: number }>({ do: "pointer", kind: "drag", x, y, clicks: 1, held: {}, at_once: true })).ms;
  return {
    pid: app.pid,
    place: { x, y: top - 10, width },
    down: pointer("down"),
    drag,
    up: pointer("up"),
    drawn: async () => (await ask<{ player: { drawn: number } }>({ do: "state" })).player.drawn,
    close: async () => {
      await ask({ do: "quit" }).catch(() => undefined);
      close();
      await app.exited;
    },
  };
}

async function typescriptPointer(dataDir: string, project: string): Promise<Pointer> {
  process.chdir(REFERENCE);
  const path = pathToFileURL(join(REFERENCE, "test/helpers/app.ts")).href;
  const { launchApp, waitForWelcome } = (await import(path)) as typeof import("../../../test/helpers/app.ts");
  mkdirSync(dataDir, { recursive: true });
  writeFileSync(join(dataDir, "settings.json"), JSON.stringify({ onboarded: true }));
  writeFileSync(join(dataDir, "recents.json"), JSON.stringify([{ dir: project, name: "heavy", openedAt: new Date().toISOString() }]));
  const app = await launchApp({ command: TYPESCRIPT_APP, env: { UNCUT_DATA_DIR: dataDir, UNCUT_PROXIES: process.env.UNCUT_LOAD_PROXIES ?? "off" } });
  const { page } = app;
  await waitForWelcome(page);
  await page.click("[data-testid=recent]");
  const ruler = (await page.waitForSelector("[data-testid=ruler]"))!;
  const { x, y, width, height } = (await ruler.boundingBox())!;
  const seen = Math.min(width, (await page.evaluate(() => window.innerWidth)) - x);
  return {
    pid: app.proc.pid!,
    place: { x, y: y + height / 2, width: seen },
    down: async (x, y) => {
      await page.mouse.move(x, y);
      await page.mouse.down();
    },
    drag: async (x, y) => {
      await page.mouse.move(x, y);
      return undefined;
    },
    up: () => page.mouse.up(),
    close: () => app.close(),
  };
}

const { values } = parseArgs({ options: { app: { type: "string", default: "native" }, runs: { type: "string", default: "3" } } });
const open = values.app === "native" ? nativePointer : typescriptPointer;
const samples = [];
for (let run = 0; run < Number(values.runs); run++) {
  const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-load-")));
  try {
    const project = join(folder, "heavy.uncut");
    cpSync(projectDir("heavy"), project, { recursive: true });
    const pointer = await open(join(folder, "data"), project);
    try {
      await wait(SETTLE_MS);
      const { value, usage } = await usageDuring(pointer.pid, () => scrub(pointer));
      samples.push({ ...value, ...usage });
      console.log(JSON.stringify(samples.at(-1)));
    } finally {
      await pointer.close();
      stopOrphans();
    }
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}
mkdirSync(join(RESULTS, values.app), { recursive: true });
writeFileSync(join(RESULTS, values.app, "scrub.json"), JSON.stringify({ row: "scrub", app: values.app, at: new Date().toISOString(), samples }, null, 2));
process.exit(0);
