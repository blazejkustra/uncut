import { COMPONENTS } from "../../../../packages/core/src/visual/components.ts";
import { ADJUST_KEYS, EFFECTS, LOOKS } from "../../../../packages/core/src/visual/fx/defs.ts";
import type { Item, Op, Project } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import { EditWriter } from "./edits.ts";
import * as parts from "./parts.ts";

type Json = Record<string, any>;
const { maybe, without } = parts;

const MOVES = ["fade", "rise", "slide-left", "wipe", "word-by-word", "zoom", "typewriter", "bounce", "blur", "scale", "pop", "pulse", "wiggle", "spin"];
const LEVELS = [-80, -60, -59.96, -6, -0.04, 0, 0.05, 3.55, 6, null];
const HINTS = [
  "",
  "Tighten the opening",
  "Add EQ to Music",
  "Remove Compressor from Music",
  "Move EQ up",
  "Bypass EQ on Music",
  "Turn on Voice",
  "Turn off Voice",
  "Set EQ of Music",
  "Set the master limiter",
  "Set the loudness target to -14 LUFS",
  "Set master volume to 3 dB",
  "Duck Music under Voice",
  "Stop ducking Music",
  "Pan Music",
  "Solo Music",
  "Unsolo Music",
  "Mute Music",
  "Unmute Music",
  "Set volume of Music",
  "Turn off the check text-size",
  "Turn on the check text-size",
  "Lock frames 0 to 30",
];

const OPTIONS: Readonly<Record<string, ReadonlyArray<unknown>>> = { color: ["#00ff00", "#1a2b3c"], toggle: [true, false] };

const some = (rng: Random, share: number, fields: Record<string, () => unknown>): Json =>
  Object.fromEntries(rng.some(Object.entries(fields), share).map(([key, make]) => [key, make()]));

const style = (rng: Random) =>
  some(rng, 0.25, {
    preset: () => rng.pick(["text.title", "text.caption"]),
    size: () => rng.decimal(10, 200, 1),
    weight: () => rng.pick([400, 700]),
    color: () => rng.pick(["accent", "#ff0000"]),
    align: () => rng.pick(["left", "center", "right"]),
    font: () => "Inter",
    tracking: () => rng.decimal(-0.1, 0.4),
    lineHeight: () => rng.decimal(0.8, 2),
    uppercase: () => rng.chance(0.5),
    case: () => rng.pick(["lower", "title", "none"]),
    italic: () => rng.chance(0.5),
    stroke: () => rng.pick([false, {}, { width: 2.5 }, { width: 6, color: "accent" }]),
    shadow: () => rng.pick([false, {}, { blur: 3.5 }, { y: 4 }]),
    background: () => rng.pick([false, {}, { color: "accent" }, { wrap: "lines" }, { wrap: "lines", color: "#111111" }]),
  });

const transform = (rng: Random) =>
  some(rng, 0.4, {
    x: () => rng.decimal(-200, 900, 1),
    y: () => rng.decimal(-200, 900, 1),
    w: () => rng.decimal(10, 900, 1),
    h: () => rng.decimal(10, 900, 1),
    fit: () => rng.pick(["cover", "contain"]),
    scale: () => rng.decimal(0.1, 3, 3),
    opacity: () => rng.decimal(0, 1, 3),
    radius: () => rng.pick([0, 12.5, 40]),
  });

const animation = (rng: Random) =>
  some(rng, 0.6, {
    in: () => ({ module: `move.${rng.pick(MOVES)}`, duration: rng.int(1, 60) }),
    out: () => ({ module: `move.${rng.pick(MOVES)}`, duration: rng.int(1, 60) }),
    loop: () => ({ module: `move.${rng.pick(MOVES)}`, duration: rng.int(1, 60) }),
  });

function clipEffect(rng: Random): Json {
  const bypass = maybe(rng, 0.2, () => true);
  const info = rng.pick([...EFFECTS, undefined, undefined, undefined, undefined]);
  if (info) {
    const numbers = rng.some(info.params, 0.7).map((param) => [param.key, rng.decimal(param.min, param.max, 3)]);
    const options = rng.some(info.options ?? [], 0.7).map((option) => [option.key, rng.pick(option.choices?.map((choice) => choice.id) ?? OPTIONS[option.kind]!)]);
    return without({ module: info.id, params: maybe(rng, 0.9, () => Object.fromEntries([...numbers, ...options])), bypass });
  }
  const params = rng.pick([
    () => ["effect.look", without({ look: rng.pick([...LOOKS.map((look) => look.id), "nothing"]), intensity: maybe(rng, 0.5, () => rng.decimal(0, 1)) })],
    () => ["effect.look", { look: "film", label: "Mine" }],
    () => ["effect.color", Object.fromEntries(rng.some(ADJUST_KEYS, 0.4).map((key) => [key, rng.decimal(-1, 1)]))],
    () => ["effect.shader", without({ shader: "shaders/a.wgsl", name: maybe(rng, 0.5, () => "Ripple") })],
  ])();
  return without({ module: params[0], params: params[1], bypass });
}

const clipEffects = (rng: Random) => Array.from({ length: rng.int(0, 3) }, () => clipEffect(rng));

const decibels = (rng: Random) => rng.pick([0, rng.decimal(-24, 24, 2)]);

function trackEffect(rng: Random, project: Project): Json {
  const params: Readonly<Record<string, () => Json>> = {
    "audio.eq": () =>
      some(rng, 0.4, {
        lowCutHz: () => rng.int(10, 2000),
        lowGainDb: () => decibels(rng),
        midGainDb: () => decibels(rng),
        midHz: () => rng.int(100, 9000),
        highGainDb: () => decibels(rng),
        highCutHz: () => rng.int(900, 20000),
      }),
    "audio.compressor": () =>
      some(rng, 0.6, { thresholdDb: () => rng.decimal(-60, 0), ratio: () => rng.decimal(1, 20), makeupDb: () => rng.decimal(0, 24) }),
    "audio.voice-enhance": () => some(rng, 0.7, { amount: () => rng.decimal(0, 1, 3) }),
    "audio.denoise": () => some(rng, 0.7, { amount: () => rng.decimal(0, 1, 3) }),
    "audio.duck": () => ({ under: rng.some(project.tracks, 0.4).map((track) => track.id), ...some(rng, 0.6, { amountDb: () => rng.decimal(-40, 0) }) }),
    "audio.limiter": () => some(rng, 0.6, { ceilingDb: () => rng.decimal(-12, 0) }),
  };
  const module = rng.pick(Object.keys(params));
  return without({ module, params: maybe(rng, 0.9, params[module]!), bypass: maybe(rng, 0.2, () => true) });
}

const effects = (rng: Random, project: Project) => Array.from({ length: rng.int(0, 3) }, () => trackEffect(rng, project));

const mixer = (rng: Random, project: Project) =>
  some(rng, 0.45, {
    gainDb: () => rng.pick(LEVELS.filter((level) => level !== null)),
    pan: () => rng.pick([0, rng.decimal(-1, 1, 3)]),
    mute: () => rng.chance(0.5),
    solo: () => rng.chance(0.5),
    effects: () => effects(rng, project),
  });

const master = (rng: Random, project: Project) =>
  some(rng, 0.5, {
    gainDb: () => rng.pick(LEVELS.filter((level) => level !== null)),
    loudness: () => ({ targetLufs: rng.pick([-14, -16, -23, -9.5]) }),
    effects: () => effects(rng, project),
  });

const keys = (rng: Random) => rng.pick([[], parts.boxKeys(rng, 90), [{ frame: 4, maskX: 3 }, { frame: 9, opacity: 0.5 }]]);

function captionFields(rng: Random): Json {
  const words = Array.from({ length: rng.int(0, 3) }, () => rng.int(0, 40));
  return some(rng, 0.3, {
    edits: () => words.map((word) => ({ word, text: rng.pick(["", "Hi", "a longer correction than what fits here"]) })),
    breaks: () => words,
    mode: () => rng.pick(["line", "word", "karaoke", null]),
    lines: () => rng.pick([null, { maxChars: 20 }, { maxChars: 20, pause: 0.5 }]),
    hideFillers: () => rng.pick([true, false, null]),
    words: () => parts.spokenWords(rng, 2),
    start: () => rng.int(0, 90),
    duration: () => rng.int(1, 300),
    coversMain: () => rng.pick([true, null]),
  });
}

const PROPS = [{}, { color: "#123456" }, { color: "#123456", to: "accent" }, { label: "A name\non two lines", count: 3 }, { text: "y".repeat(50), shown: true }, { size: 4 }];

const itemFields = (rng: Random): Json =>
  some(rng, 0.09, {
    text: () => rng.pick([...parts.TEXTS, "one\ntwo", "z".repeat(61)]),
    style: () => style(rng),
    transform: () => rng.pick([null, transform(rng)]),
    keys: () => rng.pick([null, keys(rng)]),
    effects: () => rng.pick([null, clipEffects(rng)]),
    loop: () => rng.pick([true, null]),
    hold: () => rng.pick([true, null]),
    speedKeys: () => rng.pick([null, parts.speedKeys(rng, 90)]),
    reverse: () => rng.pick([true, null]),
    animation: () => rng.pick([null, animation(rng)]),
    props: () => rng.pick(PROPS),
    name: () => "Renamed",
    gap: () => rng.pick([0, 12, null]),
    in: () => 12,
  });

const soundFields = (rng: Random): Json =>
  some(rng, 0.5, {
    gainDb: () => rng.pick(LEVELS),
    fadeIn: () => rng.pick([0, 12, null]),
    fadeOut: () => rng.pick([0, 33, null]),
    gainKeys: () => rng.pick([null, parts.gainKeys(rng, 90)]),
  });

function newItem(rng: Random, id: string): Json {
  const component = rng.pick([...COMPONENTS.map((component) => component.id), "component.solid", "component.solid", "component.other"]);
  return rng.pick<Json>([
    { id, type: "component", component, props: rng.pick(PROPS), duration: 9 },
    { id, type: "component", component: "component.solid", duration: 9 },
    { id, type: "graphic", src: "graphics/new.html", duration: 9 },
    { id, type: "captions", source: "cam", duration: 9, ...captionFields(rng) },
  ]);
}

const projectFields = (rng: Random, project: Project): Json =>
  rng.pick<Json>([
    { master: rng.pick([null, master(rng, project)]) },
    { master: master(rng, project) },
    { sections: rng.pick([null, [], [{ id: "a", start: 4, end: 90, state: "redo" }], [{ id: "a", start: 4, end: 9, state: "locked" }, { id: "b", start: 9, end: 12, state: "redo" }]]) },
    { checks: rng.pick([null, {}, { disabled: [] }, { disabled: ["text-size", "gap"] }]) },
    { motionBlur: rng.pick([null, some(rng, 0.6, { on: () => rng.pick([true, false, null]), samples: () => rng.pick([8, null]), shutter: () => rng.pick([180, 172.5, null]) })]) },
    { reviewNotes: [] },
    { name: "Film", theme: null },
  ]);

const labelled = (item: Item | undefined) => item?.id ?? "nobody";

/** An op of a kind that has words of its own, on anything a project holds. */
function tellingOp(rng: Random, project: Project): Json {
  const track = rng.pick(project.tracks);
  const items = project.tracks.flatMap((each) => each.items);
  const captions = items.filter((item) => item.type === "captions");
  const item = labelled(items.length ? rng.pick(items) : undefined);
  const update = (id: string, set: Json) => ({ op: "update_item", item: id, set });
  return rng.weighted<() => Json>([
    [8, () => update(item, itemFields(rng))],
    [3, () => update(item, { effects: clipEffects(rng) })],
    [3, () => update(item, soundFields(rng))],
    [4, () => update(labelled(captions.length ? rng.pick(captions) : undefined), captionFields(rng))],
    [2, () => ({ op: "insert_item", track: track.id, item: newItem(rng, "new") })],
    [5, () => ({ op: "update_track", track: track.id, set: { mixer: rng.chance(0.1) ? null : mixer(rng, project) } })],
    [1, () => ({ op: "update_track", track: track.id, set: rng.pick([{ hidden: true }, { hidden: null }, { locked: true }, { locked: false }, { name: "A", hidden: true }]) })],
    [5, () => ({ op: "update_project", set: projectFields(rng, project) })],
  ])();
}

/** Ops to describe, each with what its author called the edit. */
export function describedOps(rng: Random, project: Project, count: number): Array<{ op: Op; hint?: string }> {
  const writer = new EditWriter(rng, "told");
  const written = Array.from({ length: count }, () => (rng.chance(0.75) ? tellingOp(rng, project) : (writer.ops(project)[0] as Json)));
  return written.map((op) => without({ op, hint: maybe(rng, 0.5, () => rng.pick(HINTS)) }) as { op: Op; hint?: string });
}
