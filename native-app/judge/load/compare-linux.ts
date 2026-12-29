import { execFileSync, spawn } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { createInterface } from "node:readline";
import { parseArgs } from "node:util";

import { EXPORT_CASES, type ExportCase } from "./export-cases.ts";
import { exportCase, isProRes, madeIn, masterOf, withMaster } from "./export-runs.ts";
import { shown, verdictOn } from "./export-verdict.ts";
import { connectNative, startNativeServer, TOKEN } from "./native-server.ts";
import { OUTPUT } from "./paths.ts";

/**
 * Exports the same project copies with uncut-server on this Mac and in a Linux container that has no
 * GPU, both with the software encoders, and compares the files. The image has ffmpeg and a Vulkan
 * driver that runs on the processor. Take both slots of the machine.
 */
const { values: options } = parseArgs({
  options: {
    image: { type: "string", default: "uncut-b9-build" },
    target: { type: "string", default: "uncut-b9-target" },
    program: { type: "string", default: "release/uncut-server" },
    only: { type: "string", default: "" },
  },
});
const NAME = `uncut-compare-linux-${process.pid}`;
const PORT = 7777;
const LIMITS = ["--cpus=4", "--memory=4g"];
/** Every codec, HDR, text, a changing speed and the mixer. The software GPU is too slow for 4K. */
const CASES = [
  ...["hlg", "pq-mastered", "speed-ramp", "half-opacity-prores-hq", "title-prores-4444", "typed-title"],
  ...["mix-gain-fades-pan", "mix-ducking", "mix-limiter-master", "mix-gain-fades-pan-aac"],
];

const withSoftware = (entry: ExportCase): ExportCase => ({ ...entry, request: { ...entry.request, video: { ...entry.request.video, encoder: "software" } } });

/** Titles are in the font of the system's interface, which only a Mac has. The bundled fonts have to look the same everywhere. */
function withBundledFont(entry: ExportCase, folder: string): ExportCase {
  if (entry.pictures !== "text") return entry;
  const project = join(folder, basename(entry.project));
  cpSync(entry.project, project, { recursive: true });
  const file = join(project, "project.json");
  writeFileSync(file, JSON.stringify({ ...JSON.parse(readFileSync(file, "utf8")), theme: { fonts: { sans: "DM Sans" } } }));
  return { ...entry, project };
}

async function startLinuxServer(folder: string) {
  const mounts = ["-v", `${folder}:${folder}`, "-v", `${OUTPUT}:${OUTPUT}:ro`, "-v", `${options.target}:/target:ro`];
  const server = [`/target/${options.program}`, "--host", "0.0.0.0", "--port", String(PORT), "--data-dir", "/tmp/data"];
  const publish = ["-p", `127.0.0.1::${PORT}`, "-e", `UNCUT_TOKEN=${TOKEN}`];
  const child = spawn("docker", ["run", "--rm", "--init", "--name", NAME, ...LIMITS, ...mounts, ...publish, options.image, ...server], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const exited = new Promise((resolve) => child.once("exit", resolve));
  const { value: ready } = await createInterface({ input: child.stdout })[Symbol.asyncIterator]().next();
  if (!ready) throw new Error("the server in the container ended before it was ready");
  const address = execFileSync("docker", ["port", NAME, String(PORT)], { encoding: "utf8" }).trim();
  const client = await connectNative(Number(address.slice(address.lastIndexOf(":") + 1)));
  const stop = async () => {
    client.close();
    execFileSync("docker", ["stop", "--time", "10", NAME], { stdio: "ignore" });
    await exited;
  };
  return { client, stop };
}

const scratch = realpathSync(mkdtempSync(join(tmpdir(), "uncut-linux-")));
const [macFolder, linuxFolder, projects] = [join(scratch, "mac"), join(scratch, "linux"), join(scratch, "projects")];
for (const folder of [macFolder, linuxFolder, projects]) mkdirSync(folder);
const entries = EXPORT_CASES.filter(({ name }) => CASES.includes(name) && name.includes(options.only)).map((entry) => withBundledFont(withSoftware(entry), projects));
let agreeing = 0;
try {
  const mac = await startNativeServer(macFolder);
  for (const entry of entries.flatMap(withMaster)) await exportCase(mac.client, entry, macFolder);
  mac.client.close();
  await mac.stop();

  const linux = await startLinuxServer(linuxFolder);
  try {
    for (const entry of entries) {
      const started = performance.now();
      const warnings = await exportCase(linux.client, entry, linuxFolder);
      const seconds = ((performance.now() - started) / 1000).toFixed(1);
      if (!isProRes(entry)) await exportCase(linux.client, masterOf(entry), linuxFolder);
      const verdict = verdictOn(entry, madeIn(macFolder, entry), madeIn(linuxFolder, entry), warnings, scratch);
      agreeing += verdict.faults.length ? 0 : 1;
      console.log(`${shown(verdict)} (${seconds} s)`);
    }
  } finally {
    await linux.stop();
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
console.log(`${agreeing} of ${entries.length} exports agree`);
process.exit(agreeing === entries.length ? 0 : 1);
