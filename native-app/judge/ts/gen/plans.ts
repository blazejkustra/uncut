import type { Item, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import { elementDrafts } from "./elements.ts";
import type { Draft, Generation } from "./families.ts";
import { GestureWriter, isPossible, MODULES, openedProject, PLUGIN_LOOKS, PROPERTIES, RAMPS } from "./gestures.ts";
import { planCovers } from "./planFeatures.ts";
import * as parts from "./parts.ts";
import { randomProject } from "./world.ts";

type Json = Record<string, any>;
/** Fields that are undefined are left out. Undefined: the project has nothing for this function. */
type Write = (w: GestureWriter) => Json | undefined;

const GESTURES = 12;
const EDGES = ["start", "end"] as const;
const TRACK_FLAGS = ["hidden", "locked", "mute", "solo"] as const;
const BOX_KEYS = (item: Item) => !!item.keys?.length;
const HAS_MEDIA = (item: Item) => item.media !== undefined;
const IS_CLIP = (item: Item) => item.type === "clip";
const SOUND = { libraryId: "lib-9", name: "Ünïque  whoosh.mp3", seconds: 3.27, music: false };

const move: Write = (w) => {
  const item = w.item();
  return { item, track: w.trackFor(item), start: w.startOf(item) + w.distance(), snap: w.snap(), alone: w.maybe(0.15, () => true) };
};

const moveToNewTrack: Write = (w) => {
  const item = w.item();
  const place = w.chance(0.5) ? { side: w.pick(["top", "bottom"]) } : { over: w.track() };
  return { item, ...place, start: w.startOf(item) + w.distance(), snap: w.snap() };
};

const moveGroup: Write = (w) => ({
  items: w.selection(2),
  by: w.distance(),
  lanesDown: w.pick([0, 0, 1, -1, 2, -2]),
  lanes: w.core.planners.project.displayTracks(w.project).map((t) => t.id),
  snap: w.snap(),
});

const trim: Write = (w) => {
  const overlays = w.maybe(0.3, () => true);
  const item = w.item(overlays && w.chance(0.8) ? w.isUnderOverlay : undefined);
  return { item, edge: w.pick(EDGES), by: w.distance(), snap: w.snap(), overlays, alone: w.maybe(0.15, () => true) };
};

const frameIn = (w: GestureWriter, item: string) => w.startOf(item) + w.int(-2, w.found(item).duration + 2) + (w.chance(0.2) ? 0.5 : 0);

const blade: Write = (w) => {
  const item = w.item();
  return { item, frame: frameIn(w, item), alone: w.chance(0.3), snap: w.snap() };
};

const closeGap: Write = (w) => {
  const track = w.tracks.find((t) => t.id === w.track());
  const { arrange } = w.core.planners;
  const [gap] = track ? arrange.trackGaps(w.project, track.id) : [];
  const next = track?.items.length ? w.pick(track.items).id : w.item();
  return { track: track?.id ?? "gone", next: gap && w.chance(0.7) ? gap.next : next };
};

const transition = (w: GestureWriter) => ({ module: w.pick(MODULES), duration: w.maybe(0.6, () => w.pick([1, 4, 7, 10, 20, 31, 90])) });

const stretchTransition: Write = (w) => {
  const item = w.fit((i) => !!i.transitionIn);
  return item === undefined ? undefined : { item, frame: w.startOf(item) + w.pick([0, 3, -7, 12.4, -30, 80]) };
};

const volumeKeyItem = (w: GestureWriter) => w.item(w.chance(0.8) ? w.gainKeyed : w.hasSound);

const addVolumeKey: Write = (w) => {
  const item = volumeKeyItem(w);
  return { item, frame: frameIn(w, item), db: w.maybe(0.6, () => w.decibels()) };
};

const moveVolumeKey: Write = (w) => {
  const item = volumeKeyItem(w);
  return { item, index: w.int(0, 4), frame: w.int(-10, w.found(item).duration + 10) + w.pick([0, 0.4]), db: w.decibels() };
};

const toggleKey: Write = (w) => {
  const item = w.item(w.chance(0.6) ? BOX_KEYS : undefined);
  return { item, property: w.pick(PROPERTIES), frame: w.startOf(item) + w.key(item) + w.pick([0, 0, 0, 1, 0.5, -900]) };
};

const keyEase: Write = (w) => {
  const item = w.item(BOX_KEYS);
  return { item, local: w.key(item), ease: w.pick(parts.EASES) };
};

const detachAudio: Write = (w) => ({
  item: w.item((i) => w.isPicture(i) && w.hasSound(i)),
  id: w.maybe(0.2, () => w.pick(["own-sound", w.item()])),
  track: w.maybe(0.3, () => w.track("audio")),
});

const replaceMarks: Write = (w) => {
  const { item, from, to, media } = w.replacement();
  return { media, marks: [w.chance(0.05) ? null : from, w.chance(0.05) ? null : to], selected: w.chance(0.7) ? item : w.item(), from: w.pick([0, 0, 25]) };
};

const speedOf = (w: GestureWriter) => w.pick([0.1, 0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3.3, 10, 0.05, 14, 1.3337, 0.8765]);
const speedOfAll: Write = (w) => ({ items: w.chance(0.7) ? w.items.filter(HAS_MEDIA).slice(0, w.int(1, 6)).map((i) => i.id) : w.selection(), speed: speedOf(w) });

const addLibrarySound: Write = (w) => ({
  sound: {
    ...SOUND,
    name: w.pick([SOUND.name, "Low Hum", "cam", "123"]),
    path: w.maybe(0.9, () => "media/whoosh.mp3"),
    seconds: w.pick([SOUND.seconds, 0.001, 95]),
    source: w.maybe(0.5, () => ({ module: "library.sounds", libraryId: SOUND.libraryId })),
    music: w.chance(0.5),
  },
  frame: w.moment(),
});

const addBackground: Write = (w) => ({
  props: w.pick([{ color: "#112233" }, { color: "#112233", to: "#445566" }, { color: "#112233", to: "#445566", angle: 30 }]),
  frame: w.moment(),
  behind: w.maybe(0.5, () => w.item()),
});

const copy: Write = (w) => ({ items: w.selection() });
const some = (w: GestureWriter, wanted: (item: Item) => boolean) => w.items.filter((i) => wanted(i) && w.chance(0.6)).map((i) => i.id);
const link: Write = (w) => ({ items: w.chance(0.3) ? w.selection(2) : some(w, HAS_MEDIA).slice(0, w.int(2, 4)) });
const unlink: Write = (w) => ({ items: w.chance(0.3) ? w.selection(2) : some(w, w.isLinked).slice(0, w.int(1, 3)) });
const nest: Write = (w) => {
  const { items } = w.main();
  const from = w.int(0, items.length);
  return { items: w.chance(0.2) || !items.length ? w.selection() : items.slice(from, from + w.int(1, 3)).map((i) => i.id) };
};
/** The planner's input when it is about one item that not every project has. */
const about =
  (wanted: (w: GestureWriter) => (item: Item) => boolean, more: (w: GestureWriter) => Json = () => ({})): Write =>
  (w) => {
    const item = w.fit(wanted(w));
    return item === undefined ? undefined : { item, ...more(w) };
  };
const seeing = (w: GestureWriter) => w.list(4, () => w.moment());

function split(w: GestureWriter): Json {
  const items = w.selection();
  return { items, frame: w.chance(0.8) ? frameIn(w, items[0]!) : w.moment() };
}

const placeMedia: Write = (w) => {
  const media = w.project.media.map((m) => m.id);
  if (!media.length) return undefined;
  const wanted = w.maybe(0.5, () => w.track());
  // The TypeScript planner looks at the named track as it was before the first file, and breaks past its end.
  const count = wanted ? 1 : w.int(1, 3);
  return {
    media: w.list(count, () => w.pick(media)),
    frame: w.moment(),
    track: w.tracks.find((t) => t.id === wanted)?.id,
    imageSeconds: w.pick([3, 5, 0.01]),
    part: w.part(),
  };
};

const snapping: Write = (w) => ({
  snap: { playhead: w.moment(), threshold: 8, pixelsPerFrame: w.pick([0.05, 0.5, 2, 6]), beats: w.beats() },
  moving: w.selection(),
  trims: w.list(3, () => ({ item: w.item(), edge: w.pick(EDGES) })),
  frame: w.moment(),
});

const volumeLine: Write = (w) => {
  const item = w.found(volumeKeyItem(w));
  return { item: item.id, locals: w.list(5, () => w.int(-3, item.duration + 3)), levels: w.list(4, () => w.decibels()), heights: [-0.2, 0, 0.21, 0.5, 0.93, 1, 1.4] };
};

function retimingOp(w: GestureWriter): Json {
  const item = w.item((i) => i.type === "graphic" || IS_CLIP(i));
  return w.pick<Json>([
    { op: "update_item", item, set: { duration: w.int(1, 200) } },
    { op: "trim_item", item, edge: w.pick(EDGES), frames: w.int(-20, 20) },
    { op: "split_item", item, at: w.int(1, Math.max(1, w.found(item).duration - 1)), newId: `half-${w.int(1, 99)}` },
  ]);
}

const views: Write = (w) => ({
  marks: w.list(2, () => (w.chance(0.2) ? null : Math.floor(w.moment()))),
  selected: w.chance(0.2) ? [] : w.selection(),
  shares: [0, 0.25, 0.5, 1],
  slips: [0, -7, 12.5, 900],
  starts: [0, 3.5, 60, 1e6],
});

const shapes: Write = (w) => ({
  texts: w.list(2, () => w.pick(["ops[0]: Unknown field on set_speed", "insert_item needs an item, use place_item or place_item", "nothing_here to name", "constructor"])),
  ops: w.list(2, () => w.pick<any>([{ op: "trim_item" }, { op: "add_marker" }, { op: 4 }, "trim_item", null, ["x"], { op: "make_it_better" }])),
});

const gestures: Readonly<Record<string, readonly [number, Write]>> = {
  "plan.move": [10, move],
  "plan.moveToNewTrack": [3, moveToNewTrack],
  "plan.layer": [2, (w) => ({ item: w.item(), step: w.pick([-1, 1]) })],
  "plan.moveGroup": [7, moveGroup],
  "plan.trim": [9, trim],
  "plan.trimGroup": [4, (w) => ({ item: w.item(w.chance(0.7) ? (i) => !!i.group : (i) => !!i.link), edge: w.pick(EDGES), by: w.distance(), snap: w.snap() })],
  "plan.slip": [2, (w) => ({ item: w.item(HAS_MEDIA), by: w.int(-90, 90), alone: w.maybe(0.2, () => true) })],
  "plan.slipDrag": [2, (w) => ({ item: w.item(HAS_MEDIA), by: w.distance() })],
  "plan.roll": [3, (w) => ({ item: w.item(w.isOnMain), by: w.distance(), atStart: w.chance(0.5) })],
  "plan.split": [4, split],
  "plan.splitAll": [2, (w) => ({ frame: w.moment() })],
  "plan.blade": [3, blade],
  "plan.delete": [4, (w) => ({ items: w.selection() })],
  "plan.deleteClosingUp": [4, (w) => ({ items: w.selection() })],
  "plan.closeGap": [2, closeGap],
  "plan.group": [1, (w) => ({ items: w.selection(), on: w.chance(0.6) })],
  "plan.nest": [2, nest],
  "plan.unnest": [2, about(() => (i) => i.type === "sequence")],
  "plan.setTransition": [3, (w) => ({ item: w.item(w.isOnMain), to: w.chance(0.15) ? null : parts.without(transition(w)) })],
  "plan.stretchTransition": [2, stretchTransition],
  "plan.paste": [5, (w) => ({ copied: w.copied(), frame: w.moment() })],
  "plan.duplicate": [3, copy],
  "plan.volume": [1, (w) => ({ item: w.item(w.hasSound), db: w.decibels() })],
  "plan.fade": [2, (w) => ({ item: w.item(w.hasSound), edge: w.pick(EDGES), frames: w.pick([0, 5, 12.6, 40, 900, -3]) })],
  "plan.addVolumeKey": [2, addVolumeKey],
  "plan.moveVolumeKey": [2, moveVolumeKey],
  "plan.removeVolumeKey": [1, (w) => ({ item: volumeKeyItem(w), index: w.int(0, 4) })],
  "plan.trackVolume": [1, (w) => ({ track: w.track("audio"), db: w.decibels() })],
  "plan.switchTrack": [1, (w) => ({ track: w.track(), flag: w.pick(TRACK_FLAGS) })],
  "plan.detachAudio": [2, detachAudio],
  "plan.putOnMain": [3, about((w) => (i) => i.group === "take-1" || (w.isPicture(i) && !w.isOnMain(i)), (w) => ({ frame: w.maybe(0.5, () => w.moment()) }))],
  "plan.link": [2, link],
  "plan.unlink": [1, unlink],
  "plan.moveIntoSync": [3, about((w) => w.isOutOfSync)],
  "plan.replaceRange": [4, (w) => ({ with: w.replacement() })],
  "plan.replaceMarks": [1, replaceMarks],
  "plan.toggleKey": [3, toggleKey],
  "plan.keyEase": [1, keyEase],
  "plan.loop": [1, (w) => ({ item: w.item(HAS_MEDIA), on: w.chance(0.5) })],
  "plan.hold": [1, (w) => ({ item: w.item(HAS_MEDIA), on: w.chance(0.5) })],
  "plan.placeMedia": [2, placeMedia],
  "plan.addMedia": [2, (w) => ({ media: w.media(), frame: w.moment(), part: w.part() })],
  "plan.addAtPlayhead": [1, (w) => ({ media: w.media(), frame: w.moment() })],
  "plan.dropMedia": [3, (w) => ({ media: w.media(), frame: w.moment(), track: w.maybe(0.8, () => w.track()), part: w.part() })],
  "plan.addLibrarySound": [1, addLibrarySound],
  "plan.addText": [2, (w) => ({ preset: w.int(0, 20), frame: w.moment(), at: w.maybe(0.4, () => ({ x: w.int(-100, 2200), y: w.int(-100, 2200) })) })],
  "plan.addBackground": [1, addBackground],
  "plan.speedOfAll": [2, speedOfAll],
  "plan.renameItem": [1, (w) => ({ with: [w.item(), w.pick(["  New name ", "", "Take 2"])] })],
  "plan.renameTrack": [1, (w) => ({ with: [w.track(), w.pick(["  New name ", " ", "B-roll"])] })],
  "plan.renameMedia": [1, (w) => ({ with: [w.media(), w.pick(["  New name ", "", "Interview"])] })],
  "plan.switchItem": [1, (w) => ({ with: [w.item(), w.pick(["mute", "locked"])] })],
  "plan.replaceMedia": [1, (w) => ({ with: [w.item(HAS_MEDIA), w.media()] })],
  "plan.removeMedia": [1, (w) => ({ with: [w.media()] })],
  "plan.fitToVideo": [2, (w) => ({ item: w.item((i) => i.type === "audio") })],
  "plan.addTrack": [1, (w) => ({ with: [w.pick(["video", "text", "audio"]), ...(w.chance(0.6) ? [w.track()] : [])] })],
  "plan.deleteTrack": [1, (w) => ({ with: [w.track()] })],
  "plan.gaps": [1, (w) => ({ frames: seeing(w) })],
  "plan.cuts": [1, (w) => ({ frame: w.moment(), modules: w.list(2, () => w.pick(MODULES)), wanted: w.pick([1, 8, 15, 60]) })],
  "plan.selection": [1, (w) => ({ items: w.selection() })],
  "plan.snapping": [2, snapping],
  "plan.copy": [1, copy],
  "plan.editPoints": [1, (w) => ({ frames: seeing(w) })],
  "plan.keys": [1, (w) => ({ frame: w.moment(), items: w.chance(0.5) ? [] : w.items.filter(BOX_KEYS).map((i) => i.id).slice(0, 3) })],
  "plan.volumeLine": [1, volumeLine],
  "plan.links": [1, () => ({})],
  "plan.names": [1, () => ({})],
  "plan.mediaUse": [1, () => ({})],
  "plan.canGoBehind": [1, () => ({})],
  "plan.retimeGraphics": [1, (w) => ({ ops: w.list(w.int(1, 3), () => retimingOp(w)) })],
  "plan.views": [1, views],
  "plan.expand": [14, (w) => ({ ops: w.agentEdit(w.pick([1, 1, 2, 3])), looks: w.chance(0.7) ? PLUGIN_LOOKS : undefined })],
  "plan.fixes": [3, (w) => ({ ops: w.crowdedOps() })],
  "plan.difference": [2, (w) => ({ ops: w.ops().filter(isPossible) })],
  "plan.shapes": [1, shapes],
};

const ramp = (w: GestureWriter, item: string) => (w.chance(0.1) ? null : w.chance(0.4) ? w.pick([...RAMPS, "warp"]) : w.speedKeys(item));

function speedRamp(w: GestureWriter): Json {
  const item = w.item(w.chance(0.75) ? w.canRamp : IS_CLIP);
  return { item, ramp: ramp(w, item), overlays: w.maybe(0.3, () => true) };
}

const speedMaths: Write = (w) => {
  const item = w.chance(0.8) ? w.items.find((i) => i.speedKeys?.length) : undefined;
  const { duration, speedKeys, ...rest } = item ?? { ...w.found(w.item(HAS_MEDIA)), speedKeys: w.maybe(0.8, () => parts.speedKeys(w.rng, 90)) };
  const read = ({ speed, reverse, loop, in: from, id, type }: Json) => parts.without({ id, type, speed, reverse, loop, in: from });
  return {
    item: parts.without({ ...read(rest), duration, speedKeys }),
    at: [0, duration, duration / 3, -4, duration + 9, w.int(0, duration)],
    part: { from: w.int(-5, duration), duration: w.int(1, duration + 5) },
  };
};

const speedGestures: Readonly<Record<string, readonly [number, Write]>> = {
  "speed.set": [6, (w) => ({ item: w.item(w.chance(0.7) ? (i) => HAS_MEDIA(i) && w.kindOf(i) !== "image" : undefined), speed: speedOf(w), keepPitch: w.maybe(0.3, () => w.chance(0.5)), overlays: w.maybe(0.3, () => true) })],
  "speed.ramp": [6, speedRamp],
  "speed.reverse": [3, (w) => ({ item: w.item(w.chance(0.75) ? w.canRamp : IS_CLIP), on: w.chance(0.7) })],
  "speed.maths": [4, speedMaths],
  "speed.presets": [1, (w) => ({ duration: w.pick([1, 2, 3, 5, 24, 90, 611]) })],
  "speed.limits": [1, (w) => ({ seconds: [0, 0.5, w.rng.decimal(0, 30), 500] })],
};

const withLibrarySound = (project: Project, rng: Random): Project => ({
  ...project,
  media: project.media.map((m) => (m.kind === "audio" && rng.chance(0.15) ? { ...m, source: { module: "library.sounds", libraryId: SOUND.libraryId } } : m)),
});

/** A recording as it lies on the timeline before it's cut: screen, camera and voice in one group. */
function withTake(project: Project, rng: Random): Project {
  if (!rng.chance(0.25)) return project;
  const [start, duration] = [rng.int(0, 200), rng.int(30, 150)];
  const part = (id: string, type: string, media: string) =>
    parts.without({
      id,
      type,
      media,
      start: rng.chance(0.1) ? start + 7 : start,
      duration: rng.chance(0.15) ? duration - 9 : duration,
      group: "take-1",
      link: rng.chance(0.1) ? "take-link" : undefined,
      locked: rng.chance(0.05) || undefined,
    });
  const track = (kind: string, name: string, item: Json) => ({ id: `${item.id}-track`, kind, name, items: [item] });
  const pictures = [track("video", rng.pick(["Screen", "Extra"]), part("take-screen", "clip", "cam")), track("video", rng.pick(["Camera", "Extra"]), part("take-camera", "clip", "phone"))];
  const voice = track("audio", "Voice", part("take-voice", "audio", "cam"));
  return { ...project, tracks: [...rng.some(pictures, 0.8), ...project.tracks, voice] } as unknown as Project;
}

const WITHOUT_PROJECT = new Set(["speed.maths", "speed.presets", "plan.shapes"]);

function* drafts({ core, examples, seed }: Generation, rng: Random, family: string, table: typeof gestures): Generator<Draft> {
  const project = withTake(withLibrarySound(openedProject(core, randomProject(core, rng, examples)), rng), rng);
  const other = openedProject(core, randomProject(core, rng, examples));
  const define = `@${family}-${seed}`;
  yield { define, project };
  if (!project.tracks.some((t) => t.items.length)) return;
  const writer = new GestureWriter(core, rng, project, other, `p${seed}`);
  const choices = Object.entries(table).map(([fn, [weight]]) => [weight, fn] as const);
  for (let index = 0; index < GESTURES; index++) {
    const fn = rng.weighted(choices);
    const input = table[fn]![1](writer);
    if (!input) continue;
    const on = WITHOUT_PROJECT.has(fn) ? {} : { project: define };
    const covers = fn === "plan.expand" ? { covers: planCovers(input) } : {};
    yield { id: `${fn}.${seed}.${index}`, fn, input: { ...on, ...asJson(input) }, tolerance: "float-sum", ...covers };
  }
}

export function* planDrafts(generation: Generation, rng: Random): Generator<Draft> {
  yield* drafts(generation, rng, "plan", gestures);
  const { core, examples, seed } = generation;
  if (seed % 3 === 0) yield* elementDrafts(core, openedProject(core, randomProject(core, rng, examples)), seed);
}
export const speedDrafts = (generation: Generation, rng: Random) => drafts(generation, rng, "speed", speedGestures);
