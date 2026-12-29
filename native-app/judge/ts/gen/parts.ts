import type { Random } from "../lib/random.ts";

type Json = Record<string, any>;

export const FPS = [23.976, 24, 25, 29.97, 30, 50, 59.94, 60] as const;
export const EASES = ["linear", "in", "out", "inOut"] as const;
export const SPRINGS = ["spring", "spring.snap", "spring.settle", "spring.land", "spring.bounce"] as const;
const MOVES = ["fade", "rise", "slide-left", "wipe", "word-by-word", "zoom", "typewriter", "bounce", "blur", "scale", "pop"] as const;
const PLAIN_MOVES = new Set(["fade", "typewriter", "word-by-word"]);
export const TRANSITIONS = [
  "crossfade",
  "dip-to-black",
  "wipe",
  "iris",
  "push-left",
  "zoom",
  "dip-to-white",
  "flash",
  "blur",
  "wipe-left",
  "wipe-up",
  "wipe-down",
  "push-right",
  "push-up",
  "push-down",
  "slide-left",
  "slide-right",
  "slide-up",
  "slide-down",
  "circle-close",
  "clock",
  "split",
  "split-horizontal",
  "box",
  "diamond",
  "diagonal",
  "blinds",
  "zoom-out",
  "cut",
] as const;
export const TEXTS = [
  "Hello there",
  "Claude Code tests\nyour app now",
  "It taps **through** the [[login]] itself",
  "Zażółć gęślą jaźń",
  "Ship it 🚀 today 👩‍💻",
  "one",
  "`mono` and words that go on for a while",
  "",
] as const;
const PRESETS = [
  "text.title",
  "text.header",
  "text.caption",
  "text.lower-third",
  "text.kicker",
  "text.big-title",
  "text.highlight",
  "text.mono-label",
] as const;

export const MEDIA: ReadonlyArray<Json> = [
  { id: "cam", kind: "video", name: "cam.mp4", path: "/footage/cam.mp4", probe: { frames: 900, fps: 30, width: 1920, height: 1080, hasAudio: true } },
  { id: "phone", kind: "video", name: "phone.mov", path: "media/phone.mov", probe: { frames: 6000, fps: 60, width: 1080, height: 1920, hasAudio: true } },
  { id: "drone", kind: "video", name: "Drone, lake", path: "/footage/lake.mp4", probe: { frames: 400, fps: 30, width: 3840, height: 2160, hasAudio: false } },
  { id: "raw", kind: "video", name: "raw.mp4", path: "media/raw.mp4" },
  { id: "photo", kind: "image", name: "photo.jpg", path: "media/photo.jpg", probe: { width: 4000, height: 3000 } },
  { id: "logo", kind: "image", name: "logo.svg", path: "media/logo.SVG", probe: { width: 400, height: 120 } },
  { id: "voice", kind: "audio", name: "voice.wav", path: "media/voice.wav", probe: { frames: 2000, hasAudio: true } },
  { id: "music", kind: "audio", name: "music.m4a", path: "media/music.m4a", probe: { frames: 600 } },
  { id: "hum", kind: "audio", name: "hum.wav", path: "media/hum.wav" },
];
export const VIDEO = ["cam", "phone", "drone", "raw"] as const;
export const PICTURES = [...VIDEO, "photo", "logo"] as const;
export const SOUNDS = ["voice", "music", "hum", "cam", "phone"] as const;
export const lengthOf = (media: string): number => MEDIA.find((m) => m.id === media)?.probe?.frames ?? 5000;

export const maybe = <T>(rng: Random, share: number, make: () => T): T | undefined => (rng.chance(share) ? make() : undefined);

export function without(fields: Json): Json {
  return Object.fromEntries(Object.entries(fields).filter(([, value]) => value !== undefined));
}

export function framesWithin(rng: Random, duration: number, count: number): Array<number> {
  const frames = Array.from({ length: count }, () => (rng.chance(0.2) ? rng.pick([0, duration]) : rng.int(0, duration)));
  return rng.chance(0.85) ? [...new Set(frames)].sort((a, b) => a - b) : frames;
}

const keyEase = (rng: Random) =>
  rng.weighted([
    [4, undefined],
    [4, rng.pick(EASES)],
    [3, rng.pick(SPRINGS)],
  ] as const);

export function boxKeys(rng: Random, duration: number): Array<Json> {
  const props = rng.some(["x", "y", "scale", "opacity", "maskX", "maskW"], 0.45);
  const used = props.length ? props : ["x"];
  return framesWithin(rng, duration, rng.int(1, 4)).map((frame) => {
    const carried = rng.chance(0.75) ? used : rng.some(used, 0.6);
    const values = Object.fromEntries(carried.map((p) => [p, keyValue(rng, p)]));
    return without({ frame, ease: keyEase(rng), ...values });
  });
}

function keyValue(rng: Random, prop: string): number {
  if (prop === "opacity") return rng.decimal(0, 1);
  if (prop === "scale") return rng.decimal(0.3, 2.5);
  if (prop === "maskW") return rng.int(0, 900);
  return rng.chance(0.5) ? rng.int(-200, 1920) : rng.decimal(-200, 1920, 3);
}

export const gainKeys = (rng: Random, duration: number): Array<Json> =>
  framesWithin(rng, duration, rng.int(1, 4)).map((frame) => ({ frame, db: rng.pick([-60, -24, -12.5, -6, 0, 3, rng.decimal(-40, 10)]) }));

export const speedKeys = (rng: Random, duration: number): Array<Json> =>
  Array.from({ length: rng.int(1, 4) }, () =>
    without({ frame: rng.int(-20, duration + 20), speed: rng.pick([0.1, 0.25, 0.5, 1, 1.7, 3, 10]), ease: maybe(rng, 0.6, () => rng.pick(EASES)) }),
  );

export function transform(rng: Random): Json {
  return without({
    x: maybe(rng, 0.6, () => rng.int(-300, 1500)),
    y: maybe(rng, 0.6, () => rng.decimal(-100, 900)),
    w: maybe(rng, 0.4, () => rng.int(50, 2000)),
    h: maybe(rng, 0.3, () => rng.int(50, 1200)),
    scale: maybe(rng, 0.3, () => rng.decimal(0.2, 3)),
    rotate: maybe(rng, 0.1, () => rng.int(-90, 90)),
    opacity: maybe(rng, 0.4, () => rng.decimal(0, 1)),
    fit: maybe(rng, 0.4, () => rng.pick(["contain", "cover", "fill"])),
    radius: maybe(rng, 0.2, () => rng.pick([0, 12, 5000])),
  });
}

function move(rng: Random, duration: number): Json {
  const name = rng.pick(MOVES);
  const params = without({
    ease: PLAIN_MOVES.has(name) ? undefined : maybe(rng, 0.4, () => rng.pick([...EASES, ...SPRINGS])),
    style: name === "word-by-word" ? maybe(rng, 0.6, () => rng.pick(["pop", "fade", "rise"])) : undefined,
    scale: name === "zoom" ? maybe(rng, 0.5, () => rng.decimal(0.2, 3)) : undefined,
    fade: name === "zoom" ? maybe(rng, 0.4, () => rng.chance(0.5)) : undefined,
  });
  return { module: `move.${name}`, duration: rng.int(1, Math.max(1, Math.min(40, duration))), ...(Object.keys(params).length ? { params } : {}) };
}

function loopMove(rng: Random, duration: number): Json {
  const name = rng.pick(["pulse", "wiggle"]);
  const amount = maybe(rng, 0.5, () => (name === "pulse" ? 0.2 : 9));
  return { module: `move.${name}`, duration: rng.int(1, Math.max(1, Math.min(60, duration))), ...(amount ? { params: { amount } } : {}) };
}

export function animation(rng: Random, duration: number): Json {
  const slots = without({
    in: maybe(rng, 0.7, () => move(rng, duration)),
    out: maybe(rng, 0.6, () => move(rng, duration)),
    loop: maybe(rng, 0.3, () => loopMove(rng, duration)),
  });
  return slots;
}

export const transitionInto = (rng: Random): Json => ({ module: `transition.${rng.pick(TRANSITIONS)}`, duration: rng.pick([4, 6, 7, 10, 12, 15, 20, 30]) });

export function clipEffects(rng: Random): Array<Json> {
  const choices: ReadonlyArray<Json> = [
    { module: "effect.blur", params: { amount: 8 } },
    { module: "effect.zoom-pulse", params: { amount: rng.decimal(0.02, 0.4), period: rng.decimal(0.25, 4) } },
    { module: "effect.zoom-pulse" },
    { module: "effect.color", params: { exposure: 0.3 } },
    { module: "effect.mask", params: { shape: "ellipse", w: 300, h: 200 } },
  ];
  return rng.some(choices, 0.35).map((effect) => (rng.chance(0.15) ? { ...effect, bypass: true } : effect));
}

export const textStyle = (rng: Random): Json =>
  without({
    preset: maybe(rng, 0.7, () => rng.pick(PRESETS)),
    size: maybe(rng, 0.5, () => rng.int(20, 160)),
    weight: maybe(rng, 0.3, () => rng.pick([400, 600, 800])),
    color: maybe(rng, 0.3, () => "#f5c26b"),
    align: maybe(rng, 0.3, () => rng.pick(["left", "center", "right"])),
    uppercase: maybe(rng, 0.2, () => rng.chance(0.5)),
    lineHeight: maybe(rng, 0.2, () => 1.3),
    background: maybe(rng, 0.2, () => rng.pick([false, { color: "#000", opacity: 0.5, padding: 20 }])),
  });

export function component(rng: Random): Json {
  return rng.pick<Json>([
    { component: "component.solid", props: { color: "bg" } },
    { component: "component.lower-third", props: { name: "Ada", title: "Pilot" } },
    { component: "component.callout", props: { label: "Sign in", arrow: "left" } },
    { component: "component.terminal", props: { title: "claude", lines: [{ text: "run the tests", kind: "input" }] } },
    { component: "component.device-frame", props: { device: "phone" }, media: "phone", in: rng.int(0, 60) },
    { component: "component.end-card", props: { logo: { media: "logo" }, title: "Uncut" } },
    { component: "component.progress-bar", props: { value: 40 } },
    { component: "component.zoom-pan" },
  ]);
}

export const skips = (rng: Random, duration: number): Array<Json> =>
  Array.from({ length: rng.int(1, 3) }, () => ({ at: rng.int(1, Math.max(1, duration)), frames: rng.int(1, 40) })).sort((a, b) => a.at - b.at);

const SPOKEN = [
  "So",
  "um,",
  "this",
  "is",
  "the",
  "drone.",
  "Dr.",
  "Nowak",
  "said",
  "żółw",
  "it's",
  "[ready]",
  "**now**",
  "🚀",
  "extraordinarily-long-compound",
  "uh",
  "Right?",
];

export function spokenWords(rng: Random, seconds: number): Array<Json> {
  const words: Array<Json> = [];
  let at = rng.decimal(0, 0.6);
  while (at < seconds && words.length < 40) {
    const text = rng.pick(SPOKEN);
    const end = at + rng.decimal(0.05, 0.6);
    words.push({ text, start: Number(at.toFixed(3)), end: Number(end.toFixed(3)), ...(/^u[mh]/.test(text) ? { filler: true } : {}) });
    at = end + (rng.chance(0.2) ? rng.decimal(0.3, 1.5) : rng.decimal(0, 0.15));
  }
  return words;
}

export function captionFields(rng: Random): Json {
  const words = spokenWords(rng, 14);
  const wordAt = () => rng.int(0, words.length - 1);
  return without({
    words,
    mode: maybe(rng, 0.7, () => rng.pick(["line", "word", "single"])),
    edits: maybe(rng, 0.4, () => [{ word: wordAt(), text: rng.pick(["", "fixed", "dwa słowa"]) }]),
    breaks: maybe(rng, 0.4, () => [wordAt(), wordAt()]),
    hideFillers: maybe(rng, 0.4, () => rng.chance(0.7)),
    coversMain: maybe(rng, 0.5, () => true),
    anyTrack: maybe(rng, 0.3, () => true),
    lines: maybe(rng, 0.6, () =>
      without({
        maxChars: maybe(rng, 0.5, () => rng.int(4, 40)),
        maxLines: maybe(rng, 0.6, () => rng.int(1, 2)),
        maxSeconds: maybe(rng, 0.3, () => rng.decimal(0.3, 4)),
        maxWords: maybe(rng, 0.3, () => rng.int(1, 6)),
        pause: maybe(rng, 0.3, () => rng.decimal(0, 1)),
      }),
    ),
    style: maybe(rng, 0.5, () => ({ ...textStyle(rng), ...(rng.chance(0.4) ? { karaoke: true } : {}) })),
  });
}
