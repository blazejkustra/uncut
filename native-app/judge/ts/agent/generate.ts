import { writeFileSync } from "node:fs";
import { parseArgs } from "node:util";
import { answerPermission, type Question } from "./permission.ts";
import { knownQuestions, permissionQuestions } from "./questions.ts";

const USAGE = `node agent/generate.ts --out <file>
Writes cases of the agent's permissions with the TypeScript app's answers.
  --known        the known commands and texts too, before the random ones
  --seed <n>     first seed (default 1)
  --seeds <n>    how many random cases (default 1000)`;

const { values } = parseArgs({
  options: {
    out: { type: "string" },
    known: { type: "boolean", default: false },
    seed: { type: "string", default: "1" },
    seeds: { type: "string", default: "1000" },
  },
});
if (!values.out) {
  console.error(USAGE);
  process.exit(2);
}

function answerOf(question: Question) {
  try {
    return { ok: answerPermission(question) };
  } catch (error) {
    return { crash: String((error as Error).message) };
  }
}

function* questions(): Generator<readonly [id: string, question: Question]> {
  let known = 0;
  if (values.known) for (const question of knownQuestions()) yield [`known.${known++}`, question];
  const first = Number(values.seed);
  for (let seed = first; seed < first + Number(values.seeds); seed++) for (const question of permissionQuestions(seed)) yield [`random.${seed}`, question];
}

const lines: Array<string> = [];
const disks = new Map<string, string>();
let count = 0;
let crashes = 0;

function nameOf(disk: unknown): string {
  const text = JSON.stringify(disk);
  const known = disks.get(text);
  if (known) return known;
  const name = `@disk-${disks.size + 1}`;
  disks.set(text, name);
  lines.push(JSON.stringify({ define: name, disk }));
  return name;
}

for (const [id, question] of questions()) {
  const input = "disk" in question ? { ...question, disk: nameOf(question.disk) } : question;
  const expect = answerOf(question);
  if ("crash" in expect) crashes++;
  count++;
  lines.push(JSON.stringify({ id: `agent.permission.${id}`, family: "agent.permission", input, expect }));
}
writeFileSync(values.out, `${lines.join("\n")}\n`);
console.log(`${count} cases, ${crashes} without an answer`);
