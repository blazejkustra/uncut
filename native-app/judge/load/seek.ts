import { cpSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { loadavg, tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

import { driverAt, prepareDataDir, start } from "./app-native.ts";
import { RESULTS } from "./paths.ts";
import { projectDir } from "./projects.ts";
import { stopOrphans } from "./tools.ts";

/** Eight times to a place six frames before a cut and on from there, as `seekAndPlay` in the TypeScript app's heavy-scene-app.test.ts. */
const SEEKS = 8;
const FRAMES_BEFORE_THE_CUT = 6;
const PLAYED_MS = 1200;
const REST_MS = 500;
const SETTLE_MS = 15_000;
const KEYS = { home: 115, left: 123, down: 125, space: 49 } as const;
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

interface Player {
  readonly stalledMs: number;
  readonly skipped: number;
}

type Driver = Awaited<ReturnType<typeof driverAt>>;

async function seekAndPlay({ ask }: Driver, cuts: number) {
  const key = (code: number) => ask({ do: "key", code });
  const state = () => ask<{ frame: number; playing: boolean; player: Player }>({ do: "state" });
  await key(KEYS.home);
  for (let i = 0; i < cuts; i++) await key(KEYS.down);
  for (let i = 0; i < FRAMES_BEFORE_THE_CUT; i++) await key(KEYS.left);
  await wait(REST_MS);
  const before = await state();
  const { ms } = await ask<{ ms: number }>({ do: "time", what: "play" });
  await wait(PLAYED_MS);
  await key(KEYS.space);
  const after = await state();
  if (after.playing || after.frame <= before.frame) throw new Error(`it didn't play from ${before.frame}`);
  return { frame: before.frame, ms, stalledMs: after.player.stalledMs - before.player.stalledMs, skipped: after.player.skipped - before.player.skipped };
}

async function measure(folder: string) {
  const project = join(folder, "heavy.uncut");
  const dataDir = join(folder, "data");
  cpSync(projectDir("heavy"), project, { recursive: true });
  prepareDataDir(dataDir, [project]);
  const app = start(dataDir);
  const driver = await driverAt(app.socket);
  await driver.ask({ do: "waitIdle" });
  await driver.ask({ do: "time", what: { open: { dir: project } } });
  await wait(SETTLE_MS);
  const seeks = [];
  for (let i = 0; i < SEEKS; i++) seeks.push(await seekAndPlay(driver, 4 + i * 5));
  await driver.ask({ do: "quit" }).catch(() => undefined);
  driver.close();
  await app.exited;
  const times = seeks.map((seek) => seek.ms).sort((a, b) => a - b);
  return { medianMs: times[SEEKS >> 1], worstMs: times.at(-1), load: loadavg(), seeks };
}

const { values } = parseArgs({ options: { runs: { type: "string", default: "3" } } });
const samples = [];
for (let run = 0; run < Number(values.runs); run++) {
  const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-load-")));
  try {
    samples.push(await measure(folder));
    console.log(JSON.stringify(samples.at(-1)));
  } finally {
    stopOrphans();
    rmSync(folder, { recursive: true, force: true });
  }
}
mkdirSync(join(RESULTS, "native"), { recursive: true });
writeFileSync(join(RESULTS, "native", "seek.json"), JSON.stringify({ row: "seek", app: "native", at: new Date().toISOString(), samples }, null, 2));
process.exit(0);
