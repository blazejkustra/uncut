import { parseArgs } from "node:util";
import { answer } from "./answer/index.ts";
import { type Case, isDefinition, Projects } from "./lib/cases.ts";
import { answerDifference, readTolerances } from "./lib/compare.ts";
import { loadCore, REPOSITORY } from "./lib/core.ts";
import { readLines } from "./lib/files.ts";

const USAGE = `node answer.ts [case files or folders] < cases.jsonl
  --core <repository>  the TypeScript repository to ask (default: this one)
  --check              compare with each case's expect instead of printing the answers
  --only <id>          answer one case
  --stop-after <n>     with --check, stop after n differences`;

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    core: { type: "string", default: REPOSITORY },
    check: { type: "boolean", default: false },
    only: { type: "string" },
    "stop-after": { type: "string", default: "20" },
    help: { type: "boolean", default: false },
  },
});

if (values.help) {
  console.log(USAGE);
  process.exit(0);
}

const core = await loadCore(values.core);
const judge = values.core === REPOSITORY ? core : await loadCore(REPOSITORY);
const projects = new Projects(judge);
const tolerances = readTolerances();
const differences: Array<{ id: string; difference: string }> = [];
let checked = 0;

function check(task: Case) {
  checked++;
  const difference = task.expect
    ? answerDifference(judge, projects, tolerances, task, task.expect, answer(core, projects, task))
    : "the case has no expected answer";
  if (difference) differences.push({ id: task.id, difference });
}

for await (const line of readLines(positionals)) {
  if (isDefinition(line)) projects.define(line);
  else if (values.only && line.id !== values.only) continue;
  else if (values.check) check(line);
  else process.stdout.write(`${JSON.stringify({ id: line.id, ...answer(core, projects, line) })}\n`);
  if (differences.length >= Number(values["stop-after"])) break;
}

if (values.check) {
  for (const { id, difference } of differences) console.log(`DIFFERS ${id} ${difference}`);
  console.log(`${checked - differences.length} of ${checked} cases agree`);
  process.exitCode = differences.length || !checked ? 1 : 0;
}
