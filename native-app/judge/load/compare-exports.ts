import { cpSync, existsSync, mkdirSync, mkdtempSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { parseArgs } from "node:util";

import { EXPORT_CASES, type ExportCase } from "./export-cases.ts";
import type { Client } from "./export-job.ts";
import { exportCase, fileOf, isProRes, masterOf } from "./export-runs.ts";
import { isRight, shown, verdictOn, type Made, type Verdict } from "./export-verdict.ts";
import { startSitedServer } from "./ffmpeg-shim.ts";
import { startNativeServer } from "./native-server.ts";
import { OUTPUT } from "./paths.ts";
import { connect } from "./reference-server.ts";

const USAGE = `node compare-exports.ts [--only <part of a name>] [--kept <folder>] [--own <folder>]
Exports each project of export-cases.ts with the TypeScript app and with uncut-server --release, from
copies of the same project, and compares the files. The TypeScript app's stay in --kept
(native-reference/exports), and are made only when they are missing. The native app's go to --own, when it is given.`;

const { values: options } = parseArgs({
  options: {
    only: { type: "string", default: "" },
    kept: { type: "string", default: join(OUTPUT, "exports") },
    own: { type: "string" },
    help: { type: "boolean" },
  },
});
if (options.help) {
  console.log(USAGE);
  process.exit(0);
}

const { kept } = options;
const isLossy = (entry: ExportCase) => !isProRes(entry);
const withMaster = (entry: ExportCase) => (isLossy(entry) ? [entry, masterOf(entry)] : [entry]);
const madeIn = (folder: string, entry: ExportCase): Made => ({
  file: fileOf(entry, folder),
  ...(isLossy(entry) ? { master: fileOf(masterOf(entry), folder) } : {}),
});

async function makeReferences(entries: ReadonlyArray<ExportCase>, scratch: string) {
  const missing = entries.flatMap(withMaster).filter((entry) => !existsSync(fileOf(entry, kept)));
  if (!missing.length) return;
  mkdirSync(kept, { recursive: true });
  const folder = join(scratch, "typescript");
  mkdirSync(folder);
  const server = await startSitedServer(folder);
  const client = await connect(server.ready.port, server.ready.token);
  try {
    for (const entry of missing) {
      const warnings = await exportCase(client, entry, folder);
      renameSync(fileOf(entry, folder), fileOf(entry, kept));
      console.log(`${entry.name}: exported by the TypeScript app ${warnings.join(" ")}`);
    }
  } finally {
    client.close();
    await server.stop();
  }
}

async function compare(client: Client, entry: ExportCase, folder: string, scratch: string) {
  const warnings = await exportCase(client, entry, folder);
  const own = madeIn(folder, entry);
  if (own.master) await exportCase(client, masterOf(entry), folder);
  const verdict = verdictOn(entry, madeIn(kept, entry), own, warnings, scratch);
  console.log(shown(verdict));
  for (const file of [own.file, own.master]) {
    if (!file) continue;
    if (options.own) cpSync(file, join(options.own, basename(file)));
    rmSync(file);
  }
  return verdict;
}

const scratch = realpathSync(mkdtempSync(join(tmpdir(), "uncut-exports-")));
const entries = EXPORT_CASES.filter((entry) => entry.name.includes(options.only));
const verdicts: Array<Verdict> = [];
try {
  await makeReferences(entries, scratch);
  const folder = join(scratch, "native");
  mkdirSync(folder);
  const server = await startNativeServer(folder);
  try {
    for (const entry of entries) verdicts.push(await compare(server.client, entry, folder, scratch));
  } finally {
    server.client.close();
    await server.stop();
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
const waiting = verdicts.filter((verdict) => verdict.waits && isRight(verdict)).length;
const wrong = verdicts.filter((verdict) => !isRight(verdict)).length;
console.log(`${verdicts.length - waiting - wrong} of ${verdicts.length} exports agree, ${waiting} wait, ${wrong} wrong`);
if (!options.only) writeFileSync(join(kept, "native.json"), JSON.stringify(verdicts, null, 1));
process.exit(wrong ? 1 : 0);
