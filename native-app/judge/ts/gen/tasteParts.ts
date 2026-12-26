import type { Random } from "../lib/random.ts";
import { maybe, without } from "./parts.ts";

type Json = Record<string, any>;

const WORDS = [
  "Fix", "the", "login", "bug", "Argent", "taps", "iOS", "simulator", "fast", "żółw", "🚀", "2", "10", "3x", "SELECT", "import", "from", "your", "app",
  "extraordinarily-long-compound", "a", "it's", "Ready", "now?", "👩‍💻", "in", "RN", "e.g.",
] as const;
const JOINS: ReadonlyArray<readonly [number, string]> = [
  [60, " "],
  [4, " · "],
  [2, "·"],
  [2, " • "],
  [1, " ∙"],
  [1, "⋅ "],
  [4, " * "],
  [2, " *"],
  [1, "\t*\t"],
  [5, "\n"],
  [2, "\n• "],
  [1, "\n  ·"],
  [1, " · · "],
  [3, ", "],
  [2, "  "],
  [1, "\u00a0"],
  [1, "\r\n"],
  [1, "\u2028"],
  [1, ".\n"],
  [1, "* "],
];
const ENDS: ReadonlyArray<readonly [number, string]> = [
  [60, ""],
  [12, "."],
  [4, ". "],
  [3, ".."],
  [3, "…"],
  [3, " etc."],
  [2, " inc.\t"],
  [2, " Acme Co."],
  [2, "!"],
  [1, ".]"],
  [1, " taco."],
  [2, "\n"],
  [2, ".\n"],
];
const FILLERS = [
  "seamlessly", "Seamless", "effortless", "UNLOCK", "unlocks", "unleash", "the future of", "The  future\nof", "game-changer", "game changer", "Revolutionize",
  "supercharge", "next-level", "next level", "cutting-edge", "like never before", "elevate your", "empower", "empowers", "whatever the", "in today's world",
  "unlocked", "seamlesslyé",
] as const;
const MARKS = [
  ["**", "**"],
  ["[[", "]]"],
  ["`", "`"],
  ["`", ""],
  ["**[[", "]]**"],
] as const;
const PRESETS = [
  "text.title", "text.header", "text.caption", "text.lower-third", "text.kicker", "text.big-title", "text.highlight", "text.mono-label", "text.boxed-label",
  "text.chapter", "text.footnote", "text.kicker-title", "text.outline", "text.quote", "text.stroke-title",
] as const;
export const FONTS = ["Inter", "Fira Code", "DM Sans", "DM Mono", "sans", "mono", "display", "Söhne", "Menlo", "", "system-ui", "Comic  Sans", "'Georgia'"] as const;
const COLOURS = ["fg", "accent", "#fff", "#FFFFFF", " #1a2B3c ", "#ff0000", "#f00", "#0f0f0f", "#808080", "rgb(1,2,3)", "#12345", "#ffffff80"] as const;
export const KIT_COLOURS = ["#ffffff", "#FF0000", "#00f", "#101010", "#7f7f7f", "#818181", "teal", "#fff"] as const;

export function words(rng: Random): string {
  if (rng.chance(0.06)) return rng.pick(["", " ", "**", "·", ".", "[[]]", "OK", "1", "OK", "→", "↑", "→\n", "A*B", "+", "* *", "a * *"]);
  let text = rng.chance(0.05) ? rng.pick(["• ", "·", "* ", "\n"]) : "";
  const count = rng.weighted([
    [6, rng.int(1, 3)],
    [4, rng.int(3, 7)],
    [2, rng.int(7, 14)],
  ]);
  const plain = rng.chance(0.6);
  for (let index = 0; index < count; index++) {
    if (index) text += plain ? " " : rng.weighted(JOINS);
    text += word(rng);
  }
  return text + rng.weighted(ENDS);
}

function word(rng: Random): string {
  const text = rng.chance(0.04) ? rng.pick(FILLERS) : rng.pick(WORDS);
  if (!rng.chance(0.08)) return text;
  const [open, close] = rng.pick(MARKS);
  return `${open}${text}${rng.chance(0.2) ? "." : ""}${close}`;
}

export interface Canvas {
  readonly width: number;
  readonly height: number;
  readonly fps: number;
}

/** Sizes, places and boxes close to where the rules change their mind. */
export function look(rng: Random, canvas: Canvas, margin: number, usual: Json): Json {
  const shorter = Math.min(canvas.width, canvas.height);
  const smallest = Math.round((28 * shorter) / 1080);
  const size = maybe(rng, 0.5, () =>
    rng.weighted([
      [3, Math.max(1, smallest + rng.pick([-3, -1, -0.5, -0.6, 0, 1, 6]))],
      [5, rng.int(Math.ceil(smallest), Math.ceil(smallest * 5))],
      [1, rng.decimal(1, 300, 1)],
    ]),
  );
  const style = without({
    preset: maybe(rng, 0.5, () => rng.pick(PRESETS)),
    font: maybe(rng, 0.25, () => rng.pick(FONTS)),
    size,
    weight: maybe(rng, 0.2, () => 600),
    tracking: maybe(rng, 0.15, () => rng.pick([-0.03, 0.08, 0.2])),
    lineHeight: maybe(rng, 0.2, () => rng.pick([0.9, 1.2, 2])),
    color: maybe(rng, 0.4, () => rng.pick(COLOURS)),
    align: maybe(rng, 0.5, () => rng.pick(["left", "center", "right"])),
    uppercase: maybe(rng, 0.2, () => rng.chance(0.6)),
    stroke: maybe(rng, 0.15, () => rng.pick<unknown>([false, {}, { width: 3, color: rng.pick(COLOURS) }])),
    background: maybe(rng, 0.25, () => background(rng, size ?? 60)),
    ...usual,
  });
  const place = maybe(rng, 0.6, () => textPlace(rng, canvas, margin));
  return without({ style: Object.keys(style).length || rng.chance(0.2) ? style : undefined, transform: place });
}

const background = (rng: Random, size: number): unknown =>
  rng.chance(0.1)
    ? false
    : without({
        color: maybe(rng, 0.8, () => rng.pick(COLOURS)),
        padding: maybe(rng, 0.6, () => rng.pick([0, 8, 20, 40])),
        radius: maybe(rng, 0.8, () => rng.pick([0, 12, Math.round(size / 2), size, 999])),
      });

function textPlace(rng: Random, { width, height }: Canvas, margin: number): Json {
  const edge = Math.round(margin / 2);
  const w = maybe(rng, 0.6, () => (rng.chance(0.15) ? rng.int(0, 60) : rng.int(Math.round(width / 6), width)));
  const centred = Math.round((width - (w ?? 0)) / 2);
  const off = rng.pick([0, 0.005, 0.015, 0.02, 0.05, 0.12, 0.125, 0.3]) * width * rng.pick([1, -1]);
  const x = rng.weighted([
    [4, Math.round(centred + off)],
    [2, edge + rng.int(-2, 2)],
    [2, width - (w ?? 0) - edge + rng.int(-2, 2)],
    [1, rng.pick([-3, -2, -1, width, -(w ?? 0), width - (w ?? 0) + 3])],
  ]);
  const y = rng.weighted([
    [5, rng.int(edge, Math.round(height * 0.7))],
    [2, edge + rng.int(-2, 2)],
    [1, rng.pick([-3, -2, height, -400])],
    [2, rng.int(Math.round(height * 0.7), height)],
  ]);
  return without({ x: maybe(rng, 0.8, () => x), y: maybe(rng, 0.8, () => y), w });
}

export function box(rng: Random, { width, height }: Canvas): Json {
  const near = (end: number) => rng.pick([-3, -2, 0, 0, 40, end - 300, end]);
  return without({
    x: near(width),
    y: near(height),
    w: rng.pick([300, 302, 303, width, width + 3]),
    h: maybe(rng, 0.85, () => rng.pick([200, 303, height, height + 3])),
    fit: maybe(rng, 0.3, () => "cover"),
  });
}

export const solid = (rng: Random): Json => ({
  component: "component.solid",
  ...(rng.chance(0.9) ? { props: without({ color: rng.pick(COLOURS), to: maybe(rng, 0.3, () => rng.pick(COLOURS)), via: maybe(rng, 0.2, () => rng.pick(COLOURS)) }) } : {}),
});
