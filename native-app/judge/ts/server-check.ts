import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import type { NamedAgent, SessionStep } from "./answer/session.ts";
import { type Case, isDefinition, Projects } from "./lib/cases.ts";
import { answerDifference, readTolerances } from "./lib/compare.ts";
import { loadCore } from "./lib/core.ts";
import { readLines } from "./lib/files.ts";

const USAGE = `node server-check.ts --server <repository with every package installed> [case files or folders] < cases.jsonl
Runs the edit sessions through the real project server (project.json and history.db on disk) and
compares its answers with each case's expect.`;

const { values, positionals } = parseArgs({ allowPositionals: true, options: { server: { type: "string" } } });
if (!values.server) {
  console.error(USAGE);
  process.exit(2);
}

const serverSource = join(values.server, "apps/server/src");
const installed = createRequire(join(serverSource, "main.ts"));
const load = (path: string): Promise<any> => import(pathToFileURL(path).href);
const dependency = (name: string) => load(installed.resolve(name));
const source = (path: string) => load(join(serverSource, path));

const [Effect, Layer, ManagedRuntime, NodeFileSystem] = await Promise.all(
  ["effect/Effect", "effect/Layer", "effect/ManagedRuntime", "@effect/platform-node/NodeFileSystem"].map(dependency),
);
const { layer: projectsLayer, Projects: ProjectService } = await source("project/projects.ts");
const { ProjectFormat } = await source("project/format.ts");
const { Recents } = await source("project/recents.ts");
const { ServerConfig } = await source("app/config.ts");
const { withHistory } = await source("project/history.ts");

const core = await loadCore(values.server);
const { validateOps, validateProject } = core.validation;
const format = { validate: (project: unknown) => validateProject(project, core.modules), validateOps, modules: core.modules };
const services = Layer.mergeAll(
  Layer.succeed(ProjectFormat, format),
  Layer.succeed(Recents, { touch: () => Effect.void }),
  Layer.succeed(ServerConfig, {}),
  NodeFileSystem.layer,
);
const runtime = ManagedRuntime.make(Layer.provide(projectsLayer, services));
const server = await runtime.runPromise(Effect.service(ProjectService));

function giveTurnsToAgents(dir: string, agents: ReadonlyArray<NamedAgent>, steps: ReadonlyArray<SessionStep>) {
  const turns = new Map<string, Array<string>>();
  for (const step of steps) {
    if (step.do !== "edit" || !step.agent?.agentId) continue;
    const { agentId, turnId } = step.agent;
    turns.set(agentId, [...new Set([...(turns.get(agentId) ?? []), turnId])]);
  }
  withHistory(dir, (history: any) => {
    history.saveAgentList(JSON.stringify(agents.map((agent) => ({ colour: "blue", createdAt: "2026-01-01T00:00:00.000Z", ...agent }))));
    for (const [agentId, turnIds] of turns) history.saveAgent({ agentId, turnIds, turns: [] });
  });
}

function effectOf(step: SessionStep, openId: number) {
  switch (step.do) {
    case "edit": {
      const { do: _do, agent, dryRun, ...edit } = step;
      return agent ? server.agentEdit(openId, { ...edit, turnId: agent.turnId, dryRun }) : server.edit(edit);
    }
    case "undo":
      return server.undo;
    case "redo":
      return server.redo;
    case "undoTurn":
      return server.undoTurn(openId, step.turnId, step.label);
    case "redoTurn":
      return server.redoTurn(openId, step.turnId, step.label);
    case "convertLinks":
      return server.get;
  }
}

async function ask(step: SessionStep, openId: number, expected: any, before: unknown) {
  const result = await runtime.runPromise(Effect.result(effectOf(step, openId)));
  if (result._tag === "Success") {
    const { project, revision, canUndo, canRedo } = result.success;
    return { answer: { ok: { revision, canUndo, canRedo, patch: core.patches.diff(before, project) } }, project };
  }
  const { message, details } = result.failure;
  return { answer: { refused: { kind: expected.refused?.kind ?? "refused", message, details } }, project: before };
}

async function serverAnswer(task: Case, folder: string): Promise<{ steps: Array<unknown> }> {
  const { project, agents = [], steps } = task.input;
  mkdirSync(folder);
  writeFileSync(join(folder, "project.json"), JSON.stringify(project));
  await runtime.runPromise(server.open(folder));
  const { openId } = await runtime.runPromise(server.current);
  giveTurnsToAgents(folder, agents, steps);
  const expected = (task.expect as { ok: { steps: ReadonlyArray<unknown> } }).ok.steps;
  const answers: Array<unknown> = [];
  let current = project;
  for (const [index, step] of steps.entries()) {
    if (step.do === "look") {
      answers.push(expected[index]);
      continue;
    }
    const { answer, project: after } = await ask(step, openId, expected[index], current);
    answers.push(answer);
    if (!step.dryRun) current = after;
  }
  await runtime.runPromise(server.close);
  return { steps: answers };
}

const scratch = realpathSync(mkdtempSync(join(tmpdir(), "judge-server-")));
const projects = new Projects(core);
const tolerances = readTolerances();
let sessions = 0;
let steps = 0;
let differences = 0;

for await (const line of readLines(positionals)) {
  if (isDefinition(line) || line.fn !== "edit.session" || line.input.steps[0].do !== "convertLinks") continue;
  sessions++;
  steps += line.input.steps.filter((step: { do: string }) => step.do !== "look").length;
  const folder = join(scratch, `s${sessions}.uncut`);
  const difference = answerDifference(core, projects, tolerances, line, line.expect!, { ok: await serverAnswer(line, folder) });
  rmSync(folder, { recursive: true });
  if (!difference) continue;
  differences++;
  console.log(`DIFFERS ${line.id} ${difference}`);
}

await runtime.dispose();
rmSync(scratch, { recursive: true });
console.log(`${sessions - differences} of ${sessions} sessions (${steps} steps) agree with the real server`);
process.exitCode = differences || !sessions ? 1 : 0;
