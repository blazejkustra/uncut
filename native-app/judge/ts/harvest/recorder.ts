import { appendFileSync } from "node:fs";
import { isDeepStrictEqual } from "node:util";
import type { ModuleManifest, Session } from "../lib/core.ts";
import type { SessionStep } from "../answer/session.ts";
import type { Envelopes } from "../answer/frames.ts";
import { asJson } from "../lib/core.ts";
import { runsOf } from "../lib/runs.ts";

export const RECORDED = [
  "applyEdit",
  "undoTurn",
  "redoTurn",
  "withLinks",
  "validateProject",
  "validateOps",
  "validateModule",
  "layout",
  "flattenSequences",
  "visualsAt",
  "audibleAt",
  "outputGains",
  "duckCurves",
  "mixNote",
  "projectChecks",
  "pluginCheckRules",
  "soundSheet",
  "soundRoles",
  "planDisableCheck",
  "writeFcpxml",
  "writeEdl",
  "readFcpxml",
];

export interface Harvested {
  readonly fn: string;
  readonly input: Record<string, unknown>;
  readonly source: string;
}

interface Node {
  readonly project: unknown;
  readonly source: string;
  readonly steps: ReadonlyArray<SessionStep>;
  readonly refused: Array<SessionStep>;
  readonly firstRevision: number;
  continued: boolean;
}

type Call = (...args: ReadonlyArray<any>) => any;

const nodes = new WeakMap<object, Node>();
const everyNode: Array<Node> = [];
const questions: Array<Harvested> = [];
let depth = 0;

const plain = (value: unknown) => {
  const json = asJson(value);
  return isDeepStrictEqual(json, value) ? json : undefined;
};

function callSite(): string {
  const line = new Error().stack?.split("\n").find((l) => /\/test\/.*\.ts:\d+/.test(l));
  const [, file, at] = /\/(test\/[^:]+\.ts):(\d+)/.exec(line ?? "") ?? [];
  return file ? `${file}:${at}` : "";
}

function ask(fn: string, input: Record<string, unknown>) {
  const json = plain(input) as Record<string, unknown> | undefined;
  const source = callSite();
  if (json && source) questions.push({ fn, input: json, source });
}

function nodeOf(session: Session): Node | undefined {
  const known = nodes.get(session);
  if (known) return known;
  const project = plain(session.project);
  const source = callSite();
  if (!project || !source || session.log.length) return undefined;
  const node: Node = { project, source, steps: [], refused: [], firstRevision: session.revision, continued: false };
  nodes.set(session, node);
  everyNode.push(node);
  return node;
}

function follow(session: Session, step: SessionStep, result: Session | undefined) {
  const node = nodeOf(session);
  if (!node || !plain(step)) return;
  if (!result) {
    node.refused.push(asJson(step));
    return;
  }
  const steps = [...node.steps, ...node.refused, asJson(step)];
  const next: Node = { ...node, steps, refused: [], continued: false };
  node.refused.length = 0;
  node.continued = true;
  nodes.set(result, next);
  everyNode.push(next);
}

const editStep = (session: Session, { actor, agentId, ops, baseRevision, turnId, summary }: any): SessionStep => ({
  do: "edit",
  ops,
  ...(baseRevision === undefined ? {} : { baseRevision: baseRevision - (nodes.get(session)?.firstRevision ?? session.revision) }),
  ...(summary === undefined ? {} : { summary }),
  ...(actor === "agent" ? { agent: { turnId: turnId ?? "a-turn", ...(agentId ? { agentId } : {}) } } : {}),
});

function modulesInput(modules: ReadonlyMap<string, ModuleManifest>) {
  return { modules: [...modules.values()] };
}

function envelopesInput(envelopes: ReadonlyMap<string, { rate: number; db: ArrayLike<number> } | null>): Envelopes {
  return Object.fromEntries([...envelopes].map(([id, envelope]) => [id, envelope && { rate: envelope.rate, runs: runsOf(Array.from(envelope.db)) }]));
}

/** The data a check rule was made from, for those a plugin declares. */
const pluginRules = new WeakMap<object, unknown>();

const soundInput = ({ speechMedia, sound }: any = {}) => ({
  ...(speechMedia ? { speechMedia: [...speechMedia] } : {}),
  ...(sound ? { sound } : {}),
});

function askChecks(project: unknown, options: any = {}) {
  const rules: ReadonlyArray<object> = options.rules ?? [];
  if (!rules.every((rule) => pluginRules.has(rule))) return;
  const plugins = rules.map((rule) => pluginRules.get(rule));
  ask("checks.run", {
    project,
    set: "editor",
    ...soundInput(options),
    ...(options.disabled ? { without: options.disabled } : {}),
    ...(plugins.length ? { plugins } : {}),
  });
}

const RECORDERS: Readonly<Record<string, (args: ReadonlyArray<any>, result: any) => void>> = {
  applyEdit: ([session, edit], result) => follow(session, editStep(session, edit), result),
  undoTurn: ([, session, turnId], result) => follow(session, { do: "undoTurn", turnId, label: "Undid a turn" }, result),
  redoTurn: ([session, entries], result) => follow(session, { do: "redoTurn", turnId: entries[0]?.turnId ?? "", label: "Redid a turn" }, result),
  withLinks: ([project, ops]) => ask("edit.session", { project, steps: [{ do: "edit", ops }] }),
  validateProject: ([project, modules]) => ask("validate.project", { project, ...modulesInput(modules) }),
  validateOps: ([ops]) => ask("validate.ops", { ops }),
  validateModule: ([manifest]) => ask("validate.module", { manifest }),
  layout: ([project]) => ask("timeline.layout", { project }),
  flattenSequences: ([project]) => ask("timeline.flatten", { project }),
  visualsAt: ([project, , frame]) => ask("timeline.visualsAt", { project, frames: [frame] }),
  audibleAt: ([project, , frame]) => ask("audio.audibleAt", { project, frames: [frame] }),
  outputGains: ([project, track, index, local, duckDb]) =>
    ask("audio.outputGains", { project, at: [{ item: track.items[index].id, local, ...(duckDb === undefined ? {} : { duckDb }) }] }),
  duckCurves: ([project, envelopes]) => ask("audio.duckCurves", { project, envelopes: envelopesInput(envelopes) }),
  mixNote: ([project]) => ask("audio.mixNote", { project }),
  projectChecks: ([project, options]) => askChecks(project, options),
  pluginCheckRules: ([declared], made: ReadonlyArray<{ readonly id: string }>) => {
    for (const rule of made) pluginRules.set(rule, declared.find((d: { readonly id: string }) => d.id === rule.id));
  },
  soundSheet: ([project, options]) => ask("checks.soundSheet", { project, ...soundInput(options) }),
  soundRoles: ([project, options]) => ask("checks.soundRoles", { project, ...soundInput(options) }),
  planDisableCheck: ([project, id, off]) => ask("checks.switch", { project, id, on: off === false }),
  writeFcpxml: ([project]) => ask("interchange.write", { project, format: "fcpxml" }),
  writeEdl: ([project]) => ask("interchange.write", { project, format: "edl" }),
  readFcpxml: ([text]) => ask("interchange.read", { text }),
};

function record(name: string, args: ReadonlyArray<any>, result: unknown) {
  try {
    RECORDERS[name]!(args, result);
  } catch {
    return;
  }
}

export function recorded(name: string, real: Call | undefined): Call | undefined {
  if (typeof real !== "function") return undefined;
  return (...args) => {
    if (depth) return real(...args);
    depth++;
    try {
      const result = real(...args);
      record(name, args, result);
      return result;
    } catch (error) {
      record(name, args, undefined);
      throw error;
    } finally {
      depth--;
    }
  };
}

process.on("exit", () => {
  const target = process.env.JUDGE_HARVEST;
  if (!target) return;
  const sessions = everyNode
    .filter((n) => !n.continued || n.refused.length)
    .map((n): Harvested => ({ fn: "edit.session", input: { project: n.project, steps: [...n.steps, ...n.refused] }, source: n.source }))
    .filter((n) => (n.input.steps as ReadonlyArray<unknown>).length);
  const lines = [...sessions, ...questions].map((line) => `${JSON.stringify(line)}\n`);
  if (lines.length) appendFileSync(target, lines.join(""));
});
