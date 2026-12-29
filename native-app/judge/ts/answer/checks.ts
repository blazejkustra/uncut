import type { Check, CheckRule, SoundProfile } from "../../../../packages/core/src/checks/checks.ts";
import type { PluginRule } from "../../../../packages/core/src/plugins/contributions.ts";
import type { Core, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";

export interface GraphicFamilies {
  readonly asked: ReadonlyArray<string>;
  readonly own: ReadonlyArray<string>;
}

export interface CheckInput {
  readonly set: "editor" | "agent";
  readonly sound?: SoundProfile;
  readonly without?: ReadonlyArray<string>;
  readonly speechMedia?: ReadonlyArray<string>;
  readonly kit?: { readonly name: string; readonly colors: ReadonlyArray<string> };
  readonly plugins?: ReadonlyArray<PluginRule>;
  /** `available` in lower case. */
  readonly fonts?: { readonly available: ReadonlyArray<string>; readonly graphics: Readonly<Record<string, GraphicFamilies>> };
}

const FONT_ERROR = "font-missing";

/** A cut in the middle of a surrogate pair leaves half of it, which Rust's texts can't hold. */
export const wellFormed = (value: unknown) => JSON.parse(JSON.stringify(value), (_key, v) => (typeof v === "string" ? v.toWellFormed() : v));

const graphicOf = ({ asked, own }: GraphicFamilies) =>
  [
    ...own.map((family) => `<style>@font-face{font-family:"${family}";src:url(data:font/woff2;base64,AAAA)}</style>`),
    ...asked.map((family) => `<p style='font-family: "${family}", sans-serif'>Text</p>`),
  ].join("\n");

function agentRules(core: Core, { kit, fonts }: CheckInput): Array<CheckRule> {
  const available = new Set(fonts?.available);
  const graphics = new Map(Object.entries(fonts?.graphics ?? {}).map(([src, families]) => [src, graphicOf(families)]));
  return [
    ...(kit?.colors.length ? [core.checks.brandColourRule(kit.name, kit.colors)] : []),
    ...core.layoutChecks.LAYOUT_RULES,
    core.fonts.fontRule((family) => available.has(family.toLowerCase()), graphics),
  ];
}

const optionsOf = ({ sound, speechMedia }: Pick<CheckInput, "sound" | "speechMedia">) => ({
  ...(sound ? { sound } : {}),
  ...(speechMedia ? { speechMedia } : {}),
});

/** As the agent's project_check and the critic run them (apps/server/src/agent/tools), and the editor without the agent's rules. */
export function runChecks(core: Core, project: Project, input: CheckInput) {
  const rules = [...core.contributions.pluginCheckRules(input.plugins ?? []), ...(input.set === "agent" ? agentRules(core, input) : [])];
  const checks = core.checks.projectChecks(project, { ...optionsOf(input), rules, disabled: input.without ?? [] });
  const isHard = ({ id, key }: Check) =>
    core.layoutChecks.LAYOUT_HARD.has(id) || id === FONT_ERROR || (id === "sound" && core.checks.soundHard(key, input.sound ?? "strict"));
  return wellFormed({ checks, hard: checks.filter(isHard).map((check) => check.key) });
}

export const soundSheet = (core: Core, project: Project, input: CheckInput) => wellFormed(core.checks.soundSheet(project, optionsOf(input)));

export const soundRoles = (core: Core, project: Project, input: CheckInput) =>
  [...core.soundRoles.soundRoles(project, optionsOf(input)).values()].map(({ item, ...sound }) => ({ ...sound, item: item.id }));

export function ruleTexts(core: Core, { set, kit }: { readonly set: CheckInput["set"]; readonly kit?: string }) {
  const rules = [...core.checks.CHECK_RULES, ...(set === "agent" ? agentRules(core, { set, ...(kit ? { kit: { name: kit, colors: ["#fff"] } } : {}) }) : [])];
  return { rules: asJson(rules), profiles: core.checks.SOUND_PROFILES.map(core.checks.soundProfileText) };
}

export const switchRule = (core: Core, project: Project, { id, on }: { readonly id: string; readonly on: boolean }) =>
  core.checks.planDisableCheck(project, id, !on);

interface PluginQuestion {
  readonly plugin: string;
  readonly rules: ReadonlyArray<PluginRule>;
  readonly answer: { readonly isError?: boolean; readonly text: string; readonly structured?: unknown };
}

export function pluginFindings(core: Core, { plugin, rules, answer: { text, ...answer } }: PluginQuestion) {
  const found = { name: plugin, contributions: { ...core.contributions.NO_CONTRIBUTIONS, rules } };
  const result = { ...answer, content: [{ type: "text", text }] };
  return wellFormed(core.pluginAnswers.parseFindings(found, result as Parameters<Core["pluginAnswers"]["parseFindings"]>[1]));
}

/** The rows of FEATURES.tsv whose rule found something. */
export const firedRules = (answer: { readonly checks: ReadonlyArray<Check> }): Array<string> =>
  [...new Set(answer.checks.map(({ id }) => id))].map((id) => `check.${id}`).sort();
