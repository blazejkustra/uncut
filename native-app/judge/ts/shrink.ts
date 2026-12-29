import { spawnSync } from "node:child_process";
import { parseArgs } from "node:util";
import { answer } from "./answer/index.ts";
import { type Answer, type Case, isDefinition, Projects } from "./lib/cases.ts";
import { answerDifference, readTolerances } from "./lib/compare.ts";
import { asJson, loadCore, type Project } from "./lib/core.ts";
import { readLines } from "./lib/files.ts";

const USAGE = `node shrink.ts --id <case id> --with "<command>" [case files or folders] < cases.jsonl
Makes a failing case smaller while it still fails, and prints it as one line for cases/regressions/.
The command answers cases on standard input, for example "target/debug/judge answer".`;

const { values, positionals } = parseArgs({ allowPositionals: true, options: { id: { type: "string" }, with: { type: "string" } } });
if (!values.id || !values.with) {
  console.error(USAGE);
  process.exit(2);
}

const core = await loadCore();
const projects = new Projects(core);
const tolerances = readTolerances();

async function findCase(): Promise<Case> {
  for await (const line of readLines(positionals)) {
    if (isDefinition(line)) projects.define(line);
    else if (line.id === values.id)
      return "project" in line.input ? { ...line, input: { ...line.input, project: projects.resolve(line.input.project) } } : line;
  }
  throw new Error(`No case ${values.id}`);
}

function otherAnswer(task: Case): Answer {
  const { expect: _expect, ...question } = task;
  const run = spawnSync("/bin/sh", ["-c", values.with!], { input: `${JSON.stringify(question)}\n`, encoding: "utf8", timeout: 20_000, maxBuffer: 1 << 28 });
  const line = run.stdout.split("\n").find(Boolean);
  if (!line) return { crash: run.stderr.slice(0, 300) || `ended with ${run.status ?? run.signal}` };
  const { id: _id, ...answered } = JSON.parse(line) as Answer & { id?: string };
  return answered;
}

/** The case with a fresh expect when both sides still disagree about it. */
function failing(task: Case): Case | undefined {
  const { project } = task.input;
  if (project && task.fn !== "validate.project" && core.validation.validateProject(project, core.modules).length) return undefined;
  const expect = answer(core, projects, task);
  if ("crash" in expect) return undefined;
  const judged = { ...task, expect };
  return answerDifference(core, projects, tolerances, judged, expect, otherAnswer(judged)) ? judged : undefined;
}

type List = Array<unknown>;
type FindList = (task: Case) => List | undefined;

function withoutRun(task: Case, list: FindList, at: number, count: number): Case {
  const smaller = asJson(task);
  list(smaller)!.splice(at, count);
  return smaller;
}

function shortened(task: Case, list: FindList): Case {
  let best = task;
  for (let count = Math.ceil((list(task)?.length ?? 0) / 2); count >= 1; count = count === 1 ? 0 : Math.ceil(count / 2)) {
    for (let at = (list(best)?.length ?? 0) - count; at >= 0; at -= count) best = failing(withoutRun(best, list, at, count)) ?? best;
  }
  return best;
}

function withoutFields(task: Case, holders: (project: Project) => ReadonlyArray<object>): Case {
  let best = task;
  const count = holders(task.input.project).length;
  for (let index = 0; index < count; index++) {
    for (const field of Object.keys(holders(best.input.project)[index]!)) {
      const smaller = asJson(best);
      delete (holders(smaller.input.project)[index] as Record<string, unknown>)[field];
      best = failing(smaller) ?? best;
    }
  }
  return best;
}

function shrunkOnce(task: Case): Case {
  let best = task;
  for (const list of ["steps", "frames", "at", "ops"]) best = shortened(best, ({ input }) => input[list]);
  for (let index = 0; index < (best.input.steps?.length ?? 0); index++) best = shortened(best, ({ input }) => input.steps[index]?.ops);
  if (!best.input.project) return best;
  for (const list of ["tracks", "sequences", "media"]) best = shortened(best, ({ input }) => input.project[list]);
  for (let index = 0; index < best.input.project.tracks.length; index++) best = shortened(best, ({ input }) => input.project.tracks[index]?.items);
  best = withoutFields(best, (project) => [project]);
  best = withoutFields(best, (project) => project.tracks);
  return withoutFields(best, (project) => project.tracks.flatMap((track) => track.items));
}

let smallest = failing(await findCase());
if (!smallest) throw new Error("Both sides agree about this case: there is nothing to shrink");
let size = Infinity;
while (JSON.stringify(smallest).length < size) {
  size = JSON.stringify(smallest).length;
  smallest = shrunkOnce(smallest);
}
const { covers: _covers, ...result } = smallest;
console.log(JSON.stringify({ ...result, id: `${values.id}.small` }));
