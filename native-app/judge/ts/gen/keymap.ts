import type { Core } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import type { Draft, Generation } from "./families.ts";

type Json = Record<string, any>;

export const FEATURE_OF_KEYMAP: Readonly<Record<string, string>> = {
  "keymap.changes": "settings.page-shortcuts",
  "keymap.stored": "settings.page-shortcuts",
  "keymap.reserved": "settings.page-shortcuts",
  "keymap.written": "settings.page-shortcuts",
};

/** The place on the keyboard for a browser and for macOS, and what it prints plain, with ⇧ and with ⌥. */
type Printing = readonly [web: string, mac: number, plain: string, shifted: string, option: string];
const US: ReadonlyArray<Printing> = [
  ["KeyA", 0, "a", "A", "å"], ["KeyS", 1, "s", "S", "ß"], ["KeyB", 11, "b", "B", "∫"], ["KeyK", 40, "k", "K", "˚"], ["KeyL", 37, "l", "L", "¬"],
  ["KeyT", 17, "t", "T", "†"], ["KeyZ", 6, "z", "Z", "Ω"], ["Digit0", 29, "0", ")", "º"], ["Digit1", 18, "1", "!", "¡"], ["Digit6", 22, "6", "^", "§"],
  ["Semicolon", 41, ";", ":", "…"], ["Quote", 39, "'", '"', "æ"], ["BracketLeft", 33, "[", "{", "“"], ["BracketRight", 30, "]", "}", "‘"],
  ["Backslash", 42, "\\", "|", "«"], ["Slash", 44, "/", "?", "÷"], ["Comma", 43, ",", "<", "≤"], ["Period", 47, ".", ">", "≥"],
  ["Minus", 27, "-", "_", "–"], ["Equal", 24, "=", "+", "≠"], ["Backquote", 50, "`", "~", "`"],
];
const GERMAN: ReadonlyArray<Printing> = [
  ["KeyY", 16, "z", "Z", "Ω"], ["KeyZ", 6, "y", "Y", "¥"], ["Semicolon", 41, "ö", "Ö", "œ"], ["Quote", 39, "ä", "Ä", "æ"], ["BracketLeft", 33, "ü", "Ü", "•"],
  ["Digit7", 26, "7", "/", "|"], ["Slash", 44, "-", "_", "–"], ["BracketRight", 30, "+", "*", "±"],
];
const POLISH: ReadonlyArray<Printing> = [["KeyL", 37, "l", "L", "ł"], ["KeyS", 1, "s", "S", "ś"], ["KeyZ", 6, "z", "Z", "ż"], ["KeyX", 7, "x", "X", "ź"]];
const FRENCH: ReadonlyArray<Printing> = [["KeyQ", 12, "a", "A", "æ"], ["KeyA", 0, "q", "Q", "‡"], ["Digit1", 18, "&", "1", ""], ["Digit2", 19, "é", "2", "ë"], ["KeyM", 46, ",", "?", "∞"]];
const LAYOUTS = [US, GERMAN, POLISH, FRENCH];

const NAMED: ReadonlyArray<readonly [web: string, code: string, native: string, mac: number]> = [
  [" ", "Space", "space", 49], ["ArrowLeft", "ArrowLeft", "left", 123], ["ArrowRight", "ArrowRight", "right", 124], ["ArrowUp", "ArrowUp", "up", 126],
  ["ArrowDown", "ArrowDown", "down", 125], ["Backspace", "Backspace", "backspace", 51], ["Delete", "Delete", "delete", 117], ["Escape", "Escape", "escape", 53],
  ["Enter", "Enter", "enter", 36], ["Tab", "Tab", "tab", 48], ["Home", "Home", "home", 115], ["End", "End", "end", 119], ["PageUp", "PageUp", "pageup", 116],
  ["PageDown", "PageDown", "pagedown", 121], ["F5", "F5", "f5", 96], ["F10", "F10", "f10", 109],
];

interface Held {
  readonly control: boolean;
  readonly option: boolean;
  readonly shift: boolean;
  readonly command: boolean;
}

const pressOf = (held: Held, key: string, code: string, native: string, mac: number) => ({
  web: { key, code, ctrlKey: held.control, altKey: held.option, shiftKey: held.shift, metaKey: held.command },
  native: { key: native, code: mac, ...held },
});

/** What each program is told about one press. With ⌘ a browser reports the character without ⇧. */
function printed([code, mac, plain, shifted, option]: Printing, held: Held) {
  const isPlainLetter = /^[a-z]$/.test(plain);
  const native = held.shift && !isPlainLetter ? shifted : plain;
  const typed = held.shift ? shifted : plain;
  const web = held.command || held.control ? plain : held.option ? option || plain : typed;
  return pressOf(held, web, code, native, mac);
}

function press(rng: Random) {
  const held = { control: rng.chance(0.2), option: rng.chance(0.3), shift: rng.chance(0.4), command: rng.chance(0.4) };
  if (rng.chance(0.25)) {
    const [key, code, native, mac] = rng.pick(NAMED);
    return pressOf(held, key, code, native, mac);
  }
  const layout = rng.pick(LAYOUTS);
  const isLetter = ([, , plain, shifted]: Printing) => plain !== shifted && plain.toUpperCase() === shifted;
  const isUnknown = (printing: Printing) => layout !== US && held.command && held.shift && !isLetter(printing);
  return printed(rng.pick(layout.filter((printing) => !isUnknown(printing))), held);
}

const FREE = ["X", "⌥X", "⌃⇧P", "F5", "⌥⌫", "Page Up", "\\", "⇧⌘K", "Z", "⌘J", "ł"];

function step(rng: Random, { keymap }: Core, known: ReadonlyArray<string>): Json {
  const action = rng.pick(keymap.ACTION_IDS);
  const slot = rng.int(0, 2);
  const key = rng.weighted([[40, rng.pick(FREE)], [50, rng.pick(known)], [10, rng.pick([...keymap.RESERVED.keys()])]]);
  return rng.weighted<Json>([
    [75, { do: "assign", action, key, slot: rng.chance(0.3) ? null : slot, settle: rng.pick(["swap", "replace"]) }],
    [15, { do: "remove", action, slot }],
    [10, { do: "reset", action }],
  ]);
}

export function* keymapDrafts({ core, seed }: Generation, rng: Random): Generator<Draft> {
  const { keymap } = core;
  const presets = keymap.PRESETS.map(({ id }) => id);
  const preset = presets[seed % presets.length]!;
  const known = [...new Set(presets.flatMap((id) => Object.values(keymap.presetBindings(id)).flat()))];
  const question = (fn: string, input: Json): Draft => ({ id: `${fn}.${seed}`, fn, input, tolerance: "exact" });
  const steps = Array.from({ length: 12 }, () => step(rng, core, known));
  yield question("keymap.changes", { preset, asked: [...known, ...FREE], steps });
  const keys = [...known, ...FREE, ...keymap.RESERVED.keys()];
  const changed = rng.some(keymap.ACTION_IDS, 0.3).map((action) => [action, rng.some(keys, 0.04)] as const);
  yield question("keymap.stored", { preset: rng.pick(presets), changes: Object.fromEntries(changed) });
  yield question("keymap.written", { presses: Array.from({ length: 40 }, () => press(rng)) });
  if (seed === 1) yield question("keymap.reserved", { keys });
}
