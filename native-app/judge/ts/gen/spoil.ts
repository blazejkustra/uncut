import type { Random } from "../lib/random.ts";
import * as parts from "./parts.ts";
import { playedLength } from "./world.ts";

type Json = Record<string, any>;
type Spoiler = (project: Json, rng: Random) => void;

const tracksOf = (project: Json): Array<Json> => [...project.tracks, ...(project.sequences ?? []).flatMap((s: Json) => s.tracks)];
const mainOf = (project: Json): Json | undefined => project.tracks.find((t: Json) => t.role === "main");
const itemsOf = (project: Json): Array<Json> => tracksOf(project).flatMap((t) => t.items);

function onItem(change: (item: Json, rng: Random, project: Json) => void, fits: (item: Json) => boolean = () => true): Spoiler {
  return (project, rng) => {
    const items = itemsOf(project).filter(fits);
    if (items.length) change(rng.pick(items), rng, project);
  };
}

function onTrack(change: (track: Json, rng: Random, project: Json) => void, fits: (track: Json) => boolean = () => true): Spoiler {
  return (project, rng) => {
    const tracks = tracksOf(project).filter(fits);
    if (tracks.length) change(rng.pick(tracks), rng, project);
  };
}

function onMainPair(change: (previous: Json, item: Json, rng: Random) => void): Spoiler {
  return (project, rng) => {
    const items = mainOf(project)?.items ?? [];
    if (items.length < 2) return;
    const index = rng.int(1, items.length - 1);
    change(items[index - 1], items[index], rng);
  };
}

function onMain(change: (main: Json, rng: Random) => void): Spoiler {
  return (project, rng) => {
    const main = mainOf(project);
    if (main) change(main, rng);
  };
}

const isType =
  (...types: Array<string>) =>
  (item: Json) =>
    types.includes(item.type);
const isFree = (track: Json) => track.role !== "main";
const solid = (id: string, duration: number): Json => ({ id, type: "component", component: "component.solid", duration });

const RULE_BREAKERS: ReadonlyArray<Spoiler> = [
  (project, rng) =>
    (rng.pick(itemsOf(project).length ? itemsOf(project) : [{}]).id = rng.pick([project.media[0]?.id ?? "x", project.tracks[0].id, itemsOf(project)[0]?.id])),
  (project, rng) => project.media.push({ ...rng.pick(project.media as Array<Json>) }),
  onMain((main) => delete main.role),
  onTrack((track) => (track.role = "main")),
  onMain((main, rng) => (main.kind = rng.pick(["text", "audio"]))),
  onTrack((track, rng) => (track.kind = rng.pick(["video", "text", "audio"]))),
  onItem((item, rng) => (item.component = rng.pick(["component.none", "move.fade"])), isType("component")),
  onItem(
    (item, rng) => (item.props = rng.pick<Json>([{}, { label: 4 }, { arrow: "sideways" }, { logo: { media: "nothing" } }, { device: "toaster", more: 1 }])),
    isType("component"),
  ),
  onItem((item, rng) => (item.style = { preset: rng.pick(["text.none", "move.fade"]) }), isType("text", "captions")),
  onItem(
    (item, rng) =>
      (item.animation = { in: { module: rng.pick(["move.none", "text.title", "move.zoom"]), duration: 2, params: { scale: 99, ease: "wobble" } } }),
  ),
  onItem((item, rng) => (item.animation = { [rng.pick(["in", "out", "loop"])]: { module: "move.fade", duration: item.duration + rng.int(0, 1) } })),
  onItem(
    (item, rng) =>
      (item.effects = [{ module: rng.pick(["effect.none", "move.fade", "audio.limiter", "effect.blur"]), params: { amount: rng.pick([8, 900, "a"]) } }]),
    isType("clip"),
  ),
  onItem((item, rng) => (item.effects = [shader(rng)]), isType("clip")),
  onTrack(
    (track, rng) =>
      (track.mixer = { effects: [{ module: rng.pick(["audio.none", "effect.blur", "audio.duck", "audio.eq"]), params: { under: ["a2", "gone"], lowHz: 5 } }] }),
  ),
  onTrack((track) => (track.mixer = { effects: [{ module: "audio.duck" }] })),
  (project, rng) =>
    (project.master = { effects: [{ module: rng.pick(["audio.none", "move.fade", "audio.limiter"]), params: { ceilingDb: rng.pick([-1, 5]) } }] }),
  (project, rng) => (rng.pick(project.media as Array<Json>).source = { module: rng.pick(["move.fade", "core.screen", "generate.veo", "plugin.camera"]) }),
  onItem(
    (item, rng) => (item[item.type === "captions" ? "source" : "media"] = rng.pick(["nothing", "voice", "drone", "music", "photo"])),
    isType("clip", "audio", "captions"),
  ),
  onItem((item, rng) => (item.start = rng.int(0, 90))),
  onItem((item) => delete item.start),
  onItem((item, rng) => (item.gap = rng.int(0, 30))),
  onItem((item, rng) => (item.in = rng.pick([398, 400, 899, 900, 5999]) - item.duration + rng.pick([0, 1, 2])), isType("clip", "audio")),
  onItem(
    (item, rng) => {
      for (const field of ["speed", "speedKeys", "loop", "hold", "reverse"]) delete item[field];
      item.in = Math.max(0, parts.lengthOf(item.media) - item.duration + rng.int(0, 1));
    },
    isType("clip", "audio"),
  ),
  onItem((item, rng) => Object.assign(item, { speed: rng.pick([1.7, 3, 12.3]), in: 333 }), isType("clip", "audio")),
  onItem(
    (item, rng) => Object.assign(item, { speedKeys: parts.speedKeys(rng, item.duration) }, rng.pick([{ loop: true }, { hold: true }, {}, { in: 380 }])),
    isType("clip"),
  ),
  onItem((item, rng) => Object.assign(item, { reverse: true, media: rng.pick(["raw", "photo", "cam"]) }, rng.pick([{ loop: true }, {}])), isType("clip")),
  onItem((item, rng) => (item.keys = [{ frame: item.duration + rng.int(0, 1), x: 4 }])),
  onItem((item, rng) => (item.gainKeys = [{ frame: item.duration + rng.int(0, 1), db: -4 }]), isType("clip", "audio")),
  onItem(
    (item, rng) => {
      delete item[rng.pick(["fadeIn", "fadeOut"])];
      item[item.fadeIn === undefined ? "fadeIn" : "fadeOut"] = item.duration + rng.int(0, 1);
    },
    isType("clip", "audio"),
  ),
  onItem(
    (item, rng) => Object.assign(item, { fadeIn: Math.ceil(item.duration / 2), fadeOut: Math.floor(item.duration / 2) + rng.int(0, 1) }),
    isType("clip", "audio"),
  ),
  onItem((item, rng) => (item.transitionIn = parts.transitionInto(rng))),
  onMainPair((previous, item, rng) => {
    delete item.gap;
    item.transitionIn = {
      module: rng.pick(["transition.crossfade", "transition.iris", "transition.none", "move.fade", "transition.cut"]),
      duration: rng.pick([1, 2, 5, 30, 31, 61]),
    };
    for (const side of [previous, item]) if (side.type !== "sequence") side.duration = Math.max(side.duration, 70);
  }),
  onMainPair((previous, item, rng) => {
    delete item.gap;
    const duration = 2 * rng.int(2, 15);
    item.transitionIn = { module: rng.pick(["transition.crossfade", "transition.dip-to-black"]), duration };
    item.duration = Math.max(1, duration * 2 + rng.int(-1, 1));
    if (item.type === "clip") item.in = duration / 2 + rng.int(-1, 1);
    if (previous.type === "clip") previous.in = parts.lengthOf(previous.media) - previous.duration - duration / 2 + rng.int(-1, 1);
  }),
  onMainPair((_previous, item, rng) => Object.assign(item, { gap: rng.int(0, 1), transitionIn: { module: "transition.wipe", duration: 6 } })),
  onTrack(
    (track, rng) => {
      const item = rng.pick(track.items as Array<Json>);
      track.items.push({ ...structuredClone(item), id: "copy", start: item.start + item.duration - rng.int(0, 1) });
    },
    (track) => isFree(track) && track.items.length > 0,
  ),
  onTrack((track) => track.items.push({ id: "stray", type: "sequence", sequence: "seq-1", duration: 5, start: 0 })),
  onMain((main, rng) => {
    const extra = rng.pick([{}, { transform: { x: 1 } }, { animation: {}, keys: [] }]);
    main.items.push({ id: "stray", type: "sequence", sequence: rng.pick(["seq-1", "seq-9"]), duration: rng.pick([1, 99999]), ...extra });
  }),
  (project, rng) =>
    (project.scenes = [
      { id: rng.pick(["scene-1", "main"]), name: "A", start: 0, end: rng.pick([0, 5, 99999]) },
      { id: "scene-2", name: "B", start: rng.pick([4, 5]), end: 6 },
    ]),
  (project, rng) =>
    (project.sections = [
      { id: "s-1", start: 10, end: rng.pick([10, 20, 9]), state: "redo" },
      { id: rng.pick(["s-1", "s-2"]), start: rng.pick([0, 19, 20]), end: 40, state: "locked" },
    ]),
  (project, rng) => (project.markers = [{ frame: rng.pick([0, 99999]) }, { frame: 3 }]),
  (project, rng) => (project.markers = [{ frame: playedLength(project) + rng.int(0, 1) }]),
  onItem((item, rng, project) => {
    const sequence = project.sequences?.find((s: Json) => s.id === item.sequence);
    if (sequence) item.duration = playedLength(sequence) - (item.in ?? 0) + rng.int(0, 1);
  }, isType("sequence")),
  (project, rng) => (project.sequences = selfPlaying(rng)),
];

function shader(rng: Random): Json {
  const fields = rng.pick([[], [{ name: "amount", label: "Amount", type: "number", min: 0, max: 1, default: 0.5 }], [{ name: "bad name" }]]);
  const wgsl = rng.pick(["", "fn effect(uv: vec2f) -> vec4f { return sample(uv); }", "@group(0) @binding(0) var x: f32;"]);
  return { module: "effect.shader", params: { shader: "mine", name: "Mine", wgsl, fields, values: rng.pick<Json>([{}, { amount: 4 }, { other: 1 }]) } };
}

function selfPlaying(rng: Random): Array<Json> {
  const plays = (id: string, sequence: string): Json => ({ id, type: "sequence", sequence, duration: 10 });
  const holding = (id: string, items: Array<Json>): Json => ({
    id,
    name: id,
    tracks: [{ id: `${id}-line`, kind: "video", role: "main", name: "Main", items }],
  });
  return rng.pick([
    [holding("seq-1", [plays("loop-1", "seq-1")])],
    [holding("seq-1", [plays("loop-1", "seq-2")]), holding("seq-2", [plays("loop-2", "seq-1")])],
    [holding("seq-1", [solid("part-a", 10), { ...solid("part-b", 10), start: 4 }])],
    [holding("seq-1", [solid("part-a", 10)]), holding("seq-1", [solid("part-a", 10)])],
  ]);
}

const WRONG_VALUES = [null, "", "text", "Bad Id", 0, -1, 1.5, 1e21, true, [], {}, [1], { x: 1 }];

function anyPlace(value: unknown, rng: Random): { holder: any; key: string | number } | undefined {
  let place: { holder: any; key: string | number } | undefined;
  let node = value;
  while (node && typeof node === "object" && Object.keys(node).length) {
    const key = Array.isArray(node) ? rng.int(0, node.length - 1) : rng.pick(Object.keys(node));
    place = { holder: node, key };
    if (rng.chance(0.15)) return place;
    node = (node as any)[key];
  }
  return place;
}

export function breakShape(value: unknown, rng: Random) {
  const place = anyPlace(value, rng);
  if (!place) return;
  const { holder, key } = place;
  const change = rng.weighted([
    [3, "replace"],
    [2, "remove"],
    [2, "add"],
  ] as const);
  if (change === "replace") holder[key] = structuredClone(rng.pick(WRONG_VALUES));
  else if (Array.isArray(holder))
    holder.splice(key as number, change === "remove" ? 1 : 0, ...(change === "remove" ? [] : [structuredClone(rng.pick(WRONG_VALUES))]));
  else if (change === "remove") delete holder[key];
  else holder[rng.pick(["extra", "colour", "start", "text"])] = structuredClone(rng.pick(WRONG_VALUES));
}

export function breakRules(project: Json, rng: Random) {
  const times = rng.weighted([
    [70, 1],
    [20, 2],
    [10, 3],
  ] as const);
  for (let index = 0; index < times; index++) rng.pick(RULE_BREAKERS)(project, rng);
}
