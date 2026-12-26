import { readFileSync } from "node:fs";
import { join } from "node:path";
import { type Answer, type Case, isSession, type Projects } from "./cases.ts";
import type { Core, Patch } from "./core.ts";

export interface Rule {
  readonly absolute: number;
  readonly relative: number;
}

export type Tolerances = { readonly [name: string]: Rule };

export function readTolerances(path = join(import.meta.dirname, "../../tolerances.toml")): Tolerances {
  const rules: Record<string, Record<string, number>> = {};
  let current: Record<string, number> = {};
  for (const line of readFileSync(path, "utf8").split("\n")) {
    const section = /^\[rules\.([a-z-]+)\]$/.exec(line);
    const setting = /^(absolute|relative) = (\S+)$/.exec(line);
    if (section) current = rules[section[1]!] = {};
    else if (setting) current[setting[1]!] = Number(setting[2]);
  }
  return rules as unknown as Tolerances;
}

const show = (value: unknown) => (value === undefined ? "nothing" : JSON.stringify(value).slice(0, 200));
const differs = (path: string, expected: unknown, actual: unknown) => `${path || "/"}: expected ${show(expected)}, got ${show(actual)}`;

function closeNumbers(expected: number, actual: number, rule: Rule): boolean {
  if (expected === actual) return true;
  if (Number.isInteger(expected) && Number.isInteger(actual)) return false;
  const gap = Math.abs(expected - actual);
  return gap <= rule.absolute || gap <= rule.relative * Math.max(Math.abs(expected), Math.abs(actual));
}

export function difference(expected: any, actual: any, rule: Rule, path = ""): string | undefined {
  if (typeof expected === "number" && typeof actual === "number") return closeNumbers(expected, actual, rule) ? undefined : differs(path, expected, actual);
  if (expected === null || actual === null || typeof expected !== "object" || typeof actual !== "object")
    return expected === actual ? undefined : differs(path, expected, actual);
  if (Array.isArray(expected) !== Array.isArray(actual)) return differs(path, expected, actual);
  if (Array.isArray(expected) && expected.length !== actual.length) return `${path}: expected ${expected.length} entries, got ${actual.length}`;
  for (const key of new Set([...Object.keys(expected), ...Object.keys(actual)])) {
    if (Object.hasOwn(expected, key) !== Object.hasOwn(actual, key)) return differs(`${path}/${key}`, expected[key], actual[key]);
    const found = difference(expected[key], actual[key], rule, `${path}/${key}`);
    if (found) return found;
  }
  return undefined;
}

const RESTING_VALUES = { blur: 0, shift: 0, shiftY: 0, zoom: 1 };
const RESTING_MOTION = { dx: 0, dy: 0, blur: 0, rotate: 0, reveal: 1, scale: 1, fade: 1 };

const withRestingValues = (frames: ReadonlyArray<any>) => {
  const filled = (visual: any) => ({ ...RESTING_VALUES, ...visual, motion: { ...RESTING_MOTION, ...visual.motion } });
  return frames.map(({ frame, visuals }) => ({ frame, visuals: visuals.map(filled) }));
};

/** An answer about visuals with every value that is left out at rest, see FORMAT.txt section 5. */
const withRest = (answer: any) => (answer.ok ? { ok: withRestingValues(answer.ok) } : answer);
const lookWithRest = (answer: any) => (answer.visualsAt ? { ...answer, visualsAt: withRestingValues(answer.visualsAt) } : answer);

interface SessionStepAnswer {
  readonly ok?: { readonly patch: Patch } & Record<string, unknown>;
  readonly refused?: { readonly kind: string };
}

const isMalformedOp = (step: SessionStepAnswer) => step.refused?.kind === "malformed-op";

function sessionDifference(core: Core, projects: Projects, task: Case, expected: any, actual: any, rule: Rule): string | undefined {
  if (expected.steps.length !== actual.steps?.length) return "/steps: a different number of steps";
  let expectedProject = projects.resolve(task.input.project);
  let actualProject = structuredClone(expectedProject);
  for (const [index, want] of (expected.steps as ReadonlyArray<SessionStepAnswer>).entries()) {
    const got = actual.steps[index] as SessionStepAnswer;
    const path = `/steps/${index}`;
    if (isMalformedOp(want) && got.refused) continue;
    if (!want.ok || !got.ok) {
      const found = difference(lookWithRest(want), lookWithRest(got), rule, path);
      if (found) return found;
      continue;
    }
    const { patch: wantPatch, ...wantState } = want.ok;
    const { patch: gotPatch, ...gotState } = got.ok;
    const wantProject = core.patches.applyPatch(structuredClone(expectedProject), structuredClone(wantPatch));
    const gotProject = core.patches.applyPatch(structuredClone(actualProject), structuredClone(gotPatch));
    const found = difference(wantState, gotState, rule, path) ?? difference(wantProject, gotProject, rule, `${path}/project`);
    if (found) return found;
    if (task.input.steps[index].dryRun) continue;
    expectedProject = wantProject;
    actualProject = gotProject;
  }
  return undefined;
}

export function answerDifference(core: Core, projects: Projects, tolerances: Tolerances, task: Case, expected: Answer, actual: Answer): string | undefined {
  const rule = tolerances[task.tolerance];
  if (!rule) return `No tolerance named ${task.tolerance}`;
  if ("crash" in actual) return `crash: ${actual.crash}`;
  if (task.fn === "timeline.visualsAt") return difference(withRest(expected), withRest(actual), rule);
  if (!isSession(task) || !("ok" in expected) || !("ok" in actual)) return difference(expected, actual, rule);
  return sessionDifference(core, projects, task, expected.ok, actual.ok, rule);
}
