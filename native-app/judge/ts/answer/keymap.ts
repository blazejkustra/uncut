import type { Core } from "../lib/core.ts";

type Keymap = Core["keymap"];
type State = Parameters<Keymap["bindingsOf"]>[0];
type Action = keyof ReturnType<Keymap["bindingsOf"]>;
type Json = Record<string, any>;

const OTHER_NAMES: Readonly<Partial<Record<Action, string>>> = {
  prevEdit: "previousEdit",
  prevKey: "previousKey",
};
const nameOf = (action: Action) => OTHER_NAMES[action] ?? action;

function change(keymap: Keymap, state: State, step: Json): State {
  const { action, key, slot } = step;
  switch (step.do) {
    case "assign":
      return keymap.assignKey(state, action, key, slot ?? undefined, step.settle);
    case "remove":
      return keymap.removeKey(state, action, slot);
    default:
      return keymap.resetAction(state, action);
  }
}

function checked(keymap: Keymap, state: State, { action, key }: Json) {
  const check = keymap.checkKey(keymap.bindingsOf(state), action, key);
  return check.kind === "taken" ? { taken: nameOf(check.by) } : check.kind;
}

function shown(keymap: Keymap, state: State, asked: ReadonlyArray<string>) {
  const bindings = keymap.bindingsOf(state);
  const clashes = keymap.conflicts(bindings);
  return {
    keys: Object.fromEntries(keymap.ACTION_IDS.map((action) => [nameOf(action), bindings[action]])),
    changed: Object.keys(state.overrides).map((action) => nameOf(action as Action)).sort(),
    runs: asked.map((key) => {
      const action = keymap.actionFor(bindings, key);
      return action ? nameOf(action) : null;
    }),
    clashes: clashes.length,
  };
}

function session({ keymap }: Core, { preset, asked, steps }: Json) {
  let state = keymap.choosePreset(preset);
  const answers: Array<unknown> = [shown(keymap, state, asked)];
  for (const step of steps) {
    const check = step.do === "assign" ? checked(keymap, state, step) : null;
    state = change(keymap, state, step);
    answers.push({ check, ...shown(keymap, state, asked) });
  }
  return answers;
}

const stored = ({ keymap }: Core, { preset, changes }: Json) =>
  shown(keymap, keymap.parseKeymap(JSON.stringify({ preset, overrides: changes })), []).keys;

const reserved = ({ keymap }: Core, { keys }: Json) => keys.map((key: string) => keymap.RESERVED.has(key));

export const KEYMAP_ANSWERERS: Readonly<Record<string, (core: Core, input: Json) => unknown>> = {
  "keymap.changes": session,
  "keymap.stored": stored,
  "keymap.reserved": reserved,
  "keymap.written": ({ keymap }, { presses }) => presses.map(({ web }: Json) => keymap.keyOf(web) ?? null),
};
