import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { elementBlocks, planElementChanges, type GraphicElement } from "../../../packages/core/src/visual/graphicElements.ts";
import type { GraphicElementEdit, Item } from "../../../packages/core/src/timeline/types.ts";

/** Rows and edits of made-up elements by the TypeScript app, for crates/uncut-script/tests/elements.rs. */

const FPS = 30;
const CASES = 120;

let state = 7;
const random = () => {
  state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
  return state / 2 ** 32;
};
const whole = (from: number, to: number) => from + Math.floor(random() * (to - from + 1));
const chance = (share: number) => random() < share;

function span(length: number): readonly [number, number] {
  const from = whole(0, length - 2);
  return [from, whole(from + 1, length)];
}

function element(index: number, length: number): GraphicElement {
  const parent = index > 0 && chance(0.4) ? `e${whole(0, index - 1)}` : undefined;
  return {
    key: `e${index}`,
    name: `Element ${index}`,
    kind: "text",
    ...(parent ? { parent } : {}),
    from: span(length),
    ...(chance(0.7) ? { text: "Some words here" } : {}),
    timing: "measured",
  };
}

function edit({ from }: GraphicElement, length: number): GraphicElementEdit {
  const [start, end] = span(length);
  return {
    ...(chance(0.6) ? { from, in: start, out: end } : {}),
    ...(chance(0.2) ? { hidden: true } : {}),
    ...(chance(0.3) ? { color: "#ff8800" } : {}),
    ...(chance(0.3) ? { x: whole(-90, 90) } : {}),
  };
}

function change(length: number, own: GraphicElement) {
  const [start, end] = span(length);
  const kinds = [
    { in: start, out: end },
    { in: start },
    { out: null },
    { in: null, out: null, color: null, x: null, hidden: null },
    { text: chance(0.5) ? "Some words here" : "Others", scale: 1.5 },
    { hidden: true, opacity: 0.5 },
  ];
  return { element: own, change: kinds[whole(0, kinds.length - 1)]! };
}

function made() {
  const length = whole(40, 300);
  const elements = Array.from({ length: whole(1, 7) }, (_, index) => element(index, length));
  const edits = elements.filter(() => chance(0.4)).map((own) => [own.key, edit(own, length)] as const);
  const item: Item = {
    id: "graphic",
    type: "graphic",
    duration: whole(20, length),
    ...(chance(0.4) ? { in: whole(0, 20) } : {}),
    ...(chance(0.4) ? { skips: [{ at: whole(20, 40), frames: whole(1, 30) }, { at: whole(1, 19), frames: whole(1, 30) }] } : {}),
    ...(edits.length ? { elements: Object.fromEntries(edits) } : {}),
  };
  const changes = elements.filter(() => chance(0.4)).map((own) => change(length, own));
  return {
    item,
    elements,
    changes: changes.map(({ element: own, change: set }) => ({ element: own.key, set })),
    blocks: elementBlocks(item, elements).map(({ element: own, from, to, row }) => [own.key, from, to, row]),
    op: planElementChanges(item, elements, changes, FPS),
  };
}

const cases = Array.from({ length: CASES }, made);
writeFileSync(join(import.meta.dirname, "../../crates/uncut-script/tests/elements.json"), `${cases.map((one) => JSON.stringify(one)).join("\n")}\n`);
