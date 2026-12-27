import type { Item, Project, ProjectLut, Track } from "../../../packages/core/src/timeline/types.ts";
import { type AdjustKey, EFFECTS, LOOKS, NO_ADJUST } from "../../../packages/core/src/visual/fx/defs.ts";
import { parseCube } from "../../../packages/core/src/visual/fx/cube.ts";
import { BLEND_MODES } from "../../../packages/core/src/visual/fx/matte.ts";
import type { MediaId } from "./reference-media.ts";

/** Films whose frames show every transition, effect, look, mask, blend mode and move once or more. */

export interface Shot {
  readonly name: string;
  readonly frame: number;
  readonly rule: "transition" | "effect" | "text";
}
export interface EffectFilm {
  readonly name: string;
  readonly uses: ReadonlyArray<MediaId>;
  readonly project: Omit<Project, "media">;
  /** The shorter side of the export, when it isn't that of the canvas. */
  readonly shortSide?: number;
  readonly shots: ReadonlyArray<Shot>;
}

const SMALL = { width: 1280, height: 720 };
const LARGE = { width: 1920, height: 1080 };
type CanvasSize = typeof SMALL;

const VIDEO_FRAMES = 200;
const LOOK_LENGTH = 6;
const LOOK_MOMENT = 3;
const CUT = 40;
const TRANSITION = 20;
const MOVE_LENGTH = 40;

type Effect = NonNullable<Item["effects"]>[number];
const effect = (id: string, params: Record<string, unknown> = {}): Effect => ({ module: `effect.${id}`, params });

const film = (name: string, canvas: CanvasSize, tracks: ReadonlyArray<Track>, shots: ReadonlyArray<Shot>, more: Partial<EffectFilm> = {}): EffectFilm => ({
  name,
  uses: [...new Set(tracks.flatMap((track) => track.items).flatMap((item) => (item.media ? [item.media as MediaId] : [])))],
  project: { format: "uncut/0", name, canvas: { ...canvas, fps: 30, background: "#20242c" }, textLooks: 1, tracks },
  shots,
  ...more,
});
const main = (items: ReadonlyArray<Item>): Track => ({ id: "main", kind: "video", role: "main", name: "Main", items });
const over = (items: ReadonlyArray<Item>, kind: Track["kind"] = "video"): Track => ({ id: "over", kind, name: "Over", items });
const solidGround = (duration: number): Item => ({
  id: "ground",
  type: "component",
  component: "component.solid",
  duration,
  props: { color: "#1b3a57", to: "#5a2a4d", angle: 135 },
});
/** Footage under everything, repeated for as long as it takes. */
const filmedGround = (media: MediaId, duration: number): ReadonlyArray<Item> =>
  Array.from({ length: Math.ceil(duration / VIDEO_FRAMES) }, (_, index) => ({
    id: `ground-${index}`,
    type: "clip",
    media,
    in: 0,
    duration: Math.min(VIDEO_FRAMES, duration - index * VIDEO_FRAMES),
  }));

const TRANSITIONS = [
  ...["crossfade", "dip-to-black", "dip-to-white", "flash", "blur", "zoom", "zoom-out", "wipe", "wipe-left", "wipe-up", "wipe-down"],
  ...["iris", "circle-close", "split", "split-horizontal", "box", "diamond", "diagonal", "clock", "blinds"],
  ...["push-left", "push-right", "push-up", "push-down", "slide-left", "slide-right", "slide-up", "slide-down"],
];
const MOMENTS = [
  ["early", -6],
  ["middle", 0],
  ["late", 6],
] as const;

const arriving = (module: string): Partial<Item> => ({ transitionIn: { module: `transition.${module}`, duration: TRANSITION } });
const transitionShots = (names: ReadonlyArray<string>, moments: ReadonlyArray<readonly [string, number]>, prefix = "") =>
  names.flatMap((name, index) =>
    moments.map(([moment, offset]): Shot => ({ name: `transition-${prefix}${name}-${moment}`, frame: (index + 1) * CUT + offset, rule: "transition" })),
  );

function transitions(name: string, modules: ReadonlyArray<string>, media: readonly [MediaId, MediaId], canvas = SMALL, more: Partial<EffectFilm> = {}, prefix = "") {
  const items = ["", ...modules].map(
    (module, index): Item => ({ id: `clip-${index}`, type: "clip", media: media[index % 2]!, in: 60, duration: CUT, ...(module ? arriving(module) : {}) }),
  );
  return film(name, canvas, [main(items)], transitionShots(modules, prefix ? [MOMENTS[0]] : MOMENTS, prefix), more);
}

/** Transitions between clips in boxes and components, over the canvas's own colour. */
function boxedTransitions(): EffectFilm {
  const clip = (media: MediaId, more: Partial<Item> = {}): Partial<Item> => ({
    type: "clip",
    media,
    in: 60,
    transform: { x: 200, y: 90, w: 800, h: 500, radius: 60, fit: "cover" },
    ...more,
  });
  const card: Partial<Item> = {
    type: "component",
    component: "component.lower-third",
    props: { name: "Grace Hopper", title: "Rear admiral" },
    transform: { x: 200, y: 250, w: 800, h: 200 },
  };
  const bar: Partial<Item> = {
    type: "component",
    component: "component.progress-bar",
    props: { value: 80, animate: false, color: "accent", radius: 20 },
    transform: { x: 200, y: 330, w: 800, h: 60 },
  };
  const treated = clip("pattern", { effects: [effect("vignette", { amount: 1 }), effect("mask", { shape: "ellipse" }), effect("look", { look: "noir" })] });
  const kinds: ReadonlyArray<readonly [string, string, Partial<Item>]> = [
    ["start", "", clip("colours")],
    ["crossfade", "crossfade", clip("portrait")],
    ["blur", "blur", clip("colours")],
    ["zoom", "zoom", clip("portrait")],
    ["zoom-out", "zoom-out", clip("colours")],
    ["iris", "iris", clip("portrait")],
    ["push-left", "push-left", clip("colours")],
    ["flash", "flash", clip("portrait")],
    ["card-push-up", "push-up", card],
    ["card-diagonal", "diagonal", clip("colours")],
    ["bar-blur", "blur", bar],
    ["bar-zoom-out", "zoom-out", clip("colours")],
    ["treated-blur", "blur", treated],
    ["treated-clock", "clock", clip("portrait")],
    ["treated-zoom", "zoom", treated],
    ["treated-slide-up", "slide-up", clip("colours")],
  ];
  const items = kinds.map(([id, module, item]) => ({ id, duration: CUT, ...item, ...(module ? arriving(module) : {}) }) as Item);
  const names = kinds.slice(1).map(([name]) => name);
  return film("transitions-boxed", SMALL, [main(items)], transitionShots(names, [MOMENTS[0]], "boxed-"));
}

/** Their next frame is a case too: the picture they are made of is kept, and must not outlive its frame. */
const KEPT_BETWEEN_FRAMES: ReadonlySet<string> = new Set(["blur", "pixelate", "stack-eight"]);

interface Look {
  readonly name: string;
  readonly item: Partial<Item>;
}
const INSET = { x: 160, y: 90, w: 960, h: 540 } as const;
const look = (name: string, media: MediaId, effects: ReadonlyArray<Effect>, more: Partial<Item> = {}): Look => ({
  name,
  item: { media, effects, transform: INSET, ...more },
});

function looks(name: string, ground: MediaId | undefined, entries: ReadonlyArray<Look>, canvas = SMALL, more: Partial<EffectFilm> = {}): EffectFilm {
  const items = entries.map(({ name: id, item }, index): Item => ({ id, type: "clip", in: 20, start: index * LOOK_LENGTH, duration: LOOK_LENGTH, ...item }));
  const length = entries.length * LOOK_LENGTH;
  const beneath = ground ? filmedGround(ground, length) : [solidGround(length)];
  const shots = entries.flatMap(({ name: id }, index): ReadonlyArray<Shot> => {
    const shot: Shot = { name: `effect-${id}`, frame: index * LOOK_LENGTH + LOOK_MOMENT, rule: "effect" };
    return KEPT_BETWEEN_FRAMES.has(id) ? [shot, { ...shot, name: `${shot.name}-next`, frame: shot.frame + 1 }] : [shot];
  });
  return film(name, canvas, [over(items), main(beneath)], shots, more);
}

const MEDIA_OF: Readonly<Record<string, MediaId>> = { "effect.glow": "colours", "effect.posterize": "pattern", "effect.invert": "colours", "effect.blur": "pattern" };
const DRAWN_ALONE = EFFECTS.filter((info) => info.group !== "composite" && info.id !== "effect.face-blur");

/** Every effect as it comes, and with all its sliders at one end and at the other. */
const alone: ReadonlyArray<Look> = DRAWN_ALONE.flatMap((info) => {
  const id = info.id.replace("effect.", "");
  const media = MEDIA_OF[info.id] ?? "pattern";
  const sliders = (end: "min" | "max") => Object.fromEntries(info.params.map((param) => [param.key, param[end]]));
  if (info.params.length === 0) return [look(id, media, [effect(id)])];
  return [look(id, media, [effect(id)]), look(`${id}-least`, media, [effect(id, sliders("min"))]), look(`${id}-most`, media, [effect(id, sliders("max"))])];
});

const BLOCKS_CUBE = ["LUT_3D_SIZE 2", "1 0 0", "0 1 0", "0 0 1", "1 1 0", "0 1 1", "1 0 1", "1 1 1", "0.1 0.1 0.1"].join("\n");
const CURVE_CUBE = ["LUT_1D_SIZE 3", "0.2 0 0", "0.4 0.7 0.5", "1 1 0.7"].join("\n");
const lut = (text: string, name: string): ProjectLut => {
  const parsed = parseCube(text, name);
  if ("problem" in parsed) throw new Error(parsed.problem);
  return parsed;
};
const LUTS = [lut(BLOCKS_CUBE, "Blocks.cube"), lut(CURVE_CUBE, "Curve.cube")];

const FULL: Partial<Item> = { transform: undefined };
const graded = (name: string, ...effects: ReadonlyArray<Effect>) => look(name, "colours", effects, FULL);
const grades: ReadonlyArray<Look> = [
  ...LOOKS.map((entry) => graded(`look-${entry.id}`, effect("look", { look: entry.id }))),
  graded("look-half", effect("look", { look: "noir", intensity: 0.5 })),
  ...(Object.keys(NO_ADJUST) as ReadonlyArray<AdjustKey>).flatMap((slider) => [
    graded(`color-${slider}-most`, effect("color", { [slider]: 1 })),
    graded(`color-${slider}-least`, effect("color", { [slider]: -1 })),
  ]),
  graded("lut-3d", effect("look", { look: LUTS[0]!.id })),
  graded("lut-1d", effect("look", { look: LUTS[1]!.id, intensity: 0.7 })),
  graded("lut-and-color", effect("look", { look: LUTS[1]!.id }), effect("color", { contrast: 0.4, saturation: -0.5 }), effect("invert")),
];

const mask = (params: Record<string, unknown>) => effect("mask", params);
const key = (params: Record<string, unknown> = {}) => effect("chroma-key", params);
const composites: ReadonlyArray<Look> = [
  ...BLEND_MODES.map(({ id }) => look(`blend-${id}`, "colours", [effect("blend", { mode: id })])),
  ...BLEND_MODES.filter(({ id }) => id !== "normal").map(({ id }) =>
    look(`blend-${id}-faded`, "colours", [effect("blend", { mode: id })], { transform: { ...INSET, radius: 80, opacity: 0.55 } }),
  ),
  look("blend-through-mask", "colours", [effect("blend", { mode: "overlay" }), mask({ shape: "ellipse", feather: 120 }), effect("vignette", { amount: 1 })]),
  look("mask-rectangle", "colours", [mask({ x: 100, y: 60, w: 600, h: 300 })]),
  look("mask-rounded", "colours", [mask({ x: 100, y: 60, w: 600, h: 300, radius: 90 })]),
  look("mask-soft", "colours", [mask({ x: 160, y: 120, w: 600, h: 300, radius: 60, feather: 80 })]),
  look("mask-ellipse", "colours", [mask({ shape: "ellipse" })]),
  look("mask-ellipse-soft", "colours", [mask({ shape: "ellipse", x: 200, y: 60, w: 500, h: 420, feather: 70 })]),
  look("mask-inverted", "colours", [mask({ shape: "ellipse", x: 200, y: 60, w: 500, h: 420, feather: 20, invert: true })]),
  look("mask-keyed", "colours", [mask({ w: 300, h: 300 })], {
    keys: [
      { frame: 0, maskX: 0, maskY: 0, maskW: 200, ease: "linear" },
      { frame: 5, maskX: 500, maskY: 200, maskW: 400 },
    ],
  }),
  look("mask-in-moving-box", "colours", [mask({ shape: "ellipse", feather: 30 })], {
    keys: [
      { frame: 0, x: 100, w: 700, ease: "linear" },
      { frame: 5, x: 300, w: 1100 },
    ],
  }),
  look("chroma-key", "green", [key()]),
  look("chroma-key-least", "green", [key({ tolerance: 0.05, softness: 0.01, spill: 0 })]),
  look("chroma-key-no-tolerance", "green", [key({ tolerance: 0, softness: 0.4, spill: 0 })]),
  look("chroma-key-most", "green", [key({ tolerance: 1, softness: 1, spill: 1 })]),
  look("chroma-key-spill", "colours", [key({ color: "#10e020", tolerance: 0.1, softness: 0.4, spill: 1 })]),
  look("chroma-key-blue", "colours", [key({ color: "#1030f0", tolerance: 0.2, softness: 0.3, spill: 1 })]),
  look("chroma-key-red", "colours", [key({ color: "#e02010", tolerance: 0.2, softness: 0.3, spill: 1 })]),
  look("chroma-key-dressed", "green", [key(), effect("look", { look: "warm" }), effect("blur", { amount: 6 }), effect("vignette")]),
  look("chroma-key-sharp", "green", [key(), effect("sharpen", { amount: 2 }), effect("rgb-split", { amount: 12 })]),
  look("chroma-key-glow", "green", [key(), effect("glow", { amount: 1, threshold: 0.3 }), effect("pixelate", { size: 24 })]),
];

const EIGHT = [
  effect("sharpen", { amount: 1 }),
  effect("look", { look: "cinematic" }),
  effect("glow", { amount: 0.6, threshold: 0.5, radius: 20 }),
  effect("rgb-split", { amount: 8 }),
  effect("vignette", { amount: 0.6 }),
  effect("grain", { amount: 0.4 }),
  effect("shake", { amount: 20 }),
  effect("letterbox", { ratio: 2.2 }),
];
const ALL_AT_ONCE = [...EIGHT, effect("pixelate", { size: 4 }), effect("posterize", { levels: 5 }), effect("mirror"), effect("blur", { amount: 2 })];
const TINT = {
  module: "effect.shader",
  params: {
    shader: "project.tint",
    name: "Tint",
    wgsl: "struct Params { much: f32, tint: vec3f }\nfn effect(uv: vec2f, t: f32, size: vec2f, p: Params) -> vec4f {\n  let own = frame(uv + vec2f(0.02 * sin(uv.y * 20.0 + t), 0.0));\n  return vec4f(mix(own.rgb, p.tint, p.much * uv.x), own.a);\n}",
    fields: [
      { key: "much", label: "Much", type: "number", min: 0, max: 1, default: 0.5 },
      { key: "tint", label: "Tint", type: "color", default: "#ff8800" },
    ],
    values: { much: 0.6 },
  },
} as Effect;
const ZOOMED: Partial<Item> = { keys: [{ frame: 0, scale: 1.6 }], transform: { ...INSET, radius: 50 } };
const COVERING: Partial<Item> = { transform: { x: 300, y: 60, w: 500, h: 600, fit: "cover" } };

/** Effects together, and on pictures that are zoomed, cut, rounded, turned over or fading. */
const together: ReadonlyArray<Look> = [
  look("stack-eight", "pattern", EIGHT),
  look("stack-full", "colours", EIGHT, FULL),
  look("stack-all", "pattern", ALL_AT_ONCE),
  look("stack-rounded", "pattern", EIGHT, { transform: { ...INSET, radius: 80, opacity: 0.7 } }),
  look("zoomed-blur", "pattern", [effect("blur", { amount: 10 })], ZOOMED),
  look("zoomed-pixelate", "pattern", [effect("pixelate", { size: 20 })], ZOOMED),
  look("zoomed-sharpen", "pattern", [effect("sharpen", { amount: 1.5 })], ZOOMED),
  look("zoomed-look", "pattern", [effect("look", { look: "golden" }), effect("posterize", { levels: 5 })], ZOOMED),
  look("zoomed-stack", "colours", EIGHT, ZOOMED),
  look("covering-stack", "colours", [...EIGHT, mask({ shape: "ellipse", feather: 40 })], COVERING),
  look("covering-mirror", "colours", [effect("mirror"), effect("vignette", { amount: 0.9, size: 0.2 })], COVERING),
  look("mirror-shake", "pattern", [effect("mirror"), effect("shake", { amount: 40 })]),
  look("pulse-blur", "pattern", [effect("zoom-pulse", { amount: 0.4, period: 0.5 }), effect("blur", { amount: 5 })]),
  look("still-glow", "still", [effect("glow", { amount: 1, threshold: 0.4, radius: 30 }), effect("vignette")]),
  look("portrait-letterbox", "portrait", [effect("letterbox", { ratio: 2.39 }), effect("grain", { amount: 1 })]),
  look("shader", "colours", [TINT]),
  look("shader-stack", "colours", [TINT, ...EIGHT]),
  look("faded", "pattern", [effect("blur", { amount: 6 }), effect("vignette", { amount: 1 }), effect("letterbox")], {
    animation: { in: { module: "move.fade", duration: 6 } },
  }),
];

const OVERLAY_LOOKS: ReadonlyArray<ReadonlyArray<Effect>> = [
  [effect("blur", { amount: 8 }), effect("look", { look: "warm" })],
  [effect("glow", { amount: 0.8, threshold: 0.4 }), effect("vignette")],
  [effect("look", { look: "noir" }), effect("grain", { amount: 0.5 })],
  [effect("sharpen", { amount: 1 }), effect("rgb-split", { amount: 6 })],
  [effect("pixelate", { size: 12 }), effect("posterize", { levels: 5 })],
];

/** Twenty clips with two effects each at the same time, five beside each other. */
function overlays(): EffectFilm {
  const items = Array.from({ length: 20 }, (_, index): Item => {
    const place = { x: 20 + (index % 5) * 250, y: 15 + Math.floor(index / 5) * 176, w: 240, h: 160, radius: 20, fit: "cover" } as const;
    return { id: `clip-${index}`, type: "clip", media: "colours", in: 20, start: 0, duration: LOOK_LENGTH, transform: place, effects: OVERLAY_LOOKS[index % 5]! };
  });
  const above = items.map((item): Track => ({ ...over([item]), id: `over-${item.id}` }));
  const shots = [{ name: "effect-twenty-overlays", frame: LOOK_MOMENT, rule: "effect" }] as const;
  return film("effects-overlays", SMALL, [...above, main(filmedGround("pattern", LOOK_LENGTH))], shots);
}

/** Footage of other colours, as it is and through the kinds of effects that read it in their own way. */
const sources = (["bt601", "untagged"] as const).flatMap((media) => [
  look(`${media}-plain`, media, []),
  look(`${media}-look`, media, [effect("look", { look: "vivid" })]),
  look(`${media}-blur`, media, [effect("blur", { amount: 6 })]),
]);

const HDR_LOOKS: ReadonlyArray<readonly [string, ReadonlyArray<Effect>, Partial<Item>?]> = [
  ["look", [effect("look", { look: "teal-orange" }), effect("color", { exposure: 0.3 })]],
  ["blur", [effect("blur", { amount: 12 })]],
  ["glow", [effect("glow", { amount: 0.8, threshold: 0.4 })]],
  ["sharpen-split", [effect("sharpen", { amount: 1 }), effect("rgb-split", { amount: 10 })]],
  ["pixelate", [effect("pixelate", { size: 24 })]],
  ["shake", [effect("shake", { amount: 30 }), effect("vignette")]],
  ["blend", [effect("blend", { mode: "screen" })]],
  ["mask", [mask({ shape: "ellipse", feather: 50 })]],
  ["key", [key({ tolerance: 0.3 })]],
  ["shader", [TINT]],
  ["zoomed", [effect("blur", { amount: 6 })], ZOOMED],
];
/** Toned first and then made smaller, from the size of the file down. */
const HDR_SIZES: ReadonlyArray<readonly [string, number]> = [
  ["full", 1920],
  ["half", 960],
  ["quarter", 480],
];
const hdrSizes = (["hlg", "pq", "pq-mastered"] as const).flatMap((media) =>
  HDR_SIZES.map(([size, w]) => look(`${media}-${size}-size`, media, [], { transform: { x: 0, y: 0, w, h: (w * 9) / 16 } })),
);

const hdr = (["hlg", "pq-mastered"] as const).flatMap((media) => HDR_LOOKS.map(([name, effects, more]) => look(`${media}-${name}`, media, effects, more)));

/** Lengths are canvas pixels, so they shrink with the picture. */
const smaller: ReadonlyArray<Look> = (
  [
    ["blur", { amount: 20 }],
    ["sharpen", { amount: 1.5 }],
    ["glow", { amount: 1, threshold: 0.4, radius: 40 }],
    ["rgb-split", { amount: 15 }],
    ["pixelate", { size: 50 }],
    ["shake", { amount: 60 }],
    ["grain", { amount: 1 }],
    ["letterbox", { ratio: 2 }],
    ["mask", { x: 150, y: 90, w: 900, h: 500, radius: 100, feather: 40 }],
  ] as const
).map(([id, params]) => look(`smaller-${id}`, "pattern", [effect(id, params)], { transform: { x: 240, y: 135, w: 1440, h: 810 } }));

const MOVES = ["blur", "bounce", "fade", "pop", "rise", "scale", "slide-left", "typewriter", "wipe", "word-by-word", "zoom"];
const LOOPS = ["pulse", "wiggle"];

/** Every move of a text on its way in, on its way out, and those that never end. */
function moves(): EffectFilm {
  const words = { type: "text", text: "Moving [[words]] here", style: { preset: "text.title" }, duration: MOVE_LENGTH } as const;
  const both = MOVES.map((name): Partial<Item> => ({ animation: { in: { module: `move.${name}`, duration: 16 }, out: { module: `move.${name}`, duration: 16 } } }));
  const loops = LOOPS.map((name): Partial<Item> => ({ animation: { loop: { module: `move.${name}`, duration: 30 } } }));
  const items = [...both, ...loops].map((more, index): Item => ({ id: `text-${index}`, start: index * MOVE_LENGTH, ...words, ...more }));
  const shot = (name: string, index: number, at: number): Shot => ({ name: `move-${name}`, frame: index * MOVE_LENGTH + at, rule: "text" });
  const shots = [
    ...MOVES.flatMap((name, index) => [shot(`${name}-in`, index, 5), shot(`${name}-out`, index, 32)]),
    ...LOOPS.flatMap((name, index) => [shot(`${name}-early`, MOVES.length + index, 8), shot(`${name}-late`, MOVES.length + index, 21)]),
  ];
  return film("moves", LARGE, [over(items, "text"), main([solidGround(items.length * MOVE_LENGTH)])], shots);
}

const REVEALS = ["wipe", "iris", "clock", "blinds", "push-left", "zoom", "blur"];
const withLuts = (one: EffectFilm): EffectFilm => ({ ...one, project: { ...one.project, luts: LUTS } });

/** Pictures outside their rule, and why. */
export const OPEN: Readonly<Record<string, string>> = {
  "move-pop-in": "letters of 120 pixels are 0.04 px a side lighter than in Chromium",
  "transition-boxed-card-diagonal-early": "letters of a component stand on their line, but lie up to 0.2 px higher within it than in Chromium",
};

export const EFFECT_FILMS: ReadonlyArray<EffectFilm> = [
  transitions("transitions-1", TRANSITIONS.slice(0, 14), ["pattern", "colours"]),
  transitions("transitions-2", TRANSITIONS.slice(14), ["pattern", "colours"]),
  transitions("transitions-hdr", REVEALS, ["hlg", "pq-mastered"], SMALL, {}, "hdr-"),
  transitions("transitions-smaller", REVEALS, ["pattern", "colours"], LARGE, { shortSide: 540 }, "smaller-"),
  boxedTransitions(),
  looks("effects-alone", undefined, alone),
  withLuts(looks("effects-grades", undefined, grades)),
  looks("effects-composites", "pattern", composites),
  looks("effects-together", undefined, together),
  overlays(),
  looks("effects-sources", undefined, sources),
  looks("effects-hdr", "pattern", hdr),
  looks("effects-hdr-sizes", undefined, hdrSizes, LARGE),
  looks("effects-smaller", undefined, smaller, LARGE, { shortSide: 720 }),
  moves(),
];
