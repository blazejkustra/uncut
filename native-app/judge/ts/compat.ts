import { parseArgs } from "node:util";
import { Random } from "./lib/random.ts";

const USAGE = `node compat.ts [--count <n>] [--seed <n>] > crates/uncut-compat/tests/node.jsonl
What Node answers where JavaScript and Rust differ: {"fn", "input", "expect"} per line.
cargo test -p uncut-compat checks the committed file, or the one named in UNCUT_NODE_ANSWERS.`;

const { values } = parseArgs({
  options: { count: { type: "string", default: "150" }, seed: { type: "string", default: "1" }, help: { type: "boolean", default: false } },
});
if (values.help) {
  console.log(USAGE);
  process.exit(0);
}

const rng = new Random(Number(values.seed));
const COUNT = Number(values.count);

const NUMBERS = [
  0, 1, -1, 0.5, -0.5, 1.5, -1.5, 2.5, -2.5, 0.49999999999999994, 1.005, 1.045, 8.345, 23.976, 29.97, 59.94, 0.1, 0.2, 0.30000000000000004, 1e-6, 1e-7, 1.5e-7,
  1e20, 1e21, 1.5e21, 1e22, 123456789012345680000, 1e300, 5e-324, 2.2250738585072014e-308, 1.7976931348623157e308, 4503599627370495.5, 4503599627370497,
  9007199254740991, 9007199254740992, 9007199254740994, 4294967295, 4294967296, 1000000, 100, 0.000001234, 12345.6789,
];

const TEXTS = [
  "",
  " ",
  "a",
  "Zażółć",
  "日本語",
  "😀",
  "👩‍👩‍👧",
  "é",
  "é",
  "\ufeffx\ufeff",
  "\u0085x\u0085",
  "\u00a0x\u2028",
  "\u3000 x \t\n",
  "￿",
  "𐀀",
  "",
  "Z",
  "z",
  "10",
  "9",
  "a-1",
  "a_1",
  '"quoted"\\',
  "\u0001\b\f\u000b\n\r\t\u001f\u007f",
  "/slash",
  "~tilde",
];

const NUMBER_TEXTS = [
  "",
  " ",
  "12",
  " 12 ",
  "1e3",
  "1e",
  "-",
  "+5",
  ".5",
  "5.",
  "0x",
  "Infinity",
  "-Infinity",
  "inf",
  "nan",
  "NaN",
  "1_000",
  "--1",
  "1 2",
  "\ufeff7",
];

const LETTERS = "aAbBcCdDeEfFgGhHiIlLmMnNoOpPrRsStTuUvVwWxXyYzZ0123456789 _-,;:!?.'()[]{}@&#%+=~$ąćęłńóśźżĄŁŻáàâäãåçéèêëíìîïñòôöõøùúûüýÿßæœđřšžőűğиЖ日ß\u0001";

const JSON_TEXTS = [
  '{"b":1,"4294967295":1,"4294967294":2,"10":1,"2":1,"02":1,"-1":1,"+3":1,"9007199254740993":1,"1.5":1,"0":1}',
  '{"a":1,"b":2,"a":{"c":3}}',
  "[1.0,1e2,-0,-0.0,0.1e1,1E+2,9007199254740993,12345678901234567890,18446744073709551616,0.1,1e21,1e-7]",
  '{"a":[],"b":{},"c":[1,{"d":[]}],"e":null,"f":[true,false]}',
  '"\\u0001\\u001F\\u2028\\ud83d\\ude00\\/"',
  '{"nested":{"3":{"z":1,"1":[{"9":1,"8":2}]},"2":0}}',
  "[0.1,0.7,2.675,1.7976931348623157e308,4.9406564584124654e-324,8.41,9.095,100.10000000000001,123456.78901234567]",
];

const VALUES = [null, true, false, 0, -1.5, 1e21, "", "text", " 7 ", [], [5], [1, [2, null], "x"], {}, { a: 1 }];

const PATTERNS = [
  ["^[a-z0-9][a-z0-9-]*$", ["a", "a-b", "-a", "A", "a\n", "ż", ""]],
  ["^\\d+\\.\\d+$", ["1.2", "١.٢", "1.2\n", "1.", "11.22"]],
  ["\\w\\b", ["é", "e", "éa", "aé", "_", "日"]],
  ["\\bfor\\s*\\(", ["for (", "for\u00a0(", "for\ufeff(", "for\u0085(", "afor(", "éfor("]],
  ["^.$", ["a", "\n", "\r", "\u2028", "😀", "\u0085", "ab"]],
  ["^[^\\s]+$", ["a b", "a\ufeffb", "ab", "a\u0085b"]],
  ["^[\\w.-]+$", ["a.b-c", "é", "a b"]],
  ["^[#A-Za-z0-9(),.% -]{1,40}$", ["rgb(1, 2, 3)", "#fff", "[", "a&b", "~"]],
  ["^[[&~]$", ["[", "&", "~", "a"]],
  ["^[\\D]$", ["1", "a", "١"]],
  ["\\u{1F600}|\\u0041", ["😀", "A", "u"]],
] as const;

function* numbers(): Generator<number> {
  yield* NUMBERS;
  for (let i = 0; i < COUNT; i++) {
    yield rng.decimal(-1000, 1000, rng.int(0, 6));
    yield rng.int(-100000, 100000) / 2;
    yield (rng.next() - 0.5) * 10 ** rng.int(-30, 30);
  }
}

function* texts(): Generator<string> {
  yield* TEXTS;
  for (let i = 0; i < COUNT; i++) yield Array.from({ length: rng.int(1, 4) }, () => rng.pick(TEXTS)).join("");
}

function randomJson(depth: number): unknown {
  if (depth > 3 || rng.chance(0.4)) return rng.pick<unknown>([null, true, rng.pick(TEXTS), rng.pick(NUMBERS), rng.decimal(-9, 9, 5)]);
  if (rng.chance(0.4)) return Array.from({ length: rng.int(0, 4) }, () => randomJson(depth + 1));
  const entries = Array.from({ length: rng.int(0, 5) }, () => [rng.chance(0.3) ? String(rng.int(0, 40)) : rng.pick(TEXTS), randomJson(depth + 1)] as const);
  return `{${entries.map(([key, value]) => `${JSON.stringify(key)}:${typeof value === "string" && value.startsWith("{") ? value : JSON.stringify(value)}`).join(",")}}`;
}

function* names(): Generator<string> {
  yield* TEXTS.filter((text) => !/[\u{10000}-\u{10ffff}\uffff]/u.test(text));
  const letters = [...LETTERS];
  for (let i = 0; i < COUNT * 4; i++) yield Array.from({ length: rng.int(1, 5) }, () => rng.pick(rng.chance(0.5) ? letters.slice(0, 12) : letters)).join("");
}

function* jsonTexts(): Generator<string> {
  yield* JSON_TEXTS;
  for (let i = 0; i < COUNT; i++) {
    const value = randomJson(0);
    yield typeof value === "string" && value.startsWith("{") ? value : JSON.stringify(value);
  }
}

function answer(fn: string, input: unknown, expect: unknown) {
  process.stdout.write(`${JSON.stringify({ fn, input, expect })}\n`);
}

for (const value of numbers()) {
  answer("text", value, String(value));
  answer("round", value, String(Math.round(value) + 0));
  for (const digits of [0, 1, 2, 6]) answer("fixed", [value, digits], value.toFixed(digits));
}
for (let i = 0; i < COUNT; i++) {
  const base = rng.next() * 2;
  const exponent = rng.pick([2, 3, 4, 0.5, rng.next() * 5]);
  answer("pow", [base, exponent], base ** exponent);
}
for (const text of NUMBER_TEXTS) answer("number", text, String(Number(text)));
for (const text of texts()) {
  const other = rng.pick(TEXTS);
  answer("length", text, text.length);
  answer("trim", text, text.trim());
  answer("compare", [text, other], text < other ? -1 : text > other ? 1 : 0);
}
for (const text of jsonTexts()) answer("json", text, [JSON.stringify(JSON.parse(text)), JSON.stringify(JSON.parse(text), null, 2)]);
for (const value of VALUES) {
  answer("valueText", value, String(value));
  answer("valueNumber", value, String(Number(value)));
  answer("truthy", value, !!value);
}
for (const [pattern, inputs] of PATTERNS) for (const input of inputs) answer("pattern", [pattern, input], new RegExp(pattern, "u").test(input));
const named = [...names()];
for (const name of named) {
  const other = rng.pick(named);
  answer("names", [name, other], Math.sign(name.localeCompare(other, "en")));
  answer(
    "plain",
    name,
    ["NFC", "NFD", "NFKD"].map((form) => name.normalize(form)),
  );
}
