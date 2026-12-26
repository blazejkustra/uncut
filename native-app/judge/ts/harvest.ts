import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { firedRules } from "./answer/checks.ts";
import { answer } from "./answer/index.ts";
import { FEATURE_OF, sessionCovers } from "./gen/features.ts";
import { tellingFrames } from "./gen/frames.ts";
import type { Harvested } from "./harvest/recorder.ts";
import { type Case, FAMILIES, type Family, type Line, Projects } from "./lib/cases.ts";
import { loadCore, type ModuleManifest, type Project, REPOSITORY } from "./lib/core.ts";
import { Random } from "./lib/random.ts";

const USAGE = `node harvest.ts --out <folder>
  --tests <repository>  where the tests run: the same commit with every package installed (default: this one)
  --folder <folder>     the tests to record (default: test/core)
  --per-line <n>        how many cases one line of a test may give (default 6, of checks ten times as many)`;

const { values } = parseArgs({
  options: {
    out: { type: "string" },
    tests: { type: "string", default: REPOSITORY },
    folder: { type: "string", default: "test/core" },
    "per-line": { type: "string", default: "6" },
  },
});
if (!values.out) {
  console.error(USAGE);
  process.exit(2);
}

const TOLERANCES: Readonly<Record<string, string>> = {
  "edit.session": "float-sum",
  "timeline.flatten": "float-sum",
  "timeline.visualsAt": "float",
  "audio.audibleAt": "float",
  "audio.outputGains": "float",
  "audio.duckCurves": "float",
};

/** The tests of the checks ask through one helper each. */
const MORE_PER_LINE: Partial<Record<Family, number>> = { checks: 10 };
/** Larger inputs of the checks measure speed. */
const LARGEST_CHECK_INPUT = 100_000;

const core = await loadCore();
const builtins = new Map([...core.modules].map(([id, manifest]) => [id, JSON.stringify(manifest)]));
const customModules = new Map<string, string>();
const left = { "over the limit of one line": 0, "with a module id that has two meanings": 0, "that crash": 0, "with a path of the test's scratch folder": 0, "that measure speed": 0 };

function recordTests(): Array<Harvested> {
  const scratch = mkdtempSync(join(tmpdir(), "judge-harvest-"));
  const target = join(scratch, "calls.jsonl");
  writeFileSync(target, "");
  const folder = join(values.tests, values.folder);
  for (const name of readdirSync(folder).filter((f) => f.endsWith(".test.ts"))) {
    const run = spawnSync(process.execPath, ["--import", join(import.meta.dirname, "harvest/hooks.ts"), join(folder, name)], {
      cwd: values.tests,
      env: { ...process.env, JUDGE_HARVEST: target },
      timeout: 120_000,
      encoding: "utf8",
    });
    if (run.status !== 0) console.log(`${name}: ended with ${run.status ?? run.signal}`);
  }
  const lines = readFileSync(target, "utf8").split("\n").filter(Boolean);
  rmSync(scratch, { recursive: true });
  return lines.map((line) => JSON.parse(line) as Harvested);
}

/** Validators are cached by module id for the whole run, so one id can only ever mean one manifest. */
function withModules({ modules, ...input }: Record<string, any>): Record<string, unknown> | undefined {
  const extraModules = (modules as ReadonlyArray<ModuleManifest>).filter((m) => builtins.get(m.id) !== JSON.stringify(m));
  for (const manifest of extraModules) {
    const text = JSON.stringify(manifest);
    if (builtins.has(manifest.id) || (customModules.get(manifest.id) ?? text) !== text) return undefined;
    customModules.set(manifest.id, text);
  }
  const given = new Set((modules as ReadonlyArray<ModuleManifest>).map((m) => m.id));
  const withoutModules = [...builtins.keys()].filter((id) => !given.has(id));
  return { ...input, ...(extraModules.length ? { extraModules } : {}), ...(withoutModules.length ? { withoutModules } : {}) };
}

function mergedByProject(calls: ReadonlyArray<Harvested>): Array<Harvested> {
  const merged = new Map<string, Harvested>();
  for (const call of calls) {
    const list = call.input.frames ? "frames" : call.input.at ? "at" : undefined;
    const key = list ? JSON.stringify([call.fn, call.source.split(":")[0], call.input.project]) : JSON.stringify([call.fn, call.input]);
    const known = merged.get(key);
    if (!known) merged.set(key, structuredClone(call));
    else if (list) {
      const all = known.input[list] as Array<unknown>;
      const value = (call.input[list] as ReadonlyArray<unknown>)[0];
      if (!all.some((v) => JSON.stringify(v) === JSON.stringify(value))) all.push(value);
    }
  }
  return [...merged.values()];
}

function completeInput({ fn, input }: Harvested): Record<string, unknown> | undefined {
  if (fn === "validate.project") return withModules(input);
  if (fn === "audio.duckCurves") return { ...input, frames: tellingFrames(core, input.project as Project, new Random(1), 12) };
  return input;
}

function coversOf({ fn, input }: Omit<Case, "source">, answer: any): Partial<Case> {
  if (fn === "checks.run") return { covers: firedRules(answer) };
  return fn === "edit.session" ? { covers: sessionCovers(input.steps, answer.steps) } : {};
}

function caseOf(call: Harvested, id: string): Case | undefined {
  const input = completeInput(call);
  if (!input) {
    left["with a module id that has two meanings"]++;
    return undefined;
  }
  if (JSON.stringify(input).includes(tmpdir())) {
    left["with a path of the test's scratch folder"]++;
    return undefined;
  }
  if (call.fn.startsWith("checks.") && JSON.stringify(input).length > LARGEST_CHECK_INPUT) {
    left["that measure speed"]++;
    return undefined;
  }
  const task = { id, feature: FEATURE_OF[call.fn]!, fn: call.fn, input, tolerance: TOLERANCES[call.fn] ?? "exact", source: call.source };
  const expect = answer(core, new Projects(core), task);
  if ("ok" in expect) return { ...task, ...coversOf(task, expect.ok), expect };
  left["that crash"]++;
  return undefined;
}

const written = new Map<Family, Array<Line>>(FAMILIES.map((f) => [f, []]));
const perLine = new Map<string, number>();

for (const call of mergedByProject(recordTests())) {
  const family = call.fn.split(".")[0] as Family;
  const place = `${call.fn}.${call.source.replace(/^test\//, "").replace(".test.ts", "")}`;
  const number = (perLine.get(place) ?? 0) + 1;
  if (number > Number(values["per-line"]) * (MORE_PER_LINE[family] ?? 1)) {
    left["over the limit of one line"]++;
    continue;
  }
  const task = caseOf(call, `${place}.${number}`);
  if (!task) continue;
  perLine.set(place, number);
  written.get(family)!.push(task);
}

for (const [family, lines] of written) {
  mkdirSync(join(values.out, family), { recursive: true });
  writeFileSync(join(values.out, family, "tests.jsonl"), lines.map((line) => `${JSON.stringify(line)}\n`).join(""));
  console.log(`${family}: ${lines.length} cases`);
}
for (const [reason, count] of Object.entries(left)) console.log(`left out: ${count} calls ${reason}`);
