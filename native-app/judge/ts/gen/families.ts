import type { Core, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import type { Case, Family, Line } from "../lib/cases.ts";
import { Random } from "../lib/random.ts";
import { duckCurves, type Envelopes } from "../answer/frames.ts";
import { answerStep, type Step } from "../answer/index.ts";
import { type AgentTurn, EditingSession, type NamedAgent } from "../answer/session.ts";
import { checkDrafts } from "./checks.ts";
import { EditWriter } from "./edits.ts";
import { effectDrafts } from "./effects.ts";
import { sessionCovers } from "./features.ts";
import { tellingFrames } from "./frames.ts";
import { interchangeDrafts } from "./interchange.ts";
import { keymapDrafts } from "./keymap.ts";
import { libraryDrafts } from "./library.ts";
import { planDrafts, speedDrafts } from "./plans.ts";
import { carriesMore, framesOfSameCaptions, isSameEdit, projectOfSameEdits, withUncutCurves } from "./meant.ts";
import { sampleManifest, sampleOp, sampleProject, sampleProps } from "./schemas.ts";
import { captionDrafts, transcriptDrafts } from "./spoken.ts";
import { breakRules, breakShape } from "./spoil.ts";
import { randomProject } from "./world.ts";

export interface Generation {
  readonly core: Core;
  readonly examples: ReadonlyArray<Project>;
  readonly seed: number;
  readonly steps: number;
  /** Asks for nothing that the native app does in another way on purpose. */
  readonly native: boolean;
}

type Question = Omit<Case, "expect" | "source" | "feature">;
export type Draft = Exclude<Line, Case> | Question;

const FAMILY_SALT: Readonly<Record<Family, number>> = { edit: 0x1000193, apply: 0x5000917, validate: 0x2000321, timeline: 0x3000517, audio: 0x4000721, checks: 0x6000b29, plan: 0x7000d31, speed: 0x8000e4f, transcript: 0x9000f67, captions: 0xa001073, library: 0xb001191, keymap: 0xd0013ab, interchange: 0xc00129d };
const randomFor = (family: Family, seed: number) => new Random(Math.imul(seed, 0x9e3779b1) ^ FAMILY_SALT[family]);

const AGENTS: ReadonlyArray<NamedAgent> = [
  { id: "ag-main", name: "Editor" },
  { id: "ag-2", name: "Titles" },
  { id: "ag-3", name: "Sound" },
];

class SessionWriter {
  private readonly rng: Random;
  private readonly edits: EditWriter;
  private readonly session: EditingSession;
  private readonly turns: Array<string> = [];
  private turn: AgentTurn | undefined;

  constructor(rng: Random, session: EditingSession, prefix: string) {
    this.rng = rng;
    this.session = session;
    this.edits = new EditWriter(rng, prefix);
  }

  next(): Step {
    const { rng } = this;
    return rng.weighted<() => Step>([
      [82, () => this.edit()],
      [6, () => ({ do: "undo" })],
      [4, () => ({ do: "redo" })],
      [5, () => ({ do: "undoTurn", turnId: this.someTurn(), label: "Undid a turn" })],
      [3, () => ({ do: "redoTurn", turnId: this.someTurn(), label: "Redid a turn" })],
    ])();
  }

  /** An edit by someone who saw the newest project. */
  apply(): Step {
    const { rng } = this;
    const agent = rng.chance(0.4) ? this.agentTurn() : undefined;
    return {
      do: "edit",
      ops: this.edits.ops(this.session.snapshot.project),
      ...(agent ? { agent } : {}),
      ...(agent && rng.chance(0.08) ? { dryRun: true } : {}),
    };
  }

  private someTurn = () => (this.turns.length && this.rng.chance(0.95) ? this.rng.pick(this.turns.slice(-4)) : "no-turn");

  private edit(): Step {
    const { rng } = this;
    const { project, revision } = this.session.snapshot;
    const agent = rng.chance(0.4) ? this.agentTurn() : undefined;
    const baseRevision = this.baseRevision(revision, !!agent);
    return {
      do: "edit",
      ops: this.edits.ops(project),
      ...(baseRevision === undefined ? {} : { baseRevision }),
      ...(rng.chance(0.4) ? { summary: "Tighten the cut" } : {}),
      ...(agent ? { agent } : {}),
      ...(agent && rng.chance(0.08) ? { dryRun: true } : {}),
    };
  }

  private agentTurn(): AgentTurn {
    if (!this.turn || this.rng.chance(0.3)) {
      this.turn = { turnId: `turn-${this.turns.length + 1}`, agentId: this.rng.pick(AGENTS).id };
      this.turns.push(this.turn.turnId);
    }
    return this.turn;
  }

  private baseRevision(revision: number, agent: boolean): number | undefined {
    const { rng } = this;
    if (rng.chance(0.01)) return revision + 1;
    if (rng.chance(agent ? 0.2 : 0.06)) return Math.max(0, revision - rng.int(1, 4));
    return agent ? revision : undefined;
  }
}

function* sessionDrafts({ core, examples, seed, steps, native }: Generation, family: "edit" | "apply"): Generator<Draft> {
  const rng = randomFor(family, seed);
  const drawn = randomProject(core, rng, examples);
  const project = native ? projectOfSameEdits(drawn) : drawn;
  const linksFollow = family === "edit";
  const session = new EditingSession(core, structuredClone(project), AGENTS, { linksFollow });
  const writer = new SessionWriter(rng, session, family === "edit" ? `s${seed}` : `a${seed}`);
  const script: Array<Step> = linksFollow ? [{ do: "convertLinks" }] : [];
  const answers = script.map((step) => answerStep(core, session, step));
  for (let index = 0; index < steps; index++) {
    const step = asJson(linksFollow ? writer.next() : writer.apply());
    const current = session.snapshot.project;
    if (native && (!isSameEdit(current, step) || carriesMore(core, project, current, step, linksFollow))) continue;
    script.push(step);
    answers.push(answerStep(core, session, step));
    if (index % 6 !== 5) continue;
    const now = session.snapshot.project;
    const frames = tellingFrames(core, now, rng, 2);
    script.push(native ? { do: "look", frames: framesOfSameCaptions(core, now, frames), native } : { do: "look", frames });
    answers.push(undefined);
  }
  yield {
    id: `${family}.session.${seed}`,
    fn: `${family}.session`,
    input: { project, agents: AGENTS, steps: script },
    tolerance: "float-sum",
    covers: sessionCovers(script, answers),
  };
}

const MUTANTS = 14;
const SAMPLES = 3;

function* validateDrafts({ core, examples, seed }: Generation): Generator<Draft> {
  const rng = randomFor("validate", seed);
  const project = randomProject(core, rng, examples);
  const define = `@validate-${seed}`;
  const shared = { tolerance: "exact" };
  yield { define, project };
  yield { ...shared, id: `validate.project.${seed}.0`, fn: "validate.project", input: { project: define } };
  for (let index = 1; index <= MUTANTS; index++) {
    const mutant = structuredClone(project);
    if (rng.chance(0.3)) breakShape(mutant, rng);
    else breakRules(mutant, rng);
    const patch = core.patches.diff(project, asJson(mutant));
    if (patch.length) yield { ...shared, id: `validate.project.${seed}.${index}`, fn: "validate.project", input: { project: { base: define, patch } } };
  }
  const writer = new EditWriter(rng, `v${seed}`);
  for (let index = 0; index < 4; index++) {
    const ops: Array<unknown> = writer.ops(project);
    if (index) breakShape(ops, rng);
    yield { ...shared, id: `validate.ops.${seed}.${index}`, fn: "validate.ops", input: { ops: asJson(ops) } };
  }
  const manifest = structuredClone(rng.pick([...core.modules.values()]));
  breakShape(manifest, rng);
  yield { ...shared, id: `validate.module.${seed}`, fn: "validate.module", input: { manifest: asJson(manifest) } };
  const dressed = structuredClone(project) as any;
  for (const item of dressed.tracks.flatMap((track: any) => track.items)) if (item.type === "component") item.props = sampleProps(rng);
  const props = core.patches.diff(project, asJson(dressed));
  yield { ...shared, id: `validate.project.${seed}.props`, fn: "validate.project", input: { project: { base: define, patch: props } } };
  for (let index = 0; index < SAMPLES; index++) {
    const id = `${seed}.sample-${index}`;
    yield { ...shared, id: `validate.project.${id}`, fn: "validate.project", input: { project: asJson(sampleProject(rng)) as unknown as Project } };
    yield { ...shared, id: `validate.ops.${id}`, fn: "validate.ops", input: { ops: [asJson(sampleOp(rng))] } };
    yield { ...shared, id: `validate.module.${id}`, fn: "validate.module", input: { manifest: asJson(sampleManifest(rng)) } };
  }
}

const FRAMES = 12;

function* timelineDrafts({ core, examples, seed, native }: Generation): Generator<Draft> {
  const rng = randomFor("timeline", seed);
  const project = randomProject(core, rng, examples);
  const define = `@timeline-${seed}`;
  yield { define, project };
  yield { id: `timeline.layout.${seed}`, fn: "timeline.layout", input: { project: define }, tolerance: "exact" };
  const flattened = native ? withUncutCurves(core, project) : define;
  if (project.sequences) yield { id: `timeline.flatten.${seed}`, fn: "timeline.flatten", input: { project: flattened }, tolerance: "float-sum" };
  const frames = tellingFrames(core, project, rng, FRAMES);
  yield { id: `timeline.visualsAt.${seed}`, fn: "timeline.visualsAt", input: { project: define, frames }, tolerance: "float" };
}

function randomEnvelopes(project: Project, rng: Random): Envelopes {
  const heard = project.media.filter((m) => m.kind === "audio" || m.probe?.hasAudio).filter(() => rng.chance(0.9));
  return Object.fromEntries(
    heard.map((m) => [m.id, rng.chance(0.06) ? null : { rate: rng.pick([100, 100, 50]), runs: rng.chance(0.04) ? [] : speechRuns(rng) }]),
  );
}

function speechRuns(rng: Random): Array<[number, number]> {
  const quiet = rng.pick([-75, -62.5, -48]);
  return Array.from({ length: rng.int(4, 40) }, (_, index) =>
    index % 2 ? [rng.pick([2, 4, 5, 6, 30, 80, 200]), rng.decimal(-40, -8)] : [rng.pick([3, 10, 29, 30, 31, 60, 90, 250]), quiet],
  );
}

function duckFrames(core: Core, project: Project, envelopes: Envelopes, rng: Random): Array<number> {
  const keys = Object.values(duckCurves(core, project, envelopes, []).curves).flatMap((curve) => curve.keys.map((k) => k.frame));
  return keys.length ? Array.from({ length: FRAMES }, () => rng.pick(keys) + rng.pick([0, 0, 0, -0.5, 1])) : [];
}

/** Effects draw their own numbers, so that the other cases stay as they are. */
const EFFECTS_SALT = 1_000_000;

function* audioDrafts({ core, examples, seed }: Generation): Generator<Draft> {
  const rng = randomFor("audio", seed);
  const project = randomProject(core, rng, examples);
  const define = `@audio-${seed}`;
  const frames = tellingFrames(core, project, rng, FRAMES);
  const envelopes = randomEnvelopes(project, rng);
  yield { define, project };
  yield {
    id: `audio.audibleAt.${seed}`,
    fn: "audio.audibleAt",
    input: { project: define, frames, ...(rng.chance(0.5) ? { envelopes } : {}) },
    tolerance: "float",
  };
  yield {
    id: `audio.duckCurves.${seed}`,
    fn: "audio.duckCurves",
    input: { project: define, envelopes, frames: [...frames, ...duckFrames(core, project, envelopes, rng)] },
    tolerance: "float",
  };
  yield { id: `audio.mixNote.${seed}`, fn: "audio.mixNote", input: { project: define }, tolerance: "exact" };
  yield* effectDrafts(core, project, define, envelopes, seed, randomFor("audio", seed + EFFECTS_SALT));
  const items = core.nesting.flattenSequences(project).tracks.flatMap((t) => t.items);
  if (!items.length) return;
  const at = Array.from({ length: FRAMES }, () => {
    const item = rng.pick(items);
    return {
      item: item.id,
      local: rng.pick([0, item.duration, rng.int(-10, item.duration + 10), rng.int(0, item.duration) + 0.5]),
      ...(rng.chance(0.3) ? { duckDb: rng.decimal(-20, 0) } : {}),
    };
  });
  yield { id: `audio.outputGains.${seed}`, fn: "audio.outputGains", input: { project: define, at }, tolerance: "float" };
}

export const GENERATORS: Readonly<Record<Family, (generation: Generation) => Generator<Draft>>> = {
  edit: (generation) => sessionDrafts(generation, "edit"),
  apply: (generation) => sessionDrafts(generation, "apply"),
  validate: validateDrafts,
  timeline: timelineDrafts,
  audio: audioDrafts,
  checks: (generation) => checkDrafts(generation, randomFor("checks", generation.seed)),
  plan: (generation) => planDrafts(generation, randomFor("plan", generation.seed)),
  speed: (generation) => speedDrafts(generation, randomFor("speed", generation.seed)),
  transcript: (generation) => transcriptDrafts(generation, randomFor("transcript", generation.seed)),
  captions: (generation) => captionDrafts(generation, randomFor("captions", generation.seed)),
  library: (generation) => libraryDrafts(generation, randomFor("library", generation.seed)),
  keymap: (generation) => keymapDrafts(generation, randomFor("keymap", generation.seed)),
  interchange: (generation) => interchangeDrafts(generation, randomFor("interchange", generation.seed)),
};
