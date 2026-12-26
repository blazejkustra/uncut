import { parseArgs } from "node:util";
import type { Item, Project, ProjectLut } from "../../../packages/core/src/timeline/types.ts";
import { localForSource, reverseRange, sourceFrames, speedAt, type SpeedKey } from "../../../packages/core/src/timeline/speedRamp.ts";
import { textLook } from "../../../packages/core/src/text/looks.ts";
import { autoMaxChars, captionSettings } from "../../../packages/core/src/text/captions/settings.ts";
import { COMPONENTS, naturalSize } from "../../../packages/core/src/visual/components.ts";
import { clipFx, shakeAt, shakeWindow, shakeZoom } from "../../../packages/core/src/visual/fx/clipFx.ts";
import { type ColourSpec, colourLut, lutAt } from "../../../packages/core/src/visual/fx/colour.ts";
import { parseCube } from "../../../packages/core/src/visual/fx/cube.ts";
import { ADJUST_KEYS, EFFECTS, LOOKS } from "../../../packages/core/src/visual/fx/defs.ts";
import { maskAt } from "../../../packages/core/src/visual/fx/matte.ts";
import { editWords, soundParts } from "../../../packages/core/src/text/transcript.ts";
import { charCount, textDecor, textPlacement, wordCount } from "../../../packages/core/src/visual/render.ts";
import { SPRING_NAMES, springEase, springSettleTime, springState } from "../../../packages/core/src/visual/spring.ts";
import { STICKER_ART_IDS } from "../../../packages/core/src/visual/stickers.ts";
import { incomingFx, irisRadius, type MaskShape, maskDistance, outgoingFx, TRANSITIONS } from "../../../packages/core/src/visual/transitions.ts";
import { clampRange, type FrameRange, sliceProject } from "../../../packages/core/src/timeline/slice.ts";
import { planLockRest, planMarkSection, planRemoveSection } from "../../../packages/core/src/timeline/sections.ts";
import { describeOp } from "../../../packages/core/src/timeline/edit-log.ts";
import { linkDrift, linkIndex } from "../../../packages/core/src/timeline/arrange/links.ts";
import { describedOps } from "./gen/changes.ts";
import { exampleProjects, randomProject } from "./gen/world.ts";
import { asJson, loadCore } from "./lib/core.ts";
import { Random } from "./lib/random.ts";

const USAGE = `node core.ts [--count <n>] [--seed <n>] > crates/uncut-core/tests/node.jsonl
What the TypeScript core answers where no case of the judge asks: {"fn", "input", "expect"} per line.
cargo test -p uncut-core checks the committed file, or the one named in UNCUT_NODE_ANSWERS.`;

const { values } = parseArgs({
  options: { count: { type: "string", default: "40" }, seed: { type: "string", default: "1" }, help: { type: "boolean", default: false } },
});
if (values.help) {
  console.log(USAGE);
  process.exit(0);
}

const rng = new Random(Number(values.seed));
const COUNT = Number(values.count);
const CANVASES = [
  { width: 1920, height: 1080, fps: 30 },
  { width: 1080, height: 1920, fps: 59.94 },
  { width: 1080, height: 1350, fps: 24 },
  { width: 3840, height: 2160, fps: 25 },
];
const SHAPES: ReadonlyArray<MaskShape> = [
  "wipe-left",
  "wipe-up",
  "wipe-down",
  "split-v",
  "split-h",
  "box",
  "diamond",
  "diagonal",
  "circle-close",
  "clock",
  "blinds",
];
const LOOK_NAMES = ["title", "caption", "kicker", "highlight", "stroke-title", "outline", "boxed-label", "nothing"];
const PRESETS = [...LOOK_NAMES.map((name) => `text.${name}`), undefined];
const ODD_VALUES = [null, "x", true, 1e9, -1e9, 0, [], {}];
const TABLE_STEP = 1511;

const times = (count: number, make: () => unknown) => Array.from({ length: count }, make);
const maybe = (share: number, fields: () => Record<string, unknown>) => (rng.chance(share) ? fields() : {});

function print(fn: string, input: unknown, expect: unknown) {
  console.log(JSON.stringify({ fn, input: asJson(input), expect: asJson(expect) }));
}

function printSpring() {
  const spring = {
    stiffness: rng.decimal(20, 600),
    damping: rng.pick([0.5, 2, 12, 26, 60]) * rng.decimal(0.5, 1.5),
    mass: rng.decimal(0.3, 3),
    velocity: rng.chance(0.5) ? 0 : rng.decimal(-8, 8),
  };
  if (rng.chance(0.15)) spring.damping = 2 * Math.sqrt(spring.stiffness * spring.mass);
  const at = times(6, () => rng.decimal(-0.1, 3, 4)) as Array<number>;
  const shares = times(4, () => rng.decimal(-0.1, 1.1, 4)) as Array<number>;
  const states = at.map((t) => springState(spring, t));
  print("spring", { spring, at, shares }, { states, settles: springSettleTime(spring), eased: shares.map(springEase(spring)) });
}

function printRamp() {
  const speedKeys = times(rng.int(0, 5), () => ({
    frame: rng.int(-20, 200),
    speed: rng.decimal(0.1, 10),
    ...maybe(0.7, () => ({ ease: rng.pick(["linear", "in", "out", "inOut"]) })),
  })) as ReadonlyArray<SpeedKey>;
  const item = { duration: 180, ...maybe(0.5, () => ({ speed: rng.decimal(0.1, 10) })), speedKeys };
  const at = times(6, () => rng.decimal(-30, 220, 3)) as Array<number>;
  const read = (fn: (item: never, at: number) => number) => at.map((frame) => fn(item as never, frame));
  print("ramp", { item, at }, { speeds: read(speedAt), sourceFrames: read(sourceFrames), localFrames: read(localForSource) });
}

function printReveal(shape: MaskShape | "iris") {
  const { width, height } = rng.pick(CANVASES);
  const share = rng.decimal(0, 1, 4);
  const points = times(6, () => [rng.decimal(0, width), rng.decimal(0, height)]) as Array<[number, number]>;
  points.push([width / 2, height / 2], [0, 0], [width / 2, 0]);
  const iris = ([x, y]: readonly [number, number]) => irisRadius(share, { width, height }) - Math.hypot(x - width / 2, y - height / 2);
  const distance = ([x, y]: readonly [number, number]) => (shape === "iris" ? iris([x, y]) : maskDistance(shape, share, width, height, x, y));
  print("reveal", { shape, share, width, height, points }, points.map(distance));
}

function printTransition(module: string, asked?: number) {
  const canvas = rng.pick(CANVASES);
  const share = asked ?? rng.decimal(0.01, 0.99, 4);
  print("transition", { module, share, canvas }, { incoming: incomingFx(module, share, canvas), outgoing: outgoingFx(module, share, canvas) });
}

function numberFor(min: number, max: number): unknown {
  if (rng.chance(0.08)) return rng.pick(ODD_VALUES);
  return rng.decimal(min - (max - min) * 0.1, max + (max - min) * 0.1, 3);
}

const CHOICES: Readonly<Record<string, ReadonlyArray<unknown>>> = {
  color: ["#00FF00", "#1a2b3c", "green", "#fff", 4],
  mode: ["normal", "screen", "multiply", "overlay", "add", "lighten", "darken", "person", "subject", "dissolve"],
  shape: ["rectangle", "ellipse", "star"],
  invert: [true, false, "yes"],
};

const point = () => [rng.decimal(-0.1, 1.1), rng.decimal(-0.1, 1.1)];
const curve = () => times(rng.int(0, 5), point);
const tint = () => ({ color: [rng.decimal(0, 1), rng.decimal(0, 1), rng.decimal(-0.2, 1.2)], amount: rng.decimal(0, 1) });
const adjust = () => Object.fromEntries(rng.some(ADJUST_KEYS, 0.5).map((key) => [key, numberFor(-1, 1)]));
const customLook = () => ({
  ...maybe(0.3, () => ({ mixer: times(rng.chance(0.9) ? 9 : 8, () => rng.decimal(-0.5, 1)) })),
  ...maybe(0.3, () => ({ mono: rng.decimal(0, 1.2) })),
  ...maybe(0.5, () => ({ adjust: adjust() })),
  ...maybe(0.6, () => ({ curve: curve() })),
  ...maybe(0.3, () => ({ red: curve() })),
  ...maybe(0.3, () => ({ green: curve() })),
  ...maybe(0.3, () => ({ blue: curve() })),
  ...maybe(0.4, () => ({ shadowTint: tint() })),
  ...maybe(0.4, () => ({ highlightTint: tint() })),
  ...maybe(0.3, () => ({ fade: rng.decimal(0, 0.6) })),
});

const LUT_POINTS = 3;
const lutWords = Uint16Array.from({ length: LUT_POINTS ** 3 * 3 }, () => rng.int(0, 65535));
const luts: ReadonlyArray<ProjectLut> = [{ id: "lut-1", name: "Small", size: LUT_POINTS, data: Buffer.from(lutWords.buffer).toString("base64") }];

function lookParams() {
  const look = rng.pick([...LOOKS.map((look) => look.id), luts[0]!.id, "nothing"]);
  return { look, ...maybe(0.5, () => ({ intensity: numberFor(0, 1) })), ...maybe(0.35, () => ({ custom: customLook() })) };
}

function effect() {
  const info = rng.pick([...EFFECTS, "look", "look", "color"] as const);
  if (info === "look") return { module: "effect.look", params: lookParams() };
  if (info === "color") return { module: "effect.color", params: adjust() };
  const numbers = rng.some(info.params, 0.7).map((param) => [param.key, numberFor(param.min, param.max)]);
  const options = rng.some(info.options ?? [], 0.8).map((option) => [option.key, rng.pick(CHOICES[option.key]!)]);
  const faces = info.id === "effect.face-blur" && rng.chance(0.5) ? [["faces", [3, 1, 3, -1, 2.5, "4", 0]]] : [];
  const params = Object.fromEntries([...numbers, ...options, ...faces]);
  return { module: info.id, ...maybe(0.9, () => ({ params })), ...maybe(0.1, () => ({ bypass: true })) };
}

function sampledTable(spec: ColourSpec) {
  const { data } = colourLut(spec);
  return Array.from({ length: Math.floor(data.length / TABLE_STEP) }, (_, i) => data[i * TABLE_STEP]);
}

function printEffects(effects: ReadonlyArray<unknown>, project: { readonly luts?: ReadonlyArray<ProjectLut> }) {
  const fx = clipFx({ type: "clip", effects } as unknown as Item, project.luts);
  const { colour, ...rest } = fx ?? {};
  print("effects", { effects, project }, fx ? { ...rest, ...(colour ? { colour: sampledTable(colour) } : {}) } : null);
}

function printShake() {
  const shake = { amount: rng.decimal(1, 80), speed: rng.decimal(0.5, 8) };
  const [w, h] = [rng.int(300, 1920), rng.int(300, 1920)];
  const zoom = shakeZoom(shake.amount, w, h);
  const [zoomedW, zoomedH] = [Math.round(w * zoom), Math.round(h * zoom)];
  const scale = rng.pick([1, 0.5, 2]);
  const at = times(5, () => rng.decimal(0, 20, 3)) as Array<number>;
  const offsets = at.map((t) => shakeAt(shake, t));
  const windows = at.map((t) => shakeWindow(shake, t, w, h, zoomedW, zoomedH, scale));
  print("shake", { shake, size: [w, h], zoomed: [zoomedW, zoomedH], scale, at }, { zoom, offsets, windows });
}

function printMask() {
  const params = {
    shape: rng.pick(["rectangle", "ellipse"]),
    x: rng.int(-50, 500),
    y: rng.int(-50, 500),
    w: rng.pick([0, 0.4, 300]),
    h: rng.pick([0, 200]),
  };
  const mask = clipFx({ type: "clip", effects: [{ module: "effect.mask", params }] } as unknown as Item)!.mask!;
  const keys = times(rng.int(0, 3), () => ({
    frame: rng.int(0, 60),
    ...maybe(0.6, () => ({ ease: rng.pick(["linear", "inOut", "spring.snap"]) })),
    ...maybe(0.6, () => ({ maskX: rng.int(-100, 900) })),
    ...maybe(0.6, () => ({ maskW: rng.int(0, 900) })),
    ...maybe(0.4, () => ({ maskH: rng.int(0, 900) })),
  })) as NonNullable<Item["keys"]>;
  const at = times(4, () => rng.decimal(-5, 70, 1)) as Array<number>;
  const box = { w: rng.int(1, 1920), h: rng.int(1, 1080) };
  const masks = at.map((frame) => maskAt(mask, keys, frame, box, 30));
  print("mask", { params, keys, at, box }, masks);
}

const BACKGROUNDS = [false, {}, { color: "#111111" }, { color: "accent", padding: 20, radius: 8, opacity: 0.5, wrap: "lines" }];

function textStyle() {
  return {
    ...maybe(0.9, () => ({ preset: rng.pick(PRESETS) })),
    ...maybe(0.4, () => ({ size: rng.int(10, 300) })),
    ...maybe(0.3, () => ({ font: rng.pick(["mono", "sans", "DM Mono", "Inter"]) })),
    ...maybe(0.3, () => ({ weight: rng.pick([400, 699, 700, 900]) })),
    ...maybe(0.3, () => ({ tracking: rng.decimal(-0.1, 0.4) })),
    ...maybe(0.2, () => ({ uppercase: rng.chance(0.5) })),
    ...maybe(0.4, () => ({ stroke: rng.pick([false, {}, { width: 0 }, { width: 6 }, { width: 3, color: "accent" }]) })),
    ...maybe(0.4, () => ({ shadow: rng.pick([false, {}, { y: 4 }, { x: 1, y: 2, blur: 9, color: "#000000", opacity: 0.4 }]) })),
    ...maybe(0.4, () => ({ background: rng.pick(BACKGROUNDS) })),
  };
}

function printText() {
  const { fps: _, ...canvas } = rng.pick(CANVASES);
  const style = asJson(textStyle());
  const transform = Object.fromEntries(rng.some(["x", "y", "w"], 0.35).map((key) => [key, rng.int(0, 900)]));
  const theme = rng.chance(0.4) ? { margin: rng.int(0, 200) } : undefined;
  const lineKeys = ["maxChars", "maxLines", "maxSeconds", "maxWords", "pause"];
  const lines = Object.fromEntries(rng.some(lineKeys, 0.3).map((key) => [key, rng.pick([0.4, 1, 2, 6, 250])]));
  const item = { style, transform, lines } as unknown as Item;
  const target = { canvas, theme } as unknown as Project;
  const place = textPlacement(item, target);
  const { maxWords, ...settings } = captionSettings(item, target);
  const answer = {
    place: { ...place, w: place.w ?? null },
    decor: textDecor(item, textLook(item.style?.preset), place.size),
    lineLength: autoMaxChars(item, target),
    settings: { ...settings, maxWords: Number.isFinite(maxWords) ? maxWords : null },
  };
  print("text", { canvas, theme, style, transform, lines }, answer);
}

type Loose = Record<string, any>;

/** Makes a random project one with takes: grouped items, microphones and clips that play backwards. */
function withTakes(project: Loose) {
  for (const track of project.tracks as Array<Loose>) {
    const isMain = track.role === "main";
    if (!isMain && rng.chance(0.4)) track.name = rng.pick(["Voiceover", "Mic 1", "Screen"]);
    for (const item of track.items as Array<Loose>) {
      if (rng.chance(0.5)) item.group = rng.pick(["pair", "take"]);
      if (rng.chance(0.2)) item.name = rng.pick(["iPhone MIC", "Camera"]);
      if (item.type === "clip" && rng.chance(0.3)) item.reverse = true;
    }
  }
  return project;
}

function transcript() {
  let at = 0;
  const words = times(60, () => {
    const start = at + rng.decimal(0, 0.4);
    at = start + rng.decimal(0.05, 0.5);
    return { text: "word", start, end: at };
  }) as Array<{ text: string; start: number; end: number }>;
  if (rng.chance(0.2)) words.reverse();
  return words;
}

function printWords(project: Loose) {
  const items = project.tracks.flatMap((track: Loose) => track.items) as Array<Item>;
  const heard = project.media.filter((media: Loose) => media.kind !== "image" && rng.chance(0.8));
  const transcripts = Object.fromEntries(heard.map((media: Loose) => [media.id, transcript()]));
  const scope = rng.some(items, 0.6).map((item) => item.id);
  const typed = project as unknown as Project;
  const lists = new Map(Object.entries(transcripts));
  const answer = {
    parts: Object.fromEntries(items.map((item) => [item.id, soundParts(typed, item).map((part) => part.id)])),
    copies: Object.fromEntries(items.map((item) => [item.id, reverseRange(typed, item) ?? null])),
    onMain: editWords(typed, lists),
    scoped: editWords(typed, lists, new Set(scope)),
  };
  print("words", { project, transcripts, scope }, answer);
}

const PIECES = ["word", " ", "[[", "]]", "**", "`", "é", "😀", "<", "&", "\n", "a b", "*", "[", "]", "\u00a0"];
function printMarkup() {
  const text = times(rng.int(0, 14), () => rng.pick(PIECES)).join("");
  print("markup", text, { characters: charCount(text), words: wordCount(text) });
}

function printComponent(component: string, props: Record<string, unknown>) {
  const { fps: _, ...canvas } = rng.pick(CANVASES);
  print("component", { component, props, canvas }, naturalSize({ component, props }, canvas));
}

/** Without sections: the TypeScript app throws when it cuts a part out of a project with a locked one. */
function printSlices(project: Loose) {
  delete project.sections;
  const typed = project as unknown as Project;
  const ranges = [rng.int(0, 40), rng.int(0, 200), rng.decimal(-20, 300, 1)].map((from) => ({ from, to: from + rng.pick([1, 45, 90.5, 600]) }));
  const cut = (range: FrameRange) => ({ within: clampRange(typed, range) ?? null, part: sliceProject(typed, range) });
  print("slice", { project, ranges }, ranges.map(cut));
}

function printDescriptions(project: Loose) {
  const typed = project as unknown as Project;
  const isWellFormed = ({ op }: { op: unknown }) => core.validation.validateOps([op]).length === 0;
  const told = describedOps(rng, typed, 40).filter(isWellFormed);
  print("describe", { project, told }, told.map(({ op, hint }) => describeOp(op, typed, hint)));
}

/** Linked items, some of them moved, slipped or sped up on their own. */
function printDrifts(project: Loose) {
  const { tracks } = project as unknown as Project;
  const linked = [...linkIndex(tracks).keyOf.keys()];
  if (!linked.length) return;
  const items = (tracks.flatMap((track) => track.items) as Array<Loose>).filter((item) => linked.includes(item.id as string));
  for (const item of items) {
    if (rng.chance(0.8)) item.media = "take";
    if (item.start !== undefined && rng.chance(0.5)) item.start = Math.max(0, (item.start as number) + rng.int(-9, 9));
    if (rng.chance(0.3)) item.in = rng.int(0, 90);
    if (rng.chance(0.2)) item.speed = rng.pick([0.7, 1.5, 2]);
  }
  print("drift", { tracks, items: linked }, linked.map((id) => linkDrift({ tracks }, id) ?? null));
}

const NOTES = [undefined, "", "  Too slow ", "x".repeat(501)];
function printSections() {
  const starts = [...new Set(times(rng.int(0, 5), () => rng.int(0, 20) * 10))] as Array<number>;
  const sections = starts.map((start, index) => ({
    id: `section-${rng.pick([index + 1, index + 3])}`,
    start,
    end: start + rng.pick([5, 10, 40]),
    state: rng.pick(["locked", "redo"] as const),
    ...maybe(0.3, () => ({ note: "Again" })),
  }));
  const item = { id: "clip", type: "text", text: "Hi", duration: rng.pick([1, 100, 260]) };
  const track = { id: "main", kind: "video", role: "main", name: "Main", items: [item] };
  const project = { format: "uncut/0", name: "Sections", canvas: CANVASES[0], media: [], tracks: [track], ...maybe(0.9, () => ({ sections })) };
  const typed = project as unknown as Project;
  const [from, to, state, note] = [rng.int(-20, 200), rng.int(-20, 200), rng.pick(["locked", "redo"] as const), rng.pick(NOTES)] as const;
  const removed = rng.pick([...sections.map((section) => section.id), "section-99"]);
  const answer = { mark: planMarkSection(typed, from, to, state, note), remove: planRemoveSection(typed, removed), rest: planLockRest(typed) };
  print("sections", { project, mark: { from, to, state, note }, remove: removed }, answer);
}

const CUBE_HEADS = [
  'TITLE "Teal & orange"',
  "TITLE  plain   words ",
  'TITLE ""',
  `TITLE "${"long ".repeat(20)}"`,
  "# made by hand",
  "DOMAIN_MAX 2 1.5 1",
  "DOMAIN_MIN -0.5 0 0.25",
  "DOMAIN_MIN 0 zero 0",
  "LUT_3D_INPUT_RANGE 0.1 0.9",
  "LUT_1D_INPUT_RANGE 0 2",
  "\uFEFF",
  "",
];
const BROKEN_CUBES = [
  "",
  "0 0 0",
  "LUT_3D_SIZE\n0 0 0",
  "LUT_3D_SIZE 1\n0 0 0",
  "LUT_3D_SIZE 2.5\n0 0 0",
  "LUT_3D_SIZE 130\n0 0 0",
  "LUT_1D_SIZE 65537\n0 0 0",
  "LUT_3D_SIZE 2\n0 0 0",
  "LUT_1D_SIZE 2\n0 0 0\n1 1 1\n1 1 1",
  "LUT_1D_SIZE 2\n0 0\n1 1 1",
  `LUT_1D_SIZE 2\nnot numbers here but a long line that goes on and on`,
  "LUT_1D_SIZE 2\nDOMAIN_MIN 1 0 0\n0 0 0\n1 1 1",
];
const CUBE_NAMES = ["Teal.cube", "Teal.CUBE", ".cube", "teal.cube.txt", "żółty.cube", "x"];

function printCube(text: string) {
  const name = rng.pick(CUBE_NAMES);
  const read = parseCube(text, name);
  print("cube", { text, name }, "problem" in read ? read : { id: read.id, name: read.name, size: read.size, start: read.data.slice(0, 64) });
}

function cubeText() {
  const size = rng.int(2, 5);
  const isCube = rng.chance(0.6);
  const rows = times(isCube ? size ** 3 : size, () => times(3, () => rng.decimal(-0.2, 1.2)).join(rng.pick([" ", "\t", "   "])));
  const head = times(rng.int(0, 3), () => rng.pick(CUBE_HEADS));
  return [...head, `${isCube ? "LUT_3D_SIZE" : "LUT_1D_SIZE"} ${size}`, ...rows, ""].join(rng.pick(["\n", "\r\n"]));
}

for (const spring of SPRING_NAMES) print("preset", spring, [0, 0.05, 0.2, 0.33, 0.5, 0.8, 0.97, 1].map(springEase(spring)));
for (const shape of [...SHAPES, "iris"] as const) for (let i = 0; i < 3; i++) printReveal(shape);
for (const module of [...TRANSITIONS.map((t) => t.id), "transition.cut", "plugin.other"]) printTransition(module);
for (const { id } of LOOKS) printEffects([{ module: "effect.look", params: { look: id } }], {});
for (const { id } of COMPONENTS) printComponent(id, {});
for (const art of [...STICKER_ART_IDS, "nothing"]) printComponent("component.sticker", { art });
for (const device of ["phone", "laptop", "browser", "tablet", "watch", 4]) printComponent("component.device-frame", { device });
const core = await loadCore();
const examples = exampleProjects(core);
for (let i = 0; i < Math.ceil(COUNT / 5); i++) printWords(withTakes(asJson(randomProject(core, rng, examples))));
const film = LOOKS.find((look) => look.id === "film")!;
const filmTable = colourLut({ look: { def: film.def, intensity: 1 } });
print("lutAt", { effects: [{ module: "effect.look", params: { look: film.id } }] }, lutAt(filmTable, 0.31, 0.62, 1));
for (let i = 0; i < COUNT; i++) {
  printSpring();
  printRamp();
  printShake();
  printMask();
  printText();
  printMarkup();
  printEffects(times(rng.int(0, 4), effect), rng.chance(0.5) ? { luts } : {});
}
for (let i = 0; i < Math.ceil(COUNT / 5); i++) printSlices(asJson(randomProject(core, rng, examples)));
for (let i = 0; i < COUNT; i++) printSections();
for (let i = 0; i < Math.ceil(COUNT / 5); i++) printDescriptions(asJson(randomProject(core, rng, examples)));
for (let i = 0; i < COUNT; i++) printDrifts(withTakes(asJson(randomProject(core, rng, examples))));
for (const text of BROKEN_CUBES) printCube(text);
for (let i = 0; i < COUNT; i++) printCube(cubeText());
for (const { id } of TRANSITIONS) for (const share of [0, 0.02, 0.25, 0.5, 0.75, 0.98, 1]) printTransition(id, share);
for (const { id } of LOOKS) printEffects([{ module: "effect.look", params: { look: id, intensity: 0.5 } }], {});
for (const key of ADJUST_KEYS) for (const value of [-1, 1]) printEffects([{ module: "effect.color", params: { [key]: value } }], {});
