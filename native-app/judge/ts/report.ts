import { type Case, isDefinition } from "./lib/cases.ts";
import { readLines } from "./lib/files.ts";

type Counts = Map<string, number>;

const cases: Counts = new Map();
const accepted: Counts = new Map();
const refused: Counts = new Map();
const codes: Counts = new Map();
const refusals: Counts = new Map();

const count = (counts: Counts, key: string) => counts.set(key, (counts.get(key) ?? 0) + 1);

function countSteps({ input, expect }: Case) {
  const { steps } = (expect as { ok: { steps: ReadonlyArray<any> } }).ok;
  steps.forEach((result, index) => {
    const step = input.steps[index];
    if (step.do === "look") return;
    const names: Array<string> = step.do === "edit" ? (Array.isArray(step.ops) ? step.ops.map((op: any) => String(op?.op)) : ["?"]) : [step.do];
    for (const name of names) count(result.ok ? accepted : refused, name);
    if (!result.refused) return;
    count(refusals, result.refused.kind);
    for (const { code } of result.refused.details) count(codes, `edit ${code}`);
  });
}

function countProblems({ fn, expect }: Case) {
  const problems = (expect as { ok: ReadonlyArray<{ code: string }> }).ok;
  if (!problems.length) count(codes, `${fn} valid`);
  for (const code of new Set(problems.map((p) => p.code))) count(codes, `${fn} ${code}`);
}

for await (const line of readLines(process.argv.slice(2))) {
  if (isDefinition(line)) continue;
  count(cases, line.fn);
  if (line.fn === "edit.session") countSteps(line);
  else if (line.fn.startsWith("validate.")) countProblems(line);
}

function print(title: string, counts: Counts) {
  if (!counts.size) return;
  console.log(`\n${title}`);
  for (const [key, value] of [...counts].sort(([a], [b]) => (a < b ? -1 : 1))) console.log(`${String(value).padStart(8)}  ${key}`);
}

print("Cases", cases);
print("Edits accepted, by op", accepted);
print("Edits refused, by op", refused);
print("Refusals", refusals);
print("Problem codes", codes);
