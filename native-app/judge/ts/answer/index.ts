import type { Core, ModuleManifest, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import type { Answer, Case } from "../lib/cases.ts";
import type { Projects } from "../lib/cases.ts";
import { pluginFindings, ruleTexts, runChecks, soundRoles, soundSheet, switchRule } from "./checks.ts";
import { responsesOf, stagesOf } from "./effects.ts";
import { audibleAt, duckCurves, flatten, layoutOf, outputGains, visualsAt, withMoves } from "./frames.ts";
import { INTERCHANGE_ANSWERERS } from "./interchange.ts";
import { KEYMAP_ANSWERERS } from "./keymap.ts";
import { LIBRARY_ANSWERERS } from "./library.ts";
import { PLAN_ANSWERERS } from "./plans.ts";
import { SPOKEN_ANSWERERS } from "./spoken.ts";
import { EditingSession, Refused, type SessionStep } from "./session.ts";

type LookStep = { readonly do: "look"; readonly frames: ReadonlyArray<number>; readonly native?: true };
export type Step = SessionStep | LookStep;

export function look(core: Core, project: Project, frames: ReadonlyArray<number>) {
  return { layout: layoutOf(core, project), visualsAt: visualsAt(core, project, frames), audibleAt: audibleAt(core, project, frames) };
}

/** What shows, as the native app means it, and nothing of what sounds. */
const nativeLook = (core: Core, project: Project, frames: ReadonlyArray<number>) => ({
  layout: layoutOf(core, project),
  visualsAt: withMoves(core, core.nesting.flattenSequences(project), frames),
});

export function answerStep(core: Core, session: EditingSession, step: Step): unknown {
  const { project: before } = session.snapshot;
  if (step.do === "look") return asJson((step.native ? nativeLook : look)(core, before, step.frames));
  try {
    const { project, ...state } = session.run(step);
    return { ok: { ...state, patch: core.patches.diff(before, project) } };
  } catch (error) {
    if (!(error instanceof Refused)) throw error;
    return { refused: error.refusal };
  }
}

function editSession(core: Core, project: Project, input: any, options: { linksFollow: boolean }) {
  const session = new EditingSession(core, project, input.agents, options);
  return { steps: (input.steps as ReadonlyArray<Step>).map((step) => answerStep(core, session, step)) };
}

function modulesOf(core: Core, input: { extraModules?: ReadonlyArray<ModuleManifest>; withoutModules?: ReadonlyArray<string> }) {
  const modules = new Map(core.modules);
  for (const id of input.withoutModules ?? []) modules.delete(id);
  for (const manifest of input.extraModules ?? []) modules.set(manifest.id, manifest);
  return modules;
}

type Answerer = (core: Core, input: any, project: any) => unknown;

const ANSWERERS: Readonly<Record<string, Answerer>> = {
  "edit.session": (core, input, project) => editSession(core, project, input, { linksFollow: true }),
  "apply.session": (core, input, project) => editSession(core, project, input, { linksFollow: false }),
  "validate.project": (core, input, project) => core.validation.validateProject(project, modulesOf(core, input)),
  "validate.ops": (core, input) => core.validation.validateOps(input.ops),
  "validate.module": (core, input) => core.validation.validateModule(input.manifest),
  "timeline.layout": (core, _input, project) => layoutOf(core, project),
  "timeline.flatten": (core, _input, project) => flatten(core, project),
  "timeline.visualsAt": (core, input, project) => visualsAt(core, project, input.frames),
  "audio.audibleAt": (core, input, project) => audibleAt(core, project, input.frames, input.envelopes),
  "audio.outputGains": (core, input, project) => outputGains(core, project, input.at),
  "audio.duckCurves": (core, input, project) => duckCurves(core, project, input.envelopes, input.frames),
  "audio.stages": (core, input, project) => stagesOf(core, project, input.envelopes),
  "audio.responseDb": (core, input, project) => responsesOf(core, project, input.hz, input.levels),
  "audio.mixNote": (core, _input, project) => core.audio.mixNote(project) ?? null,
  "checks.run": (core, input, project) => runChecks(core, project, input),
  "checks.soundSheet": (core, input, project) => soundSheet(core, project, input),
  "checks.soundRoles": (core, input, project) => soundRoles(core, project, input),
  "checks.rules": (core, input) => ruleTexts(core, input),
  "checks.switch": (core, input, project) => switchRule(core, project, input),
  "checks.pluginFindings": (core, input) => pluginFindings(core, input),
  ...PLAN_ANSWERERS,
  ...SPOKEN_ANSWERERS,
  ...LIBRARY_ANSWERERS,
  ...KEYMAP_ANSWERERS,
  ...INTERCHANGE_ANSWERERS,
};

export const FUNCTIONS = Object.keys(ANSWERERS);

export function answer(core: Core, projects: Projects, { fn, input }: Pick<Case, "fn" | "input">): Answer {
  const answerer = ANSWERERS[fn];
  if (!answerer) return { crash: `No such function: ${fn}` };
  try {
    const project = "project" in input ? projects.resolve(input.project) : undefined;
    return asJson({ ok: answerer(core, input, project) });
  } catch (error) {
    return { crash: String((error as Error)?.message ?? error) };
  }
}
