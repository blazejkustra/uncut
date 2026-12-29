import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { parseArgs } from "node:util";
import { FAULTS, type Fault } from "./faults/list.ts";
import { FAMILIES, type Family } from "./lib/cases.ts";
import { REPOSITORY } from "./lib/core.ts";

const USAGE = `node faults.ts [case files or folders]
Breaks a scratch copy of the TypeScript core, one fault at a time, and shows whether the cases catch it.
Without files: the committed cases, then random cases of the fault's family.
  --seeds <n>   random seeds per family (default 200)
  --only <text> only the faults whose name contains the text`;

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { seeds: { type: "string", default: "200" }, only: { type: "string" }, help: { type: "boolean", default: false } },
});
if (values.help) {
  console.log(USAGE);
  process.exit(0);
}

const JUDGE = join(import.meta.dirname, "..");
const scratch = mkdtempSync(join(tmpdir(), "judge-faults-"));
const copy = join(scratch, "repository");

function copyCore() {
  for (const file of ["apps/server/src/project/jsonPatch.ts", "apps/server/src/plugins/contributions.ts", "assets/sfx/library.json"]) {
    mkdirSync(join(copy, dirname(file)), { recursive: true });
    cpSync(join(REPOSITORY, file), join(copy, file));
  }
  symlinkSync(join(REPOSITORY, "apps/server/node_modules"), join(copy, "apps/server/node_modules"));
  cpSync(join(REPOSITORY, "packages/core/src"), join(copy, "packages/core/src"), { recursive: true });
  cpSync(join(REPOSITORY, "packages/core/package.json"), join(copy, "packages/core/package.json"));
  symlinkSync(join(REPOSITORY, "packages/core/node_modules"), join(copy, "packages/core/node_modules"));
  cpSync(join(REPOSITORY, "spec"), join(copy, "spec"), { recursive: true });
}

function node(script: string, args: ReadonlyArray<string>) {
  const run = spawnSync(process.execPath, [join(import.meta.dirname, script), ...args], { encoding: "utf8", maxBuffer: 1 << 28 });
  return { ok: run.status === 0, output: `${run.stdout}${run.stderr}` };
}

function randomCases(family: Family): string {
  const file = join(scratch, `${family}.jsonl`);
  const made = node("generate.ts", ["--family", family, "--seeds", values.seeds, "--seed", "100001", "--out", file]);
  if (!made.ok) throw new Error(made.output);
  return file;
}

const setsOf = new Map<Family, ReadonlyArray<string>>(
  FAMILIES.map((family) => [family, positionals.length ? positionals : [join(JUDGE, "cases", family), randomCases(family)]]),
);

const ask = (cases: string) => node("answer.ts", ["--check", "--core", copy, "--stop-after", "1", cases]);

interface Verdict {
  readonly caught: boolean;
  readonly how: string;
}

function judge(fault: Fault): Verdict {
  for (const cases of setsOf.get(fault.family)!) {
    const { ok, output } = ask(cases);
    const found = /^DIFFERS (.*)$/m.exec(output)?.[1];
    if (found) return { caught: true, how: found.slice(0, 170) };
    if (!ok) throw new Error(`"${fault.name}" broke the core instead of changing it: ${output.slice(0, 500)}`);
  }
  return { caught: false, how: "" };
}

function inject(fault: Fault): Verdict {
  const path = join(copy, "packages/core/src", fault.file);
  const source = readFileSync(path, "utf8");
  if (source.split(fault.find).length !== 2) throw new Error(`"${fault.name}": its text must be in ${fault.file} exactly once`);
  writeFileSync(
    path,
    source.replace(fault.find, () => fault.replace),
  );
  try {
    return judge(fault);
  } finally {
    writeFileSync(path, source);
  }
}

function requireClean(when: string) {
  for (const cases of new Set([...setsOf.values()].flat())) {
    const { ok, output } = ask(cases);
    if (!ok) throw new Error(`The core ${when} doesn't agree with ${cases}: ${output.slice(0, 500)}`);
  }
}

copyCore();
const counts = { caught: 0, MISSED: 0, unreachable: 0 };
const chosen = FAULTS.filter((f) => !values.only || f.name.includes(values.only));
try {
  requireClean("before any fault");
  for (const fault of chosen) {
    const verdict = inject(fault);
    const label = verdict.caught ? "caught" : fault.unreachable ? "unreachable" : "MISSED";
    counts[label]++;
    console.log([label, fault.family, fault.name, verdict.how || fault.unreachable || ""].join("\t"));
  }
  requireClean("after the faults");
} finally {
  rmSync(scratch, { recursive: true });
}
console.log(`${counts.caught} caught, ${counts.MISSED} missed, ${counts.unreachable} can't be reached; the clean copy agrees before and after`);
process.exitCode = counts.MISSED ? 1 : 0;
