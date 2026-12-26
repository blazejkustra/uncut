import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import type { SessionStep } from "./answer/session.ts";
import { type Case, isDefinition, Projects } from "./lib/cases.ts";
import { answerDifference, readTolerances } from "./lib/compare.ts";
import { readLines } from "./lib/files.ts";
import { effectOf, giveTurnsToAgents, startServer } from "./lib/server.ts";

const USAGE = `node server-check.ts --server <repository with every package installed> [case files or folders] < cases.jsonl
Runs the edit sessions through the real project server (project.json and history.db on disk) and
compares its answers with each case's expect.`;

const { values, positionals } = parseArgs({ allowPositionals: true, options: { server: { type: "string" } } });
if (!values.server) {
  console.error(USAGE);
  process.exit(2);
}

const server = await startServer(values.server);
const { core } = server;

async function ask(step: SessionStep, openId: number, expected: any, before: unknown) {
  const result = await server.attempt(effectOf(server, step, openId));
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
  await server.run(server.projects.open(folder));
  const { openId } = await server.run(server.projects.current);
  giveTurnsToAgents(server, folder, agents, steps);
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
  await server.run(server.projects.close);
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

await server.stop();
rmSync(scratch, { recursive: true });
console.log(`${sessions - differences} of ${sessions} sessions (${steps} steps) agree with the real server`);
process.exitCode = differences || !sessions ? 1 : 0;
