import type { Item, Project, Track } from "../../../packages/core/src/timeline/types.ts";
import type { MediaId } from "./reference-media.ts";

const LENGTH = 60;
const CANVAS = { width: 1920, height: 1080, fps: 30 } as const;

export interface FrameCase {
  readonly name: string;
  readonly frame: number;
  readonly uses: ReadonlyArray<MediaId>;
  readonly project: Omit<Project, "media">;
}
export interface MixCase {
  readonly name: string;
  readonly uses: ReadonlyArray<MediaId>;
  readonly project: Omit<Project, "media">;
  readonly loudness: "off" | "normal";
}

const project = (name: string, tracks: ReadonlyArray<Track>, more: Partial<Project> = {}) => ({
  format: "uncut/0",
  name,
  canvas: { ...CANVAS, background: "#20242c" },
  textLooks: 1,
  tracks,
  ...more,
});
const main = (items: ReadonlyArray<Item>): Track => ({ id: "main", kind: "video", role: "main", name: "Main", items });
const over = (items: ReadonlyArray<Item>, kind: "video" | "text" = "video"): Track => ({ id: "over", kind, name: "Over", items });
const clip = (media: MediaId, more: Partial<Item> = {}): Item => ({ id: "clip", type: "clip", media, in: 0, duration: LENGTH, ...more });
const ground = (duration = LENGTH): Item => ({
  id: "ground",
  type: "component",
  component: "component.solid",
  duration,
  props: { color: "#1b3a57", to: "#5a2a4d", angle: 135 },
});

const video = (name: string, media: MediaId, frame: number, more: Partial<Item> = {}): FrameCase => ({
  name: `video-${name}`,
  frame,
  uses: [media],
  project: project(name, [main([clip(media, more)])]),
});

const text = (preset: string, content: string, more: Partial<Item> = {}, frame = 40): FrameCase => ({
  name: `text-${preset}${more.animation ? "-animated" : ""}`,
  frame,
  uses: [],
  project: project(preset, [
    over([{ id: "text", type: "text", start: 0, duration: LENGTH, text: content, style: { preset: `text.${preset}` }, ...more }], "text"),
    main([ground()]),
  ]),
});

const transition = (module: string): FrameCase => ({
  name: `transition-${module}`,
  frame: 47,
  uses: ["pattern", "colours"],
  project: project(module, [
    main([
      clip("pattern", { id: "before", in: 60, duration: 50 }),
      clip("colours", { id: "after", in: 60, duration: 50, transitionIn: { module: `transition.${module}`, duration: 20 } }),
    ]),
  ]),
});

const effect = (module: string, params: Record<string, unknown> = {}, media: MediaId = "colours"): FrameCase => ({
  name: `effect-${module}`,
  frame: 20,
  uses: ["pattern", media],
  project: project(module, [over([clip(media, { id: "effected", start: 0, effects: [{ module: `effect.${module}`, params }] })]), main([clip("pattern")])]),
});

const component = (module: string, props: Record<string, unknown>, transform: Item["transform"], uses: ReadonlyArray<MediaId> = []): FrameCase => ({
  name: `component-${module}`,
  frame: 45,
  uses,
  project: project(module, [
    over([{ id: "component", type: "component", component: `component.${module}`, start: 0, duration: LENGTH, props, transform }]),
    main([ground()]),
  ]),
});

export const FRAME_CASES: ReadonlyArray<FrameCase> = [
  video("plain", "pattern", 30),
  video("contain", "square", 30),
  video("cover-rounded", "pattern", 30, { transform: { x: 200, y: 140, w: 900, h: 800, fit: "cover", radius: 60 } }),
  video("half-opacity", "colours", 30, { transform: { x: 300, y: 200, w: 1200, h: 675, opacity: 0.5 } }),
  video("spring-keys", "portrait", 14, {
    transform: { x: 100, y: 60, w: 540, h: 960 },
    keys: [
      { frame: 0, x: 100, scale: 0.6, opacity: 0.2, ease: "spring" },
      { frame: 24, x: 1200, scale: 1, opacity: 1 },
    ],
  }),
  video("speed", "pattern", 37, { in: 45, speed: 1.5 }),
  video("speed-ramp", "pattern", 37, {
    in: 30,
    speedKeys: [
      { frame: 0, speed: 0.5, ease: "inOut" },
      { frame: 59, speed: 3 },
    ],
  }),
  video("hlg", "hlg", 30),
  video("pq", "pq", 30),
  video("pq-mastered", "pq-mastered", 30),

  text("title", "Launch day is [[here]]"),
  text("big-title", "BIG IDEAS"),
  text("lower-third", "Ada Lovelace"),
  text("kicker-title", "Zażółć gęślą jaźń"),
  text("quote", "Simple things should be simple, complex things should be possible."),
  text("highlight", "Mark the [[words]] that matter"),
  text("outline", "Outline", { transform: { x: 500, y: 420, rotate: -12 } }),
  text("boxed-label", "New in version 2"),
  text("title", "Typing one letter at a time", { animation: { in: { module: "move.typewriter", duration: 40 } } }, 22),
  text("header", "Words rise in turn", { animation: { in: { module: "move.word-by-word", duration: 40, params: { style: "rise" } } } }, 18),

  ...["crossfade", "dip-to-black", "wipe", "push-left", "zoom", "iris", "clock"].map(transition),

  effect("color", { exposure: 0.4, contrast: 0.25, saturation: 0.3, temperature: 0.2 }),
  effect("look", { look: "teal-orange", intensity: 0.8 }),
  effect("blur", { amount: 14 }),
  effect("vignette", { amount: 0.8, size: 0.4 }),
  effect("glow", { amount: 0.7, threshold: 0.5, radius: 24 }),
  effect("chroma-key", { color: "#00ff00" }, "green"),
  effect("mask", { shape: "ellipse", x: 400, y: 200, w: 1000, h: 700, feather: 60 }),
  effect("pixelate", { size: 32 }),

  component("lower-third", { name: "Grace Hopper", title: "Rear admiral, compiler pioneer" }, { x: 96, y: 800, w: 900, h: 180 }),
  component(
    "chart",
    {
      bars: [
        { label: "Before", value: 78 },
        { label: "After", value: 21, accent: true },
      ],
      unit: " s",
    },
    { x: 260, y: 240, w: 1400, h: 600 },
  ),
  component("code-block", { file: "main.rs", code: 'fn main() {\n    println!("Hello, film");\n}' }, { x: 360, y: 260, w: 1200, h: 520 }),
  component(
    "terminal",
    { title: "zsh", lines: [{ text: "cargo run --release", kind: "input" }, { text: "Finished in 2.1 s" }] },
    { x: 360, y: 240, w: 1200, h: 600 },
  ),
  component(
    "steps",
    { title: "How it works", steps: [{ text: "Record" }, { text: "Cut" }, { text: "Ship", detail: "in one take" }] },
    { x: 460, y: 180, w: 1000, h: 720 },
  ),
  component("callout", { label: "Press here", arrow: "left" }, { x: 700, y: 440, w: 520, h: 160 }),
  component("end-card", { logo: { media: "still" }, title: "Try it [[today]]", url: "example.com" }, { x: 0, y: 0, w: 1920, h: 1080 }, ["still"]),
];

const MIX_FRAMES = 180;
const sound = (name: string, media: MediaId, more: Partial<Item> = {}): Item => ({
  id: `${name}-item`,
  type: "audio",
  media,
  in: 0,
  start: 0,
  duration: MIX_FRAMES,
  ...more,
});
const audioTrack = (name: string, items: ReadonlyArray<Item>, mixer?: Track["mixer"]): Track => ({
  id: `${name}-track`,
  kind: "audio",
  name,
  items,
  ...(mixer ? { mixer } : {}),
});
const mix = (
  name: string,
  uses: ReadonlyArray<MediaId>,
  tracks: ReadonlyArray<Track>,
  more: Partial<Project> = {},
  loudness: MixCase["loudness"] = "off",
): MixCase => ({
  name,
  uses,
  loudness,
  project: project(name, [main([ground(MIX_FRAMES)]), ...tracks], more),
});

export const MIX_CASES: ReadonlyArray<MixCase> = [
  mix(
    "gain-fades-pan",
    ["music", "speech"],
    [
      audioTrack("music", [sound("music", "music", { gainDb: -6, fadeIn: 45, fadeOut: 60 })], { pan: -0.5 }),
      audioTrack("voice", [sound("voice", "speech", { start: 30, duration: 120, gainDb: 3 })], { gainDb: -3, pan: 0.4 }),
    ],
  ),
  mix(
    "gain-keys-speed",
    ["sweep", "music"],
    [
      audioTrack("sweep", [
        sound("sweep", "sweep", {
          speed: 1.5,
          gainKeys: [
            { frame: 0, db: -30 },
            { frame: 90, db: 0 },
            { frame: 179, db: -12 },
          ],
        }),
      ]),
      audioTrack("music", [sound("music", "music", { speed: 0.8, keepPitch: false, gainDb: -10 })]),
    ],
  ),
  mix(
    "eq-compressor",
    ["sweep", "loud"],
    [
      audioTrack("sweep", [sound("sweep", "sweep")], {
        effects: [{ module: "audio.eq", params: { lowCutHz: 120, midGainDb: 9, midHz: 1200, midQ: 1.4, highGainDb: -8, highHz: 5000 } }],
      }),
      audioTrack("loud", [sound("loud", "loud", { gainDb: -8 })], { effects: [{ module: "audio.compressor", params: { thresholdDb: -24, ratio: 6 } }] }),
    ],
  ),
  mix(
    "ducking",
    ["music", "speech"],
    [
      audioTrack("voice", [sound("voice", "speech")]),
      audioTrack("music", [sound("music", "music")], { effects: [{ module: "audio.duck", params: { under: ["voice-track"], amountDb: -12 } }] }),
    ],
  ),
  mix("limiter-master", ["loud", "music"], [audioTrack("loud", [sound("loud", "loud", { gainDb: 6 })]), audioTrack("music", [sound("music", "music")])], {
    master: { gainDb: 3, effects: [{ module: "audio.limiter", params: { ceilingDb: -3 } }] },
  }),
  mix(
    "loudness-normal",
    ["music", "speech"],
    [audioTrack("voice", [sound("voice", "speech", { gainDb: -12 })]), audioTrack("music", [sound("music", "music", { gainDb: -20 })])],
    {},
    "normal",
  ),
];
