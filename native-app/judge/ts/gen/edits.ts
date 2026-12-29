import type { Item, Op, Project, Track } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import * as parts from "./parts.ts";

type Json = Record<string, any>;
const { maybe, without } = parts;

export const OP_NAMES = [
  "insert_item",
  "update_item",
  "trim_item",
  "slip_item",
  "roll_edit",
  "split_item",
  "move_item",
  "delete_item",
  "set_transition",
  "nest_items",
  "unnest_item",
  "edit_sequence",
  "delete_sequence",
  "add_track",
  "update_track",
  "delete_track",
  "add_media",
  "update_media",
  "delete_media",
  "update_project",
  "resolve_review_notes",
] as const satisfies ReadonlyArray<Op["op"]>;
type OpName = (typeof OP_NAMES)[number];

const WEIGHTS: Readonly<Record<OpName, number>> = {
  insert_item: 9,
  update_item: 16,
  trim_item: 13,
  slip_item: 7,
  roll_edit: 7,
  split_item: 11,
  move_item: 12,
  delete_item: 6,
  set_transition: 7,
  nest_items: 4,
  unnest_item: 3,
  edit_sequence: 6,
  delete_sequence: 2,
  add_track: 2,
  update_track: 5,
  delete_track: 1,
  add_media: 2,
  update_media: 3,
  delete_media: 2,
  update_project: 6,
  resolve_review_notes: 2,
};

const IN_SEQUENCE: ReadonlyArray<OpName> = [
  "insert_item",
  "update_item",
  "trim_item",
  "split_item",
  "slip_item",
  "roll_edit",
  "move_item",
  "delete_item",
  "set_transition",
  "add_track",
  "update_track",
  "delete_track",
];

export class EditWriter {
  private readonly rng: Random;
  private readonly prefix: string;
  private count = 0;

  constructor(rng: Random, prefix: string) {
    this.rng = rng;
    this.prefix = prefix;
  }

  ops(project: Project): Array<Json> {
    const { rng } = this;
    const count = rng.weighted([
      [75, 1],
      [12, 2],
      [7, 3],
      [3, 4],
      [3, 5],
    ] as const);
    const ops = Array.from({ length: count }, () => this.op(project));
    if (rng.chance(0.012)) return [this.spoiled(rng.pick(ops))];
    if (rng.chance(0.03)) return this.linkedBatch(project) ?? ops;
    return rng.chance(0.01) ? (this.graphicDetour(project) ?? ops) : ops;
  }

  private newId(kind = "new") {
    this.count++;
    return `${this.prefix}-${kind}-${this.count}`;
  }

  private op(project: Project, allowed: ReadonlyArray<OpName> = OP_NAMES): Json {
    const name = this.rng.weighted(allowed.map((n) => [WEIGHTS[n], n] as const));
    return this.write(name, project, allowed === IN_SEQUENCE);
  }

  private write(name: OpName, project: Project, nested = false): Json {
    const { rng } = this;
    const track = rng.pick(project.tracks);
    const placed = this.anyItem(project);
    const item = placed?.item;
    const id = rng.chance(0.02) || !item ? "nobody" : item.id;
    const solo = rng.chance(0.15) ? { solo: true } : {};
    switch (name) {
      case "insert_item":
        return this.insert(track);
      case "update_item":
        return { op: name, item: id, set: this.itemFields(item, placed?.track), ...solo };
      case "trim_item":
        return { op: name, item: id, edge: rng.pick(["start", "end"]), frames: this.trimFrames(item), ...solo };
      case "slip_item":
        return { op: name, item: id, frames: this.offset(60, item?.in), ...solo };
      case "roll_edit":
        return { op: name, item: id, frames: this.offset(25, item?.duration) };
      case "split_item":
        return { op: name, item: id, at: this.frameIn(item), newId: rng.chance(0.02) ? id : this.newId("half"), ...solo };
      case "move_item":
        return { op: name, item: id, ...this.destination(project, placed), ...solo };
      case "delete_item":
        return { op: name, item: id };
      case "set_transition":
        return { op: name, item: this.mainItemId(project) ?? id, transition: rng.chance(0.2) ? null : this.transition() };
      case "nest_items":
        return this.nest(project);
      case "unnest_item":
        return { op: name, item: rng.chance(0.85) ? (this.sequenceItemId(project) ?? id) : id };
      case "edit_sequence":
        return this.editSequence(project, nested);
      case "delete_sequence":
        return { op: name, sequence: rng.pick([...(project.sequences ?? []).map((s) => s.id), "seq-9"]) };
      case "add_track":
        return this.addTrack(project);
      case "update_track":
        return { op: name, track: rng.chance(0.02) ? "no-track" : track.id, set: this.trackFields(project) };
      case "delete_track":
        return { op: name, track: rng.chance(0.05) ? "no-track" : track.id };
      case "add_media":
        return { op: name, media: this.media(project) };
      case "update_media":
        return { op: name, media: this.mediaId(project), set: this.mediaFields() };
      case "delete_media":
        return { op: name, media: this.mediaId(project) };
      case "update_project":
        return { op: name, set: this.projectFields(project) };
      case "resolve_review_notes":
        return this.resolveNotes(project);
    }
  }

  private anyItem(project: Project): { item: Item; track: Track } | undefined {
    const placed = project.tracks.flatMap((track) => track.items.map((item) => ({ item, track })));
    const linked = placed.filter(({ item }) => item.link || item.linkedTo);
    if (linked.length && this.rng.chance(0.2)) return this.rng.pick(linked);
    return placed.length ? this.rng.pick(placed) : undefined;
  }

  private mainItemId(project: Project): string | undefined {
    const items = project.tracks.find((t) => t.role === "main")?.items ?? [];
    return items.length && this.rng.chance(0.85) ? this.rng.pick(items).id : undefined;
  }

  private sequenceItemId(project: Project): string | undefined {
    const items = project.tracks.flatMap((t) => t.items.filter((i) => i.type === "sequence"));
    return items.length ? this.rng.pick(items).id : undefined;
  }

  private mediaId = (project: Project) => this.rng.pick([...project.media.map((m) => m.id), "no-media"]);

  private nonZero = (value: number) => value || 1;

  private offset(range: number, edge = 0): number {
    return this.nonZero(this.rng.chance(0.2) ? this.rng.pick([-edge, -edge - 1, edge, edge - 1, 1, -1]) : this.rng.int(-range, range));
  }

  private trimFrames(item: Item | undefined): number {
    const { rng } = this;
    const duration = item?.duration ?? 30;
    if (rng.chance(0.2)) return this.nonZero(rng.pick([duration - 1, duration, duration + 1, -(item?.in ?? 0), -(item?.in ?? 0) - 1, 1, -1]));
    if (rng.chance(0.15) && item?.keys?.length) return this.nonZero(rng.pick(item.keys).frame);
    return this.nonZero(rng.int(-40, Math.max(2, Math.floor(duration * 0.7))));
  }

  private frameIn(item: Item | undefined): number {
    const { rng } = this;
    const duration = item?.duration ?? 30;
    const marked = [...(item?.keys ?? []), ...(item?.gainKeys ?? []), ...(item?.speedKeys ?? [])].map((k) => k.frame).filter((f) => f > 0);
    if (rng.chance(0.15)) return Math.max(1, rng.pick([1, duration - 1, duration, duration + 1]));
    if (rng.chance(0.25) && marked.length) return rng.pick(marked);
    return rng.int(1, Math.max(1, duration - 1));
  }

  private destination(project: Project, placed: { item: Item; track: Track } | undefined): Json {
    const { rng } = this;
    if (!placed) return { start: 0 };
    const start = this.freeStart(placed.item);
    if (rng.chance(0.4)) return placed.track.role === "main" ? { index: rng.int(0, placed.track.items.length) } : { start };
    const alike = project.tracks.filter((t) => t.kind === placed.track.kind);
    const track = rng.pick(rng.chance(0.75) ? alike : project.tracks);
    if (track.role === "main") return without({ track: track.id, index: maybe(rng, 0.8, () => rng.int(0, track.items.length + 1)) });
    return without({ track: track.id, start: maybe(rng, 0.92, () => start) });
  }

  private freeStart(item: Item): number {
    const { rng } = this;
    if (rng.chance(0.5)) return Math.max(0, (item.start ?? 0) + rng.int(-30, 30));
    return rng.chance(0.5) ? rng.int(0, 400) : rng.int(400, 2000);
  }

  private transition(): Json {
    const { rng } = this;
    if (rng.chance(0.08)) return { module: rng.pick(["move.fade", "plugin.swirl"]), duration: 10 };
    return rng.chance(0.1) ? { module: "transition.iris", duration: rng.pick([1, 5, 31]) } : parts.transitionInto(rng);
  }

  private insert(track: Track): Json {
    const { rng } = this;
    const duration = rng.int(1, 120);
    const kind = rng.chance(0.93) ? track.kind : rng.pick(["video", "text", "audio"]);
    const id = rng.chance(0.03) ? track.id : this.newId();
    const place = track.role === "main" ? {} : { start: this.insertStart(track) };
    const item = { id, duration, ...place, ...this.content(kind, duration) };
    const index = track.role === "main" ? maybe(rng, 0.7, () => rng.int(0, track.items.length + 1)) : undefined;
    return without({ op: "insert_item", track: rng.chance(0.02) ? "no-track" : track.id, index, item });
  }

  private insertStart(track: Track): number {
    const end = Math.max(0, ...track.items.map((i) => (i.start ?? 0) + i.duration));
    return this.rng.chance(0.8) ? end + this.rng.int(0, 20) : this.rng.int(0, end);
  }

  private content(kind: string, duration: number): Json {
    const { rng } = this;
    if (kind === "audio")
      return without({
        type: "audio",
        media: rng.pick(parts.SOUNDS),
        in: rng.int(0, 300),
        fadeIn: maybe(rng, 0.3, () => 5),
        keys: maybe(rng, 0.05, () => parts.boxKeys(rng, duration)),
      });
    if (kind === "text") {
      if (rng.chance(0.2)) return { type: "captions", source: "cam", ...parts.captionFields(rng) };
      return without({
        type: "text",
        text: rng.pick(parts.TEXTS),
        animation: maybe(rng, 0.4, () => parts.animation(rng, duration)),
        gainKeys: maybe(rng, 0.04, () => parts.gainKeys(rng, duration)),
      });
    }
    return rng.weighted<() => Json>([
      [5, () => without({ type: "clip", media: rng.pick(parts.PICTURES), in: rng.int(0, 200), keys: maybe(rng, 0.4, () => parts.boxKeys(rng, duration)) })],
      [2, () => ({ type: "component", ...parts.component(rng) })],
      [1, () => without({ type: "graphic", src: "graphics/new.html", keys: maybe(rng, 0.2, () => parts.boxKeys(rng, duration)) })],
    ])();
  }

  private itemFields(item: Item | undefined, track: Track | undefined): Json {
    const { rng } = this;
    const duration = item?.duration ?? 60;
    const sounding = item?.type === "clip" || item?.type === "audio";
    const choices: ReadonlyArray<readonly [number, () => Json]> = [
      [4, () => ({ name: "Renamed" })],
      [6, () => ({ duration: rng.chance(0.2) ? rng.pick([1, duration + 1, 5000]) : rng.int(1, 200) })],
      [5, () => ({ transform: rng.chance(0.2) ? null : parts.transform(rng) })],
      [6, () => ({ keys: rng.chance(0.2) ? null : parts.boxKeys(rng, rng.chance(0.9) ? duration : duration + 40) })],
      [4, () => ({ animation: rng.chance(0.2) ? null : parts.animation(rng, duration) })],
      [item?.locked ? 25 : 3, () => ({ locked: rng.chance(item?.locked ? 0.1 : 0.5) ? true : rng.pick([null, false]) })],
      [2, () => ({ group: rng.chance(0.5) ? "pair" : null })],
      [track?.role === "main" ? 5 : 1, () => ({ gap: rng.chance(0.3) ? null : rng.int(0, 60) })],
      [track?.role === "main" ? 1 : 5, () => ({ start: rng.int(0, 600) })],
      [sounding ? 6 : 1, () => ({ gainKeys: rng.chance(0.2) ? null : parts.gainKeys(rng, duration) })],
      [sounding ? 6 : 0, () => ({ speed: rng.chance(0.2) ? null : rng.pick([0.5, 1.5, 2, 4]), ...(rng.chance(0.3) ? { duration: rng.int(5, 200) } : {}) })],
      [sounding ? 3 : 0, () => ({ in: rng.int(0, 900) })],
      [sounding ? 3 : 0, () => ({ media: rng.pick(parts.PICTURES) })],
      [sounding ? 4 : 0, () => ({ link: rng.chance(0.4) ? null : rng.pick(["link-1", "link-x"]) })],
      [sounding ? 3 : 0, () => ({ fadeIn: rng.int(0, duration), fadeOut: rng.int(0, duration) })],
      [sounding ? 3 : 0, () => ({ gainDb: rng.pick([-60, -6, 3, null]) })],
      [item?.type === "clip" ? 3 : 0, () => ({ speedKeys: rng.chance(0.3) ? null : parts.speedKeys(rng, duration) })],
      [item?.type === "clip" ? 2 : 0, () => ({ reverse: rng.chance(0.4) ? null : true })],
      [item?.type === "clip" ? 2 : 0, () => ({ effects: rng.chance(0.2) ? null : parts.clipEffects(rng) })],
      [item?.type === "clip" ? 2 : 0, () => rng.pick([{ loop: true }, { hold: true }, { mute: true }, { loop: null, hold: null, mute: null }])],
      [item?.type === "text" ? 5 : 0, () => ({ text: rng.pick(parts.TEXTS), style: parts.textStyle(rng) })],
      [item?.type === "graphic" ? 4 : 0, () => ({ skips: rng.chance(0.2) ? null : parts.skips(rng, duration) })],
      [item?.type === "captions" ? 6 : 0, () => parts.captionFields(rng)],
      [1, () => ({ colour: "red" })],
    ];
    const fields = rng.weighted(choices)();
    return rng.chance(0.15) ? { ...rng.weighted(choices)(), ...fields } : fields;
  }

  private nest(project: Project): Json {
    const { rng } = this;
    const items = project.tracks.find((t) => t.role === "main")?.items ?? [];
    const from = rng.int(0, Math.max(0, items.length - 1));
    const run = items.slice(from, from + rng.int(1, 3)).map((i) => i.id);
    const chosen = rng.chance(0.06) ? [...run].reverse() : run;
    return without({
      op: "nest_items",
      items: chosen.length ? chosen : ["nobody"],
      sequence: this.newId("seq"),
      item: this.newId("nested"),
      name: maybe(rng, 0.4, () => "Opening"),
    });
  }

  private editSequence(project: Project, nested: boolean): Json {
    const { rng } = this;
    const sequences = project.sequences ?? [];
    if (!sequences.length || rng.chance(0.03)) return { op: "edit_sequence", sequence: "seq-9", ops: [{ op: "delete_item", item: "nobody" }] };
    const sequence = rng.pick(sequences);
    const timeline = { ...project, tracks: sequence.tracks };
    const allowed = nested || rng.chance(0.95) ? IN_SEQUENCE : OP_NAMES;
    const ops = Array.from({ length: rng.pick([1, 1, 1, 2]) }, () => this.op(timeline, allowed));
    return { op: "edit_sequence", sequence: sequence.id, ops };
  }

  private addTrack(project: Project): Json {
    const { rng } = this;
    const kind = rng.pick(["video", "text", "audio"]);
    const track = without({
      id: rng.chance(0.05) ? project.tracks[0]!.id : this.newId("track"),
      kind,
      name: "Extra",
      role: maybe(rng, 0.04, () => "main"),
      items: maybe(rng, 0.5, () => []),
    });
    return without({ op: "add_track", track, index: maybe(rng, 0.6, () => rng.int(0, project.tracks.length + 1)) });
  }

  private trackFields(project: Project): Json {
    const { rng } = this;
    const under = rng.chance(0.9) ? rng.pick(project.tracks).id : "no-track";
    return rng.weighted<() => Json>([
      [2, () => ({ name: "Renamed track" })],
      [3, () => ({ hidden: rng.chance(0.5) ? true : null })],
      [3, () => ({ locked: rng.chance(0.4) ? true : null })],
      [4, () => ({ mixer: { gainDb: rng.pick([-60, -6, 3]), pan: rng.decimal(-1, 1), mute: rng.chance(0.2), solo: rng.chance(0.2) } })],
      [2, () => ({ mixer: { effects: [{ module: "audio.duck", params: { under: [under] } }] } })],
      [1, () => ({ mixer: null })],
      [0.4, () => ({ kind: rng.pick(["video", "text", "audio"]) })],
      [0.3, () => ({ role: rng.pick(["main", null]) })],
      [0.3, () => rng.pick<Json>([{ items: [] }, { id: "other" }])],
    ])();
  }

  private media(project: Project): Json {
    const { rng } = this;
    const id = rng.chance(0.1) ? rng.pick(project.media).id : this.newId("media");
    const probe = { frames: rng.int(1, 900), fps: 30, width: 1280, height: 720, hasAudio: rng.chance(0.5) };
    return without({ id, kind: rng.pick(["video", "image", "audio"]), name: `${id}.mp4`, path: `media/${id}.mp4`, probe: maybe(rng, 0.8, () => probe) });
  }

  private mediaFields(): Json {
    const { rng } = this;
    return rng.weighted<() => Json>([
      [3, () => ({ path: "media/other.mp4" })],
      [2, () => ({ name: "Take 2" })],
      [4, () => ({ probe: { frames: rng.pick([1, 300, 900, 9000]), hasAudio: rng.chance(0.7) } })],
      [1, () => ({ source: { module: rng.pick(["core.screen", "move.fade", "plugin.camera"]) } })],
      [1, () => rng.pick<Json>([{ probe: null }, { source: null }, { path: "" }, { path: null }])],
    ])();
  }

  private projectFields(project: Project): Json {
    const { rng } = this;
    const locked = project.sections?.find((s) => s.state === "locked");
    return rng.weighted<() => Json>([
      [2, () => ({ name: rng.pick(["Film", "Zażółć 🚀", "   ", "x".repeat(100), "x".repeat(101), "🚀".repeat(51)]) })],
      [2, () => ({ canvas: { ...project.canvas, fps: rng.pick(parts.FPS) } })],
      [1, () => ({ theme: rng.pick([null, { margin: 20 }]) })],
      [2, () => ({ markers: [{ frame: rng.pick([0, 30, 100000]) }] })],
      [2, () => ({ scenes: [{ id: rng.pick(["scene-1", "main"]), name: "One", start: 0, end: rng.pick([0, 20, 90000]) }] })],
      [3, () => ({ sections: this.sections(locked) })],
      [2, () => ({ master: rng.pick([null, { gainDb: -60 }, { gainDb: 3, loudness: { targetLufs: -14 } }]) })],
      [3, () => ({ motionBlur: rng.pick([null, { samples: 8 }, { on: true, shutter: 180 }, { on: null }, { on: null, samples: null, shutter: null }]) })],
      [2, () => ({ reviewNotes: [{ id: "note-1", frame: 4, text: "Too fast" }] })],
      [1, () => ({ checks: { disabled: ["text-size"] } })],
    ])();
  }

  private sections(locked: { id: string; start: number; end: number } | undefined): Array<Json> | null {
    const { rng } = this;
    const start = rng.int(0, 200);
    const fresh = { id: "section-9", start, end: start + rng.int(0, 90), state: rng.pick(["locked", "redo"]) };
    if (!locked || rng.chance(0.3)) return rng.chance(0.25) ? null : [fresh];
    return rng.pick([
      [{ ...locked, state: "locked" }],
      [{ ...locked, state: "redo" }],
      [{ ...locked, state: "locked", end: locked.end + 5 }],
      [{ ...locked, state: "locked" }, fresh],
    ]);
  }

  private resolveNotes(project: Project): Json {
    const { rng } = this;
    const notes = (project.reviewNotes ?? []).map((n) => n.id);
    const chosen = rng.some(notes, 0.5);
    const asked = rng.chance(0.1) || !chosen.length ? [...chosen, "note-9"] : chosen;
    return without({ op: "resolve_review_notes", notes: asked, resolved: maybe(rng, 0.5, () => rng.chance(0.4)) });
  }

  /** A ripple as the app sends one: delete and close, or replace a clip's middle, which linked sounds must follow. */
  private linkedBatch(project: Project): Array<Json> | undefined {
    const { rng } = this;
    const linked = project.tracks.flatMap((t) => t.items.filter((i) => i.link && i.duration > 8));
    if (!linked.length) return undefined;
    const item = rng.pick(linked);
    const from = rng.int(1, item.duration - 4);
    const length = rng.int(1, item.duration - from - 1);
    const [middle, rest] = [this.newId("half"), this.newId("half")];
    const cut = [
      { op: "split_item", item: item.id, at: from, newId: middle },
      { op: "split_item", item: middle, at: length, newId: rest },
    ];
    return [...cut, rng.chance(0.7) ? { op: "delete_item", item: middle } : { op: "update_item", item: middle, set: { media: "phone", in: 0 } }];
  }

  /** A field a graphic can't keep, gone again by the end of the edit: the ops between still see it. */
  private graphicDetour(project: Project): Array<Json> | undefined {
    const { rng } = this;
    const graphics = project.tracks.flatMap((t) => t.items.filter((i) => i.type === "graphic" && (i.in ?? 0) > 20));
    if (!graphics.length) return undefined;
    const { id } = rng.pick(graphics);
    const set = (speed: number | null) => ({ op: "update_item", item: id, set: { speed } });
    return [set(rng.pick([0.5, 1.5, 2])), { op: "trim_item", item: id, edge: "start", frames: -rng.int(1, 9) }, set(null)];
  }

  private spoiled(op: Json): Json {
    const { rng } = this;
    return rng.weighted<() => Json>([
      [2, () => ({ ...op, extra: 1 })],
      [2, () => ({ ...op, op: rng.pick(["explode", null, 4]) })],
      [2, () => Object.fromEntries(Object.entries(op).filter(([key], index) => key === "op" || index !== 1))],
      [2, () => ({ ...op, item: rng.pick(["Bad Id", "", 7, null]) })],
      [2, () => ({ op: "update_item", item: "a", set: JSON.parse(`{"${rng.pick(["__proto__", "constructor", "prototype"])}": 1}`) })],
      [1, () => ({ op: "update_item", item: "a", set: { id: "b" } })],
      [2, () => ({ op: "trim_item", item: "a", edge: rng.pick(["middle", "end"]), frames: rng.pick([0, "3", 1.5]) })],
      [1, () => ({ op: "update_project", set: rng.pick<Json>([{ format: "x" }, {}, { motionBlur: { samples: 99 } }]) })],
      [1, () => ({ op: "set_transition", item: "a", transition: { module: "transition.wipe" } })],
    ])();
  }
}
