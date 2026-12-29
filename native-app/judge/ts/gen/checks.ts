import type { Core, Project } from "../lib/core.ts";
import type { Draft, Generation } from "./families.ts";
import type { Random } from "../lib/random.ts";
import type { CheckInput } from "../answer/checks.ts";
import { withFontsOfLooks, withOneHouseFont, withSameEntrances, withTextsAlone } from "./meant.ts";
import { maybe, without } from "./parts.ts";
import { KIT_COLOURS } from "./tasteParts.ts";
import { tasteProject } from "./tasteWorld.ts";
import { randomProject } from "./world.ts";

type Json = Record<string, any>;

const PLUGIN = { plugin: "house-style", pluginName: "House style" };
const FAMILIES = ["Inter", "Missing Sans", "Menlo", "sans-serif", "Papyrus", "inter", "Fira Code"] as const;

function pluginRule(rng: Random, index: number, builtIns: ReadonlyArray<string>): Json {
  const rule = rng.pick<Json>([
    { type: "max-words", max: rng.pick([2, 6, 12]) },
    { type: "banned-phrases", phrases: rng.some(["bug", " the  login ", "2", "c++", "fast", "(a)", "żółw", "iOS simulator"], 0.4).concat("app") },
    { type: "min-text-size", px: rng.pick([28, 40.5, 90]) },
    without({ type: "end-card", seconds: maybe(rng, 0.6, () => rng.pick([0.5, 1, 3])) }),
    { type: "process" },
  ]);
  return without({
    ...PLUGIN,
    id: rng.chance(0.15) ? rng.pick(builtIns) : `house-style.rule-${index}`,
    title: "A rule",
    description: "",
    severity: rng.pick(["warn", "info"]),
    hint: maybe(rng, 0.3, () => rng.pick(["Ask Kim.", ""])),
    rule,
  });
}

const pluginRules = (rng: Random, builtIns: ReadonlyArray<string>): Array<Json> =>
  Array.from({ length: rng.int(1, 3) }, (_, index) => pluginRule(rng, index + 1, builtIns));

function fontsOf(rng: Random, project: Project): Json {
  const sources = new Set(project.tracks.flatMap((track) => track.items).flatMap((item) => (item.src ? [item.src] : [])));
  const known = [...sources].filter(() => rng.chance(0.9));
  const families = () => ({ asked: rng.some(FAMILIES, 0.25), own: rng.some(FAMILIES, 0.1) });
  return {
    available: rng.some(["inter", "dm sans", "dm mono", "fira code", "menlo", "comic  sans", "display"], 0.6),
    graphics: Object.fromEntries(known.map((src) => [src, families()])),
  };
}

const PROFILES = ["strict", "strict", "standard", "loose", "ui", "ui", "music", "off"] as const;

function questionsOn(core: Core, rng: Random, project: Project) {
  const speech = () => ({ speechMedia: rng.some(["take", "face", "memo", "cam", "phone", "voice"], 0.4) });
  const sound = () => ({ sound: rng.pick(PROFILES) });
  const extra = (share: number) => ({
    ...(rng.chance(0.7) ? sound() : {}),
    ...(rng.chance(0.4) ? speech() : {}),
    ...(rng.chance(share) ? { plugins: pluginRules(rng, core.checks.CHECK_IDS) } : {}),
    ...(rng.chance(0.1) ? { without: rng.some(core.checks.CHECK_IDS, 0.2) } : {}),
  });
  const kit = maybe(rng, 0.6, () => ({ name: "Acme", colors: rng.some(KIT_COLOURS, 0.4) }));
  const agent = without({ set: "agent", ...extra(0.3), kit, fonts: fontsOf(rng, project) });
  return { agent, editor: { set: "editor", ...extra(0.15) }, sheet: { ...speech(), ...sound() }, roles: rng.chance(0.5) ? speech() : {} };
}

const finding = (rng: Random): unknown =>
  rng.chance(0.08)
    ? rng.pick([null, 3, "text", []])
    : without({
        rule: rng.pick(["house-style.one", "house-style.two", "house-style.data", "other", 5]),
        message: rng.pick<unknown>(["Too long", "  Trim me ", "", " ", 7, "🚀".repeat(160), `${"a".repeat(299)}🚀`]),
        severity: maybe(rng, 0.5, () => rng.pick(["info", "warn", "error"])),
        itemIds: maybe(rng, 0.5, () => rng.pick<unknown>([["a", 2, "b"], [], "a", Array.from({ length: 30 }, (_, index) => `item-${index}`)])),
        frame: maybe(rng, 0.6, () => rng.pick<unknown>([0, 12, -1, 1.5, "3"])),
        hint: maybe(rng, 0.4, () => rng.pick<unknown>(["Do it", "", 3])),
        key: maybe(rng, 0.4, () => rng.pick<unknown>(["own", " ", "k".repeat(100)])),
      });

function pluginQuestion(rng: Random): Json {
  const findings = Array.from({ length: rng.chance(0.05) ? 104 : rng.int(0, 5) }, () => finding(rng));
  const data = rng.pick<unknown>([{ findings }, findings, { findings }, { findings: null }, null, "text"]);
  const answer = rng.weighted<Json>([
    [5, { text: "ignored", structured: data }],
    [4, { text: JSON.stringify(data) }],
    [1, { text: "not JSON" }],
    [1, { isError: true, text: `It broke ${"🚀".repeat(rng.pick([1, 120]))}` }],
  ]);
  const rule = (id: string, type: string, more: Json = {}) => ({ ...PLUGIN, id, title: id, description: "", severity: "warn", rule: { type }, ...more });
  const rules = [rule("house-style.one", "process"), rule("house-style.two", "process", { severity: "info", hint: "Ask Kim." }), rule("house-style.data", "end-card")];
  return { plugin: "House style", rules, answer };
}

export function* checkDrafts({ core, examples, seed }: Generation, rng: Random): Generator<Draft> {
  const random = rng.chance(0.88) ? tasteProject(core, rng) : randomProject(core, rng, examples);
  const project = withSameEntrances(core, withTextsAlone(core, withOneHouseFont(withFontsOfLooks(core, random))));
  const define = `@checks-${seed}`;
  const ask = (name: string, input: Json) => ({ id: `checks.${name}.${seed}`, fn: `checks.${name.split("-")[0]}`, input, tolerance: "exact" });
  const { agent, editor, sheet, roles } = questionsOn(core, rng, project);
  yield { define, project };
  yield ask("run-agent", { project: define, ...(agent as unknown as CheckInput) });
  yield ask("run-editor", { project: define, ...editor });
  yield ask("soundSheet", { project: define, ...sheet });
  yield ask("soundRoles", { project: define, ...roles });
  if (rng.chance(0.2)) yield ask("switch", { project: define, id: rng.pick([...core.checks.CHECK_IDS, "house-style.one"]), on: rng.chance(0.5) });
  if (rng.chance(0.2)) yield ask("pluginFindings", pluginQuestion(rng));
  if (seed % 25 === 1) yield ask("rules", rng.pick<Json>([{ set: "editor" }, { set: "agent" }, { set: "agent", kit: "Acme" }]));
}
