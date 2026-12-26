import { readFileSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { type ShaderParam, shaderDefProblems, shaderValueProblems } from "../../../packages/core/src/visual/shaders.ts";
import { asJson, loadCore, REPOSITORY } from "./lib/core.ts";
import { Random } from "./lib/random.ts";

const USAGE = `node model.ts [--count <n>] [--seed <n>] > crates/uncut-model/tests/node.jsonl
What the TypeScript core answers where no case of the judge asks: {"fn", "input", "expect"} per line.
cargo test -p uncut-model checks the committed file, or the one named in UNCUT_NODE_ANSWERS.`;

const { values } = parseArgs({
  options: { count: { type: "string", default: "80" }, seed: { type: "string", default: "1" }, help: { type: "boolean", default: false } },
});
if (values.help) {
  console.log(USAGE);
  process.exit(0);
}

const rng = new Random(Number(values.seed));
const COUNT = Number(values.count);
const core = await loadCore();

const EXAMPLES = ["close-the-loop", "drone-montage", "drone-weekend"];
const LOOKS = [...core.modules.values()].filter((m) => m.kind === "text-style").map((m) => m.id);
const MODULE_IDS = [...core.modules.keys(), "move.none", "text.none", ""];
const MOVE_PARAMS = [{}, { scale: 0.5 }, { scale: 99, ease: "sideways" }, { style: "none", more: 1 }, { from: [] }, 4, null, "x", []];

const ODD_VALUES = [0, 1, -1, 0.5, 4, 1e21, true, false, "", " ", "#ff8800", "#FF88zz", "text", null, [], {}];
const KEYS = ["amount", "tint", "isOn", "a", "Big", "a b", "9", "x".repeat(32), "", 7, null];
const LABELS = ["Amount", " ", "", "é".repeat(40), "😀".repeat(21), 4];

const LOOP_HEADS = [
  "for (var i = 0; i < 8; i++)",
  "for (var i = 0; i < 8; i++)",
  "for(var j: i32 = -2i; j <= 62i; j += 1i)",
  "for (var i = 0; i < 65; i++)",
  "for (var i = 0; j < 8; i++)",
  "for (var i = 0; i < 8; i += 2)",
  "for (let i = 0; i < 8; i++)",
  "for      (var i = 0; i < 3; i++)",
  "for\n(var k = 0u; k <= 64u; k++)",
];
const STATEMENTS = [
  "c += frame(uv);",
  "i = 3;",
  "i++;",
  "let x = i == 3;",
  "j -= 1;",
  "c = frame(uv + vec2f(f32(i)) / size);",
  "loop { break; }",
  "while (true) {}",
  "let frame = 1;",
  "var frame: f32;",
  "Uncut_time = 1.0;",
  "let myuncut = 1.0;",
  "let p2: ptr<function, f32> = &q;",
  "let e = enable;",
  "atomicAdd(a);",
  "textureStore(a, b);",
  "// é",
];
const TOP_LEVEL = [
  "@group(0) var<uniform> q: f32;",
  "var<storage> q: f32;",
  "override k = 1.0;",
  "requires x;",
  "fn frame() {}",
  "const reloop = 1;",
  "var<private> n: f32;",
];
const SIGNATURES = [
  "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f",
  "fn effect(uv: vec2f, t: f32, size: vec2f, p: Params) -> vec4f",
  "fn effect(uv: vec2<f32>, t: f32, size: vec2<f32>, p: Params,) -> vec4<f32>",
  "fn\u00a0effect (uv : vec2f, t : f32, size : vec2f ,)->vec4f",
  "fn effect(uv: vec2f, size: vec2f) -> vec4f",
];

const mostly = <T>(value: T, others: ReadonlyArray<unknown>): T => (rng.chance(0.93) ? value : (rng.pick(others) as T));

function param(): Record<string, unknown> {
  const type = mostly(rng.pick(["number", "color", "bool"]), ["text", null]);
  const min = rng.decimal(-2, 1);
  const max = rng.decimal(0, 3);
  const fallbacks: Record<string, unknown> = { number: min, color: "#ff8800", bool: true };
  const made: Record<string, unknown> = {
    key: mostly(rng.pick(["amount", "tint", "isOn", "size2"]), KEYS),
    label: mostly("Amount", LABELS),
    type,
    default: mostly(fallbacks[type], ODD_VALUES),
  };
  if (type === "number")
    Object.assign(made, { min: mostly(min, ODD_VALUES), max: mostly(max, ODD_VALUES) }, rng.chance(0.4) ? { step: mostly(0.01, ODD_VALUES) } : {});
  return made;
}

const wgslType = (p: Record<string, unknown>) => (p.type === "color" ? rng.pick(["vec3f", "vec3<f32>"]) : "f32");

function paramsStruct(params: ReadonlyArray<Record<string, unknown>>): string {
  const fields = params.map((p) => `${p.key}: ${mostly(wgslType(p), ["i32", "vec4f"])}`);
  if (rng.chance(0.05)) fields.reverse();
  return `struct Params { ${fields.join(", ")}${rng.pick(["", ","])} }`;
}

function block(depth: number): string {
  const lines = Array.from({ length: rng.int(0, 3) }, () => {
    if (depth < 4 && rng.chance(0.35)) return `${rng.pick([...LOOP_HEADS, "if (t > 1.0)"])} ${block(depth + 1)}`;
    return rng.chance(0.75) ? STATEMENTS[0]! : rng.pick(STATEMENTS);
  });
  return `{ ${lines.join("\n")} ${rng.chance(0.98) ? "}" : ""}`;
}

function wgsl(params: ReadonlyArray<Record<string, unknown>>): string {
  const signature = mostly(SIGNATURES[params.length ? 1 : 0]!, SIGNATURES);
  const parts = [
    params.length || rng.chance(0.05) ? mostly(paramsStruct(params), ["", "struct Params { amount f32 }"]) : "",
    rng.chance(0.1) ? rng.pick(TOP_LEVEL) : "",
    `${signature} ${block(0)}`,
  ];
  if (rng.chance(0.02)) parts.push(rng.pick(["é", "😀", "x"]).repeat(rng.pick([8100, 16100, 16400])));
  return parts.filter(Boolean).join("\n");
}

const paramList = () => Array.from({ length: rng.chance(0.03) ? 17 : rng.int(0, 3) }, param);

function given(params: ReadonlyArray<Record<string, unknown>>): unknown {
  if (rng.chance(0.05)) return rng.pick(ODD_VALUES.filter((value) => value !== null && typeof value === "object"));
  const names = [...params.map((p) => String(p.key)), "other", "2"];
  return Object.fromEntries(rng.some(names, 0.6).map((name) => [name, rng.pick(ODD_VALUES)]));
}

function look(): unknown {
  const move = () => ({
    module: mostly(rng.pick(["move.fade", "move.zoom", "move.word-by-word"]), MODULE_IDS),
    ...(rng.chance(0.6) ? { params: rng.pick(MOVE_PARAMS) } : {}),
  });
  const animation = Object.fromEntries(rng.some(["in", "out", "loop"], 0.6).map((slot) => [slot, rng.chance(0.95) ? move() : {}]));
  const others = Array.from({ length: rng.int(0, 2) }, () => (rng.chance(0.9) ? { look: rng.pick([...LOOKS, ...MODULE_IDS]) } : {}));
  return { ...(rng.chance(0.9) ? { animation } : {}), ...(rng.chance(0.5) ? { with: others } : {}) };
}

function lookProblems(looks: Record<string, unknown>) {
  const modules = new Map([...core.modules].map(([id, module]) => [id, id in looks ? { ...module, look: looks[id] } : module]));
  return core.validation.lookProblems(modules as typeof core.modules);
}

function print(fn: string, input: unknown, expect: unknown) {
  console.log(JSON.stringify({ fn, input: asJson(input), expect: asJson(expect) }));
}

for (const name of EXAMPLES) {
  const path = `spec/examples/${name}.uncut/project.json`;
  print("file", path, `${JSON.stringify(JSON.parse(readFileSync(join(REPOSITORY, path), "utf8")), null, 2)}\n`);
}
print("looks", {}, lookProblems({}));
for (let i = 0; i < COUNT; i++) {
  const looks = Object.fromEntries(rng.some(LOOKS, 0.3).map((id) => [id, look()]));
  print("looks", looks, lookProblems(looks));
  const params = paramList();
  const definition = { params: params as unknown as ReadonlyArray<ShaderParam>, wgsl: wgsl(params) };
  print("shader", definition, shaderDefProblems(definition));
  const values = given(params) as Record<string, unknown>;
  print("shaderValues", { params, values }, shaderValueProblems(definition.params, values));
}
