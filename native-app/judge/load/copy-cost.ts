import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";

import {
  clipsBackwards,
  createProject,
  importAll,
  PATIENCE_MS,
  startNative,
  startTypeScript,
  type Backwards,
  type Json,
  type Side,
} from "./copies-of-footage.ts";
import { ffmpeg, makeOnce } from "./media.ts";
import { PROJECTS } from "./paths.ts";
import { usageDuring } from "./tools.ts";

const USAGE = `node copy-cost.ts --scratch <folder> [--runs <n>] [--only <part of a name>]
What a copy costs in the TypeScript app and in uncut-server --release: time, CPU and memory of the server
and the ffmpeg it runs, from the import of a file to its finished copy.`;

const { values: options } = parseArgs({
  options: { scratch: { type: "string" }, runs: { type: "string", default: "3" }, only: { type: "string", default: "" } },
});
if (!options.scratch) {
  console.error(USAGE);
  process.exit(2);
}

interface Case {
  readonly name: string;
  readonly file: string;
  readonly backwards?: Backwards;
}

const scratch = realpathSync(options.scratch);
const footage4k60 = join(PROJECTS, "footage-4k60.mp4");
const CASES: ReadonlyArray<Case> = [
  { name: "small copy of 24 s of 4K60 HEVC", file: footage4k60 },
  { name: "small copy of 10 s of 4K30 HLG", file: makeHlg4k() },
  { name: "backwards copy of 5 s of 4K60 HEVC", file: footage4k60, backwards: { media: "footage-4k60", in: 0, duration: 150 } },
];
const APPS = { typescript: startTypeScript, native: startNative };

function makeHlg4k() {
  const tags = "setparams=color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc";
  const picture = `noise=alls=14:allf=t,scale=3840:2160:out_color_matrix=bt2020:out_range=tv,format=p010le,${tags}`;
  return makeOnce(join(scratch, "hlg-4k30.mp4"), (out) =>
    ffmpeg([
      ...["-f", "lavfi", "-i", "testsrc2=size=1920x1080:rate=30", "-t", "10", "-vf", picture],
      ...["-c:v", "hevc_videotoolbox", "-profile:v", "main10", "-b:v", "60M", "-g", "60", "-tag:v", "hvc1", out],
    ]),
  );
}

async function makeCopy(side: Side, { file, backwards }: Case) {
  await createProject(side);
  const copies = side.client.subscribe("media.proxies");
  const project = await importAll(side, [file]);
  if (backwards) await side.client.ok("project.edit", { ops: clipsBackwards(project, [backwards]) });
  const began = performance.now();
  await copies.until((states) => states.length === 1 && states[0].phase === "done", PATIENCE_MS);
  return (performance.now() - began) / 1000;
}

async function measure(entry: Case, app: keyof typeof APPS): Promise<Json> {
  const folder = mkdtempSync(join(scratch, "cost-"));
  mkdirSync(folder, { recursive: true });
  const side = await APPS[app](folder, entry.backwards ? "off" : "");
  try {
    const { value: seconds, usage } = await usageDuring(side.pid, () => makeCopy(side, entry));
    return {
      case: entry.name,
      app,
      seconds: Number(seconds.toFixed(2)),
      cpuSeconds: usage.cpuSeconds,
      peakFootprintMb: usage.peakFootprintMb,
      load: usage.load,
    };
  } finally {
    side.client.close();
    await side.stop();
    if (existsSync(folder)) rmSync(folder, { recursive: true });
  }
}

for (const entry of CASES.filter(({ name }) => name.includes(options.only)))
  for (let run = 0; run < Number(options.runs); run++)
    for (const app of ["typescript", "native"] as const) console.log(JSON.stringify(await measure(entry, app)));
process.exit(0);
