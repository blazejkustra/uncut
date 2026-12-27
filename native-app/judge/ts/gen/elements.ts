import type { Core, Item, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import { Random } from "../lib/random.ts";
import type { Draft } from "./families.ts";
import * as parts from "./parts.ts";

type Json = Record<string, any>;

const COMPONENT = "component.device-frame";
const DEVICES = ["phone", "android", "browser"] as const;
const CASES = 4;

/** A device frame over the footage, with or without a clip on its screen. */
function withFrame(core: Core, project: Project, rng: Random): Project {
  const { components } = core.planners;
  const footage = project.media.find((m) => m.kind === "video");
  const [start, duration] = [rng.int(0, 120), rng.int(20, 200)];
  const key = (frame: number) => parts.without({ frame, x: rng.int(0, 900), y: rng.chance(0.5) ? rng.int(0, 300) : undefined, opacity: rng.chance(0.3) ? 0.5 : undefined, ease: rng.chance(0.4) ? "inOut" : undefined });
  const device = rng.pick(DEVICES);
  const frame = parts.without({
    id: "the-frame",
    type: "component",
    component: COMPONENT,
    start,
    duration,
    props: parts.without({ device, url: device === "browser" ? "uncut.video" : undefined, color: rng.chance(0.3) ? "#ff8800" : undefined }),
    transform: rng.chance(0.85) ? parts.without({ x: rng.int(0, 900), y: rng.int(0, 90), w: rng.int(200, 900), h: rng.int(300, 900), scale: rng.chance(0.3) ? 0.7 : undefined }) : undefined,
    keys: rng.chance(0.35) ? [key(0), key(12)] : undefined,
  }) as unknown as Item;
  const screen = components.screenTransform(frame, project.canvas)!;
  const clip = parts.without({
    id: "the-screen",
    type: "clip",
    media: footage?.id,
    in: 0,
    start: rng.chance(0.8) ? start : start + 9,
    duration: rng.chance(0.8) ? duration : 15,
    transform: { ...screen, ...(rng.chance(0.3) ? { x: 5, scale: 1.2 } : {}) },
    keys: rng.chance(0.3) ? [{ frame: 0, scale: 1, ease: "out" }, { frame: 9, scale: 1.4, x: 3 }] : undefined,
  });
  const track = (name: string, items: ReadonlyArray<unknown>) => ({ id: `${name.toLowerCase()}-track`, kind: "video", name, items });
  const free = rng.chance(0.4) ? [track("Free", [])] : [];
  const under = rng.chance(0.65) && footage ? [track("Screen", [clip])] : free;
  return { ...project, tracks: [track("Device", [frame]), ...under, ...project.tracks] } as unknown as Project;
}

function added(core: Core, project: Project, rng: Random): Json {
  const { components, stickers } = core.planners;
  const picked = rng.chance(0.25) ? "component.sticker" : rng.chance(0.04) ? "component.nothing" : rng.pick(components.COMPONENTS).id;
  // The TypeScript app refuses every new device frame at a rate like 29.97: its length isn't whole there.
  const component = picked === COMPONENT && !Number.isInteger(project.canvas.fps) ? "component.shape" : picked;
  const sticker = component === "component.sticker" && rng.chance(0.9) ? rng.pick(stickers.STICKERS) : undefined;
  const { end } = { end: core.timeline.layout(project).duration };
  return parts.without({
    component,
    props: sticker && stickers.stickerProps(sticker),
    name: sticker?.art && stickers.STICKER_ART[sticker.art]?.name,
    frame: rng.pick([0, end, rng.int(0, Math.max(1, Math.floor(end))), 12.5]),
    at: rng.chance(0.3) ? { x: rng.int(-100, 2200), y: rng.int(-100, 2200) } : undefined,
  });
}

/** Adding elements, and the footage in device frames. They draw their own numbers, so that the other cases stay as they are. */
export function* elementDrafts(core: Core, project: Project, seed: number): Generator<Draft> {
  const rng = new Random(Math.imul(seed, 0x9e3779b1) ^ 0x1e00c5);
  const portrait = { ...project.canvas, width: 1080, height: 1920 };
  const canvas = rng.chance(0.3) ? portrait : project.canvas;
  const framed = asJson(withFrame(core, { ...project, canvas }, rng)) as unknown as Project;
  const define = `@elements-${seed}`;
  yield { define, project: framed };
  const media = () => rng.pick([null, ...framed.media.map((m) => m.id)]);
  const asked: ReadonlyArray<readonly [string, Json]> = [
    ...Array.from({ length: CASES }, () => ["plan.addComponent", added(core, framed, rng)] as const),
    ["plan.setDevice", { item: "the-frame", device: rng.pick(DEVICES) }],
    ["plan.setScreen", { item: "the-frame", media: media() }],
    ["plan.setScreen", { item: "the-frame", media: media() }],
    ["plan.alignScreen", { item: "the-frame" }],
  ];
  for (const [index, [fn, input]] of asked.entries())
    yield { id: `${fn}.${seed}.element-${index}`, fn, input: { project: define, ...asJson(input) }, tolerance: "float-sum" };
}
