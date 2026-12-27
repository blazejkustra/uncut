import type { Item } from "../../../packages/core/src/timeline/types.ts";
import type { MediaId } from "./reference-media.ts";

/** One look of a component. Its pictures are taken at `frames` from its start. */
export interface ComponentCase {
  readonly name: string;
  readonly component: string;
  readonly props: Record<string, unknown>;
  /** Width and height in canvas pixels. It sits in the middle. */
  readonly size: readonly [number, number];
  readonly frames: ReadonlyArray<number>;
  readonly uses?: ReadonlyArray<MediaId>;
  readonly transform?: Item["transform"];
  readonly animation?: Item["animation"];
  readonly keys?: Item["keys"];
}

/** How long each look stays, in frames. */
export const LENGTH = 75;
const SETTLED = 70;

const look = (
  name: string,
  component: string,
  size: readonly [number, number],
  props: Record<string, unknown>,
  frames: ReadonlyArray<number>,
  more: Partial<ComponentCase> = {},
): ComponentCase => ({ name, component, size, props, frames: [...frames, SETTLED], ...more });

const shape = (kind: string, props: Record<string, unknown> = {}, size: readonly [number, number] = [600, 400]) =>
  look(`shape-${kind}`, "shape", size, { kind, fill: "accent", ...props }, []);
const lowerThird = (style: string) =>
  look(`lower-third-${style}`, "lower-third", [900, 200], { name: "Grace Hopper", title: "Rear admiral, compiler pioneer", style, accent: "#E6B84A", slide: 0.5 }, [5, 11]);
const callout = (arrow: string, size: readonly [number, number] = [560, 160]) =>
  look(`callout-${arrow}`, "callout", size, { label: "Look here", arrow, color: "accent", text: "#0A0A0B", pop: true }, [4, 9]);
const device = (name: string, size: readonly [number, number], props: Record<string, unknown> = {}) =>
  look(`device-frame-${name}`, "device-frame", size, { device: name, ...props }, []);
const follow = (style: string, platform: string) =>
  look(`follow-${style}`, "follow", [680, 140], { handle: "@uncut.films", label: "Follow", platform, style }, [6, 13]);
const button = (kind: string, props: Record<string, unknown> = {}) =>
  look(`social-button-${kind}`, "social-button", [460, 150], { kind, count: "128", color: "#2F80FF", pressAt: 1, cursor: true, ...props }, [4, 24, 34]);
const quote = (style: string) =>
  look(`quote-${style}`, "quote", [960, 440], { quote: "The best camera is the one you have with you.", author: "Chase Jarvis", role: "Photographer", style, accent: "accent" }, [6, 12]);
const price = (style: string) => look(`price-tag-${style}`, "price-tag", [460, 270], { price: "$29", was: "$49", label: "SALE", style, color: "#FF3B30", text: "#FFFFFF" }, [5, 14]);
const beforeAfter = (style: string, props: Record<string, unknown> = {}) =>
  look(`before-after-${style}`, "before-after", [1720, 900], { before: "Before", after: "After", style, color: "#3DDC84", divider: true, ...props }, [6, 12]);
const sticker = (name: string, props: Record<string, unknown>, frames: ReadonlyArray<number>, size: readonly [number, number] = [300, 300]) =>
  look(`sticker-${name}`, "sticker", size, props, frames);

const STEPS = [
  { text: "Pick a spot", detail: "Wide open, no crowds" },
  { text: "Fly the route", detail: "Low and slow at golden hour" },
  { text: "Cut to the beat", detail: "One idea per shot" },
];
const CARD = { title: "How it works", steps: STEPS, color: "#2F80FF", background: "#0A0A0BCC", text: "#FFFFFF" };
const LOG = {
  model: "Model",
  title: "claude -p",
  speed: 8,
  srcAt: 0,
  runStart: 1,
  durationMs: 15000,
  doneLabel: "Done",
  tokenLabel: "tokens",
  size: 19,
  lines: [
    { t: 2, text: "I'll start by reading the screen." },
    { t: 3, tool: "describe", text: "read the screen" },
    { t: 9, tool: "gesture-tap", text: "(0.50, 0.21) and then wait until the list of films has loaded" },
    { t: 12, text: "All steps passed." },
  ],
  tokens: [
    { t: 2, cum: 12000 },
    { t: 9, cum: 48210 },
  ],
};
const TERMINAL = {
  title: "Terminal",
  prompt: "$",
  typeFrom: 0,
  speed: 30,
  lines: [
    { text: "npx your-tool init", kind: "input" },
    { text: "✔ Ready in 1.2 s" },
    { text: "npx your-tool export --size 4k", kind: "input" },
  ],
};

export const COMPONENT_FILMS: ReadonlyArray<ReadonlyArray<ComponentCase>> = [
  [
    shape("rectangle", { radius: 24 }),
    shape("circle", { fill: "#FF7A45", stroke: "#FFFFFF", strokeWidth: 14 }),
    shape("line", { strokeWidth: 16 }, [600, 60]),
    shape("arrow", { stroke: "#FFFFFF", strokeWidth: 12 }, [600, 160]),
    shape("star", { fill: "#FFC531", stroke: "#0A0A0B", strokeWidth: 10 }, [500, 500]),
    shape("triangle", { fill: "#3DDC84" }),
    look("progress-bar", "progress-bar", [1200, 24], { value: 80, animate: true, color: "accent", track: "#FFFFFF33", radius: 12 }, [2, 30]),
    lowerThird("bar"),
    lowerThird("pill"),
    lowerThird("underline"),
    lowerThird("card"),
    lowerThird("split"),
    lowerThird("minimal"),
  ],
  [
    callout("left"),
    callout("right"),
    callout("up", [560, 240]),
    callout("down", [560, 240]),
    callout("none"),
    look("subscribe", "subscribe", [560, 140], { label: "Subscribe", done: "Subscribed", color: "#FF0033", bell: true, pressAt: 1, cursor: true }, [4, 20, 33]),
    look("countdown", "countdown", [360, 360], { from: 5, color: "fg", track: "#FFFFFF2E", ring: true }, [0, 18, 40]),
    look("image-frame-plain", "image-frame", [800, 500], { image: { media: "still" }, fit: "cover", radius: 24, borderWidth: 0, shadow: true }, [], { uses: ["still"] }),
    look(
      "image-frame-cropped",
      "image-frame",
      [600, 600],
      { image: { media: "still" }, fit: "cover", radius: 60, border: "#FFFFFF", borderWidth: 12, zoom: 1.6, focusX: 20, focusY: 70 },
      [],
      { uses: ["still"] },
    ),
    look("image-frame-empty", "image-frame", [800, 500], { fit: "contain", radius: 24, shadow: true }, []),
    device("phone", [420, 880]),
    device("android", [420, 880], { color: "#3A4A5C" }),
    device("browser", [1400, 860], { url: "example.com" }),
  ],
  [
    look("end-card", "end-card", [1920, 1080], { logo: { media: "still" }, title: "Try it [[today]]", code: "npx your-tool init", url: "example.com", background: "bg" }, [], { uses: ["still"] }),
    look("code-block", "code-block", [760, 120], { code: "npx your-tool init", prompt: true }, []),
    look("code-block-diff", "code-block", [1100, 420], { file: "main.rs", code: 'fn main() {\n- print!("Hello");\n+ println!("Hello, film");\n}' }, []),
    look(
      "chart",
      "chart",
      [1000, 600],
      {
        bars: [
          { label: "Before", value: 42 },
          { label: "Halfway through the year", value: 31.25 },
          { label: "After", value: 12, accent: true },
        ],
        unit: " s",
      },
      [],
    ),
    look("terminal", "terminal", [1000, 620], TERMINAL, [8, 45]),
    look("agent-log", "agent-log", [470, 739], LOG, [16, 40]),
    look(
      "compare-table",
      "compare-table",
      [1400, 600],
      {
        names: ["Before", "After"],
        rows: [
          { label: "Median time", values: [148, 95], text: ["2:28", "1:35"] },
          { label: "Passed", values: [2, 3], text: ["2 of 3", "3 of 3"] },
        ],
        start: 0.35,
        step: 0.55,
        grow: 0.7,
        size: 24,
      },
      [16, 32],
    ),
    look("steps", "steps", [820, 560], { title: "How it works", steps: STEPS, color: "#2F80FF", background: "#0A0A0BCC", text: "#FFFFFF", focus: true, start: 0.4, step: 0.8 }, [16, 42]),
    look(
      "checklist",
      "checklist",
      [760, 480],
      {
        title: "Today's plan",
        items: [{ text: "Plan the shots" }, { text: "Record the voice-over" }, { text: "Cut to the beat" }, { text: "Add captions", todo: true }],
        color: "#3DDC84",
        background: "#0A0A0BCC",
        text: "#FFFFFF",
        strike: true,
        start: 0.4,
        step: 0.6,
      },
      [15, 34],
    ),
  ],
  [
    follow("pill", "youtube"),
    follow("solid", "snapchat"),
    follow("minimal", "podcast"),
    look("follow-card-logo", "follow-card", [900, 260], { handle: "@uncut.films", title: "Follow for more", button: "Follow", platform: "instagram", background: "#FFFFFF", text: "#0A0A0B", logo: { media: "still" } }, [7, 16], { uses: ["still"] }),
    look("follow-card-plain", "follow-card", [900, 260], { handle: "@uncut", title: "Follow for more", button: "Follow", platform: "tiktok" }, []),
    button("like"),
    button("bell", { count: "", color: "#FFC531" }),
    button("comment", { count: "1.2K" }),
    quote("card"),
    quote("bold"),
    quote("minimal"),
    look("rating", "rating", [640, 180], { value: 4.5, stars: 5, label: "4.5 out of 5", color: "#FFC531", empty: "#FFFFFF40", text: "#FFFFFF", animate: true }, [6, 17]),
  ],
  [
    price("tag"),
    price("pill"),
    price("burst"),
    look("map-pin", "map-pin", [440, 440], { label: "Lisbon", detail: "Day 3", color: "#FF3B30", pulse: true }, [6, 13, 40]),
    beforeAfter("pill"),
    beforeAfter("tape", { position: "bottom" }),
    beforeAfter("plain"),
    sticker("emoji", { emoji: "🔥", enter: "pop", loop: "wiggle", tilt: -8 }, [4, 24]),
    sticker("emoji-pair", { emoji: "🎉🚀", enter: "slide", loop: "float", tilt: 0 }, [4]),
    sticker("circle", { art: "circle-hand", enter: "draw", tilt: 0 }, [6, 14], [560, 300]),
    sticker("underline", { art: "underline", enter: "draw", color: "#FFE14D" }, [10], [560, 80]),
    sticker("squiggle", { art: "squiggle", enter: "fade" }, [3], [560, 80]),
    sticker("burst", { art: "burst", enter: "pop", loop: "pulse", text: "Zażółć" }, [6]),
    sticker("arrow", { art: "arrow-hand", enter: "draw", loop: "spin" }, [16, 40]),
    sticker("sale", { art: "sale", enter: "none" }, []),
    sticker("heart", { art: "heart", enter: "pop", color: "#7C5CFF" }, []),
  ],
  [
    look("moves-slide", "steps", [820, 560], { ...CARD, start: 0 }, [4, 9], { animation: { in: { module: "move.slide-left", duration: 14 } } }),
    look("moves-rise", "price-tag", [460, 270], { price: "$29", was: "$49", label: "SALE", style: "tag", color: "#FF3B30", text: "#FFFFFF" }, [5, 12], {
      animation: { in: { module: "move.rise", duration: 16 } },
    }),
    look("moves-wipe", "checklist", [760, 480], { title: "Today's plan", items: [{ text: "Plan the shots" }], start: 0 }, [6, 11], {
      animation: { in: { module: "move.wipe", duration: 18 } },
    }),
    look("moves-scaled", "steps", [820, 560], { ...CARD, start: 0 }, [], { transform: { x: 550, y: 260, w: 820, h: 560, scale: 1.3 } }),
    look("moves-keyed", "price-tag", [460, 270], { price: "$29", label: "SALE", style: "pill" }, [20, 40], {
      keys: [
        { frame: 0, x: 200, scale: 0.6, ease: "inOut" },
        { frame: 60, x: 1300, scale: 1.4 },
      ],
    }),
  ],
  [
    look("background-plain", "solid", [900, 600], { color: "accent" }, []),
    look("background-linear", "solid", [900, 600], { color: "#0B1026", via: "#3B2A6B", to: "#FF7A45", angle: 160 }, []),
    look("background-radial", "solid", [900, 600], { color: "#2F80FF", to: "bg", gradient: "radial" }, []),
    look("background-grain", "solid", [900, 600], { color: "#1B3A57", to: "#5A2A4D", noise: 0.35 }, []),
  ],
  [
    look("rounded-solid", "solid", [900, 600], { color: "accent" }, [], { transform: { x: 510, y: 240, w: 900, h: 600, radius: 120 } }),
    look("rounded-grown", "steps", [820, 560], { ...CARD, start: 0 }, [], { transform: { x: 550, y: 260, w: 820, h: 560, scale: 1.3, radius: 120 } }),
    look("rounded-popping", "price-tag", [460, 270], { price: "$29", was: "$49", label: "SALE", style: "burst", color: "#FF3B30", text: "#FFFFFF" }, [5, 12], {
      transform: { x: 730, y: 405, w: 460, h: 270, radius: 90 },
      animation: { in: { module: "move.pop", duration: 16 } },
    }),
  ],
];
