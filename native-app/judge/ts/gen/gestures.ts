import type { Core, Item, Project, Track } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import { EditingSession } from "../answer/session.ts";
import { EditWriter } from "./edits.ts";
import * as parts from "./parts.ts";

type Json = Record<string, any>;
const { maybe, without } = parts;

export const MODULES = ["transition.crossfade", "transition.dip-to-black", "transition.wipe", "transition.push-left", "transition.flash", "transition.cut"] as const;
export const PROPERTIES = ["x", "y", "scale", "opacity", "maskX", "maskY", "maskW", "maskH"] as const;
export const RAMPS = ["montage", "hero", "bullet", "flashIn", "flashOut"] as const;
const LOOKS = ["text.big-title", "text.title", "text.lower-third", "text.kicker", "text.caption", "text.highlight", "text.mono-label"] as const;
export const PLUGIN_LOOKS = {
  "plugin.neon": {
    ...{ id: "plugin.neon", name: "Neon", description: "", size: 88, weight: 700, font: "sans", tracking: 0.02, lineHeight: 1.2, color: "#39ff14" },
    ...{ align: "center", x: 0.1, y: 0.4, w: 0.8, text: "Neon", uppercase: true },
    ...{ stroke: { color: "#000000", width: 0.04 }, shadow: { opacity: 0.5, blur: 0.2, y: 0.05 }, background: { radius: 0.1, color: "#222222" } },
    ...{ animation: { in: { module: "move.fade", seconds: 0.4 } }, with: [{ look: "text.kicker", text: "Tonight", dy: -0.12 }] },
  },
};

/** As the window has it: what opening does with old links is done. */
export function openedProject(core: Core, project: Project): Project {
  return asJson(new EditingSession(core, project).run({ do: "convertLinks" }).project);
}

/** Whether an edit can hold it: the planners show anything for a new item, track or piece that isn't one. */
export function isPossible(op: Json): boolean {
  if (op.op === "split_item") return op.newId !== op.item;
  if (op.op === "add_track") return typeof op.track === "object";
  return op.op !== "insert_item" || typeof op.item === "object";
}

/** Writes what a hand or an agent asks of the planners, on one project. */
export class GestureWriter {
  readonly project: Project;
  readonly core: Core;
  readonly rng: Random;
  private readonly other: Project;
  private readonly edits: EditWriter;
  readonly items: ReadonlyArray<Item>;
  readonly tracks: ReadonlyArray<Track>;
  private readonly starts: ReadonlyMap<string, number>;
  private readonly end: number;

  constructor(core: Core, rng: Random, project: Project, other: Project, prefix: string) {
    this.core = core;
    this.rng = rng;
    this.project = project;
    this.other = other;
    this.edits = new EditWriter(rng, prefix);
    this.tracks = project.tracks;
    this.items = project.tracks.flatMap((t) => t.items);
    const { starts, duration } = core.timeline.layout(project);
    this.starts = starts;
    this.end = duration;
  }

  /** An item, most often one that `wanted` takes. */
  item(wanted: (item: Item) => boolean = () => true): string {
    const { rng } = this;
    if (rng.chance(0.01)) return "gone";
    const fitting = this.items.filter(wanted);
    return rng.pick(fitting.length && rng.chance(0.93) ? fitting : this.items).id;
  }

  /** An item that `wanted` takes. Undefined when there is none, but for a few askings with a wrong one. */
  fit(wanted: (item: Item) => boolean): string | undefined {
    return this.items.some(wanted) || this.rng.chance(0.08) ? this.item(wanted) : undefined;
  }

  found = (id: string) => this.items.find((i) => i.id === id) ?? this.items[0]!;
  hasLocks = () => this.tracks.some((t) => t.locked || t.items.some((i) => i.locked));
  startOf = (id: string) => this.starts.get(id) ?? 0;
  main = () => this.tracks.find((t) => t.role === "main")!;
  isOnMain = (item: Item) => this.main().items.includes(item);
  /** A main clip that an overlay starts over, one that follows it. */
  isUnderOverlay = (item: Item) => {
    const from = this.startOf(item.id);
    const isOver = (i: Item) => !this.isOnMain(i) && !i.link && i.type !== "captions" && this.startOf(i.id) >= from && this.startOf(i.id) < from + item.duration;
    return this.isOnMain(item) && this.items.some(isOver);
  };
  hasSound = (item: Item) => this.core.audio.soundMedia(this.project, item) !== undefined;
  isLinked = (item: Item) => !!item.link;
  isPicture = (item: Item) => item.type === "clip";
  isOutOfSync = (item: Item) => !!this.core.planners.arrange.linkDrift(this.project, item.id);
  canRamp = (item: Item) => !item.loop && !item.hold && !item.link && this.kindOf(item) === "video";
  kindOf = (item: Item) => (item.type === "clip" ? this.project.media.find((m) => m.id === item.media)?.kind : undefined);

  selection(least = 1): Array<string> {
    const { rng } = this;
    const first = this.item();
    const near = this.items.filter((i) => Math.abs(this.startOf(i.id) - this.startOf(first)) < 200).map((i) => i.id);
    const from = rng.chance(0.5) ? near : this.items.map((i) => i.id);
    const count = Math.max(least, rng.weighted([[4, 1], [4, 2], [3, 3], [1, 6]] as const));
    const more = Array.from({ length: count - 1 }, () => rng.pick(from.length ? from : [first]));
    if (rng.chance(0.25)) more.push(...this.core.planners.edit.withLinkMates(this.project, first).slice(1));
    if (rng.chance(0.1)) more.push(...this.core.planners.edit.withGroups(this.project, [first]).slice(1));
    return rng.chance(0.05) ? [first, first, ...more] : [...new Set([first, ...more])];
  }

  track(kind?: string): string {
    const { rng } = this;
    if (rng.chance(0.01)) return "gone";
    const fitting = this.tracks.filter((t) => t.kind === kind);
    return rng.pick(fitting.length && rng.chance(0.85) ? fitting : this.tracks).id;
  }

  /** A track the item can go on, most often. */
  trackFor = (item: string) => this.track(this.found(item).type === "audio" ? "audio" : this.found(item).type === "text" ? this.rng.pick(["text", "video"]) : "video");

  /** A moment a hand points at: near an edge, or anywhere. */
  moment(): number {
    const { rng } = this;
    const { id, duration } = rng.pick(this.items);
    const edge = this.startOf(id) + rng.pick([0, duration, Math.floor(duration / 2), rng.int(0, duration)]);
    const at = rng.weighted([[6, edge + rng.pick([0, 0, 1, -1, rng.int(-20, 20)])], [2, rng.int(0, this.end + 60)], [1, 0]] as const);
    return rng.chance(0.3) ? at + rng.decimal(-0.9, 0.9) : at;
  }

  /** How far a hand goes. */
  distance(): number {
    const { rng } = this;
    const far = rng.weighted([[3, rng.int(-8, 8)], [4, rng.int(-60, 60)], [2, rng.int(-400, 400)], [1, rng.int(-3000, 3000)]] as const);
    return rng.chance(0.25) ? far + rng.decimal(-0.9, 0.9) : far;
  }

  snap(): Json | undefined {
    const { rng } = this;
    return maybe(rng, 0.6, () => {
      const pixelsPerFrame = rng.pick([0.1, 0.5, 1, 2, 6]);
      return without({ playhead: this.moment(), threshold: 6 / pixelsPerFrame, pixelsPerFrame, beats: maybe(rng, 0.4, () => this.beats()) });
    });
  }

  beats(): Json {
    const { rng } = this;
    const heard = this.project.media.filter((m) => m.kind !== "image" && rng.chance(0.6));
    return Object.fromEntries(
      heard.map((m) => {
        const [gap, first] = [rng.pick([0.02, 0.25, 0.5, 0.6]), rng.decimal(0, 0.5)];
        return [m.id, Array.from({ length: rng.int(0, 60) }, (_, index) => Number((first + index * gap).toFixed(4)))];
      }),
    );
  }

  media(kinds: ReadonlyArray<string> = ["video", "image", "audio"]): string {
    const { rng } = this;
    const { media } = this.project;
    if (rng.chance(0.01) || !media.length) return "gone";
    const fitting = media.filter((m) => kinds.includes(m.kind));
    return rng.pick(fitting.length ? fitting : media).id;
  }

  part(): Json | undefined {
    return maybe(this.rng, 0.3, () => ({ in: this.rng.int(0, 200), frames: this.rng.int(1, 200) }));
  }

  gainKeyed = (item: Item) => !!item.gainKeys?.length && this.hasSound(item);

  key(item: string): number {
    const { rng } = this;
    const { keys, duration } = this.found(item);
    return keys?.length && rng.chance(0.7) ? rng.pick(keys).frame : rng.int(0, duration);
  }

  decibels(): number {
    const { rng } = this;
    return rng.pick([0, -60, 12, rng.decimal(-70, 20), rng.decimal(-12, 6)]);
  }

  ops(): Array<Json> {
    return asJson(this.edits.ops(this.project) as Array<Json>);
  }

  /** Ops an agent planned without looking: they leave items over each other or longer than their media. */
  crowdedOps(): Array<Json> {
    const { rng } = this;
    const crowd = () => {
      const item = this.item((i) => !this.isOnMain(i));
      const { duration } = this.found(item);
      return rng.pick<Json>([
        { op: "move_item", item, start: Math.max(0, Math.floor(this.moment())) },
        { op: "move_item", item, track: this.trackFor(item), start: Math.max(0, Math.floor(this.moment())) },
        { op: "update_item", item, set: { duration: duration * rng.pick([2, 5]) } },
        { op: "insert_item", track: this.track("video"), item: { id: `crowd-${rng.int(1, 99)}`, type: "clip", media: this.media(["video"]), in: rng.int(0, 900), duration: rng.int(20, 900), start: Math.floor(Math.max(0, this.moment())) } },
        { op: "slip_item", item, frames: rng.pick([-900, 900, 5000]) },
        ...this.ops(),
      ]);
    };
    return Array.from({ length: rng.int(1, 3) }, crowd);
  }

  /** Items copied here or in another project. */
  copied(): Array<Json> {
    const { rng } = this;
    const { copyItems } = this.core.planners.clipboard;
    if (rng.chance(0.75)) return asJson(copyItems(this.project, this.selection()) as unknown as Array<Json>);
    const others = this.other.tracks.flatMap((t) => t.items.map((i) => i.id));
    return asJson(copyItems(this.other, rng.some(others, 0.3)) as unknown as Array<Json>);
  }

  speedKeys(item: string): Array<Json> {
    const { rng } = this;
    const { duration } = this.found(item);
    return Array.from({ length: rng.int(rng.chance(0.05) ? 0 : 1, 4) }, () =>
      without({
        frame: rng.chance(0.03) ? 3.5 : rng.int(0, duration * 2),
        speed: rng.chance(0.03) ? 12 : rng.pick([0.1, 0.25, 0.5, 1, 1.7, 3, 10]),
        ease: maybe(rng, 0.6, () => rng.pick(parts.EASES)),
      }),
    );
  }

  /** Stays clear of what the TypeScript planner breaks on or leaves half done (FORMAT.txt, PLAN). */
  agentEdit(count: number): Array<Json> {
    const { rng } = this;
    const ops = this.list(count, () => this.agentOp());
    if (count === 1 && rng.chance(0.03)) {
      const [op] = ops;
      const removable = Object.keys(op).filter((key) => key !== "op" && !(op.op === "insert_item" && key === "item"));
      delete op[rng.pick(removable)];
    }
    const isSped = (item: string) => ops.some((op) => op.op === "set_speed" && op.item === item);
    const added = new Set<string>();
    const kept = count === 1 ? ops : ops.filter(isPossible);
    return kept.filter((op) => {
      const id = op.item?.id;
      const isAddedTwice = id !== undefined && added.has(id);
      added.add(id);
      return !isAddedTwice && !(op.op === "replace_range" && isSped(op.item));
    });
  }

  private agentOp(): Json {
    const { rng } = this;
    const make = rng.weighted<() => Json>([
      [6, () => this.placeItem()],
      [4, () => this.insertText()],
      [3, () => this.trimmedTransition()],
      [3, () => ({ op: "put_on_main", item: this.item((i) => !this.isOnMain(i) && this.isPicture(i)), frame: maybe(rng, 0.5, () => Math.floor(this.moment())) })],
      [3, () => ({ op: "detach_audio", item: this.item((i) => this.isPicture(i) && this.hasSound(i)), id: maybe(rng, 0.3, () => rng.pick(["own-sound", "cam"])), track: maybe(rng, 0.3, () => this.track("audio")) })],
      [4, () => this.setSpeed()],
      [3, () => ({ op: "replace_range", ...this.replacement() })],
      [2, () => ({ op: "insert_item", track: this.main().id, item: { id: `new-${rng.int(1, 99)}`, type: "clip", media: this.media(["video"]), in: rng.int(0, 50), duration: rng.int(20, 90) } })],
      [3, () => rng.pick(this.ops())],
    ])();
    const op = without(make);
    return rng.chance(0.03) ? { ...op, extra: 1, more: true } : op;
  }

  private setSpeed(): Json {
    const { rng } = this;
    const item = this.item(rng.chance(0.7) ? this.canRamp : this.isPicture);
    const speed = maybe(rng, 0.5, () => rng.pick([0.5, 2, 1.25, 1, 20, "fast"]));
    const ramp = maybe(rng, 0.35, () => rng.pick([null, rng.pick(RAMPS), "loop", this.speedKeys(item), [{ frame: 0, speed: 2, curve: "in" }]]));
    const keepPitch = maybe(rng, 0.2, () => rng.pick([true, false, 1]));
    const reverse = maybe(rng, 0.35, () => rng.pick([true, true, false, "yes"]));
    const isTimed = speed !== undefined || ramp !== undefined;
    return { op: "set_speed", item, speed, ramp, keepPitch, reverse: isTimed && this.hasLocks() ? undefined : reverse };
  }

  private placeItem(): Json {
    const { rng } = this;
    const isMove = rng.chance(0.35);
    const id = this.item();
    const audio = rng.chance(0.35);
    const item = without({
      id: rng.chance(0.08) ? this.item() : `placed-${rng.int(1, 60)}`,
      type: audio ? "audio" : "clip",
      media: this.media(audio ? ["audio"] : ["video", "image"]),
      in: maybe(rng, 0.4, () => rng.int(0, 60)),
      start: maybe(rng, 0.2, () => rng.int(0, 300)),
      duration: rng.chance(0.03) ? 0 : rng.int(5, 150),
    });
    return {
      op: "place_item",
      track: maybe(rng, isMove ? 0.6 : 0.97, () => (isMove ? this.trackFor(id) : this.track(audio ? "audio" : "video"))),
      item: isMove ? id : item,
      start: maybe(rng, 0.85, () => this.moment()),
      index: maybe(rng, 0.15, () => rng.int(0, 6)),
      place: rng.chance(0.03) ? "over" : rng.pick(["after", "free-track", "ripple"]),
    };
  }

  private insertText(): Json {
    const { rng } = this;
    const duration = rng.int(1, 150);
    return {
      op: "insert_text",
      look: rng.weighted([[12, rng.pick(LOOKS)], [3, "plugin.neon"], [1, "text.none"]] as const),
      text: maybe(rng, 0.7, () => rng.pick(parts.TEXTS)),
      start: rng.chance(0.04) ? 2.5 : Math.floor(Math.max(0, this.moment())),
      duration,
      id: maybe(rng, 0.3, () => rng.pick([`words-${rng.int(1, 9)}`, this.item()])),
      style: maybe(rng, 0.3, () => rng.pick<Json>([{ size: 72, color: "#ff0000" }, { stroke: false }, { background: false, weight: 400 }])),
      transform: maybe(rng, 0.3, () => rng.pick([{ x: 100 }, { x: 40, y: 80, w: 600 }])),
      animation: maybe(rng, 0.3, () => rng.pick([null, { in: { module: "move.fade", duration: 5 } }])),
      alone: maybe(rng, 0.2, () => rng.chance(0.7)),
    };
  }

  private trimmedTransition(): Json {
    const { rng } = this;
    const transition = { module: rng.pick(MODULES), duration: rng.pick([4, 7, 10, 20, 31]) };
    const item = this.item((i) => this.isOnMain(i));
    return { op: "set_transition", item, transition: rng.chance(0.05) ? null : transition, allowTrim: maybe(rng, 0.6, () => rng.pick([true, true, true, false, "yes"])) };
  }

  replacement(): Json {
    const { rng } = this;
    const item = this.item((i) => i.type === "clip" || i.type === "audio");
    const start = this.startOf(item);
    const { duration } = this.found(item);
    const from = start + rng.pick([0, rng.int(0, duration), rng.int(0, Math.ceil(duration / 2))]);
    const to = rng.pick([start + duration, from + rng.int(-2, duration), from + rng.int(1, 20)]);
    return without({
      item,
      from,
      to,
      media: this.media(this.found(item).type === "audio" ? ["audio", "video"] : ["video", "image"]),
      in: maybe(rng, 0.5, () => rng.int(0, 400)),
      id: maybe(rng, 0.2, () => rng.pick(["piece", this.item()])),
    });
  }

  pick = <T>(values: ReadonlyArray<T>) => this.rng.pick(values);
  chance = (share: number) => this.rng.chance(share);
  int = (low: number, high: number) => this.rng.int(low, high);
  maybe = <T>(share: number, make: () => T) => maybe(this.rng, share, make);
  list = <T>(count: number, make: () => T) => Array.from({ length: count }, make);
}
