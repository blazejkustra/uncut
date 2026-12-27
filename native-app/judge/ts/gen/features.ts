import type { SessionStep } from "../answer/session.ts";
import type { Step } from "../answer/index.ts";
import { FEATURE_OF_INTERCHANGE } from "./interchange.ts";
import { FEATURE_OF_KEYMAP } from "./keymap.ts";
import { FEATURE_OF_LIBRARY } from "./library.ts";
import { FEATURE_OF_PLAN } from "./planFeatures.ts";
import { FEATURE_OF_SPOKEN } from "./spokenFeatures.ts";

/** The row of FEATURES.tsv each function's cases belong to. */
export const FEATURE_OF: Readonly<Record<string, string>> = {
  "edit.session": "engine.atomic",
  "apply.session": "engine.atomic",
  "validate.project": "project.validate",
  "validate.ops": "project.validate",
  "validate.module": "project.validate",
  "timeline.layout": "engine.layout",
  "timeline.flatten": "engine.nesting",
  "timeline.visualsAt": "engine.visuals",
  "audio.audibleAt": "audio.preview-mix",
  "audio.outputGains": "audio.pan",
  "audio.duckCurves": "audio.duck",
  "audio.mixNote": "audio.mixer",
  "audio.stages": "audio.fx-ui",
  "audio.responseDb": "mod.audio.eq",
  "checks.run": "checks.run",
  "checks.soundSheet": "check.sound",
  "checks.soundRoles": "check.sound",
  "checks.rules": "checks.run",
  "checks.switch": "checks.run",
  "checks.pluginFindings": "checks.run",
  ...FEATURE_OF_PLAN,
  ...FEATURE_OF_SPOKEN,
  ...FEATURE_OF_LIBRARY,
  ...FEATURE_OF_KEYMAP,
  ...FEATURE_OF_INTERCHANGE,
};

const FEATURE_OF_STEP: Partial<Record<SessionStep["do"], string>> = {
  undo: "rpc.project.undo",
  redo: "rpc.project.redo",
  undoTurn: "engine.undo-turn",
  redoTurn: "engine.undo-turn",
  convertLinks: "engine.links",
};
const FEATURE_OF_CODE: Readonly<Record<string, string>> = {
  conflict: "engine.conflict",
  locked: "engine.locks",
  "locked-section": "engine.sections",
  linked: "engine.links",
};

interface StepAnswer {
  readonly ok?: unknown;
  readonly refused?: { readonly details: ReadonlyArray<{ readonly code?: string }> };
}

function featuresOf(step: Step, answer: StepAnswer | undefined): Array<string | undefined> {
  const { ok, refused } = answer ?? {};
  if (refused) return refused.details.map((d) => FEATURE_OF_CODE[d.code ?? ""]);
  if (!ok || step.do === "look") return [];
  return step.do === "edit" ? step.ops.map((op) => `op.${(op as { op: string }).op}`) : [FEATURE_OF_STEP[step.do]];
}

/** The rows a session touches: the ops it applied, the steps that worked and the refusals it met. */
export function sessionCovers(steps: ReadonlyArray<Step>, answers: ReadonlyArray<unknown>): Array<string> {
  const rows = steps.flatMap((step, index) => featuresOf(step, answers[index] as StepAnswer | undefined));
  return [...new Set(rows.filter((row) => row !== undefined))].sort();
}
