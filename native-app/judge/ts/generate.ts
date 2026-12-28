import { once } from "node:events";
import { createWriteStream, mkdirSync } from "node:fs";
import { dirname } from "node:path";
import { parseArgs } from "node:util";
import { firedRules } from "./answer/checks.ts";
import { answer } from "./answer/index.ts";
import { inNativeWords, isCheckedOtherwise, visualsAsMeant, withNativeActions } from "./gen/meant.ts";
import { GENERATORS } from "./gen/families.ts";
import { FEATURE_OF } from "./gen/features.ts";
import { exampleProjects } from "./gen/world.ts";
import { type Case, FAMILIES, type Family, isDefinition, type Line, Projects } from "./lib/cases.ts";
import { loadCore, REPOSITORY } from "./lib/core.ts";

const USAGE = `node generate.ts --family <${FAMILIES.join("|")}|all>
  --seed <n>           first seed (default 1)
  --seeds <n>          how many seeds (default 200)
  --steps <n>          edits in one editing session (default 50)
  --out <file>         default: standard output
  --core <repository>  the TypeScript repository to ask (default: this one)
  --native             expects what the native app does in another way on purpose (gen/meant.ts)`;

const { values } = parseArgs({
  options: {
    family: { type: "string" },
    seed: { type: "string", default: "1" },
    seeds: { type: "string", default: "200" },
    steps: { type: "string", default: "50" },
    out: { type: "string" },
    core: { type: "string", default: REPOSITORY },
    native: { type: "boolean", default: false },
  },
});

const families = values.family === "all" ? FAMILIES : FAMILIES.filter((f) => f === values.family);
if (!families.length) {
  console.error(USAGE);
  process.exit(2);
}

if (values.out) mkdirSync(dirname(values.out), { recursive: true });
const output = values.out ? createWriteStream(values.out) : process.stdout;
const loaded = await loadCore(values.core);
const core = values.native ? withNativeActions(loaded) : loaded;
const examples = exampleProjects(core);

async function write(line: Line) {
  if (!output.write(`${JSON.stringify(line)}\n`)) await once(output, "drain");
}

async function generate(family: Family, seed: number) {
  const projects = new Projects(core);
  const source = `generate --family ${family} --seed ${seed} --seeds 1 --steps ${values.steps}`;
  for (const draft of GENERATORS[family]({ core, examples, seed, steps: Number(values.steps), native: values.native })) {
    if (isDefinition(draft as Line)) {
      projects.define(draft as Extract<Line, { define: string }>);
      await write(draft as Line);
      continue;
    }
    const { id, ...question } = draft as Omit<Case, "feature">;
    const task: Case = { id, feature: FEATURE_OF[question.fn]!, ...question };
    if (values.native && task.fn === "timeline.visualsAt") {
      for (const meant of visualsAsMeant(core, projects.resolve(task.input.project), task)) await write({ ...task, ...meant, source });
      continue;
    }
    if (values.native && isCheckedOtherwise(task)) continue;
    const expect = answer(core, projects, task);
    if ("crash" in expect) throw new Error(`${task.id} has no answer: ${expect.crash}`);
    const covers = task.fn === "checks.run" && "ok" in expect ? { covers: firedRules(expect.ok as Parameters<typeof firedRules>[0]) } : {};
    await write({ ...task, ...covers, source, expect: values.native ? inNativeWords(expect) : expect });
  }
}

const first = Number(values.seed);
for (const family of families) for (let seed = first; seed < first + Number(values.seeds); seed++) await generate(family, seed);
if (values.out) {
  output.end();
  await once(output, "finish");
}
