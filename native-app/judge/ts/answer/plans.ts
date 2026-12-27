import type { Core, Item, Op, Project } from "../lib/core.ts";
import { EditingSession, Refused } from "./session.ts";

type Json = Record<string, any>;
type Answerer = (core: Core, input: Json, project: Project) => unknown;

/** Keys in the order they are written: "item(id,type,transform(x,y))". The file of a project keeps it. */
function keyOrder(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(keyOrder).join(",")}]`;
  if (!value || typeof value !== "object") return "";
  const keys = Object.entries(value).filter(([, v]) => v !== undefined);
  return `(${keys.map(([key, v]) => key + keyOrder(v)).join(",")})`;
}

const nestedOrder = (op: object) =>
  Object.entries(op)
    .filter(([, value]) => value && typeof value === "object")
    .map(([key, value]) => key + keyOrder(value));

/** What the server makes of the ops, and what the window shows while they are only planned. */
function done(core: Core, project: Project, ops: ReadonlyArray<unknown>, agent: boolean) {
  const draft = agent ? {} : core.planners.edit.draftOf(project, ops as ReadonlyArray<Op>);
  const refused = "problem" in draft ? { draft: draft.problem } : {};
  const session = new EditingSession(core, project);
  try {
    const { project: after } = session.run({ do: "edit", ops, ...(agent ? { agent: { turnId: "turn-1" } } : {}) });
    return { ...refused, patch: core.patches.diff(project, after) };
  } catch (error) {
    if (!(error instanceof Refused)) throw error;
    return { ...refused, refusal: error.refusal };
  }
}

export function planned(core: Core, project: Project, plan: any, agent = false): unknown {
  if (!plan || "problem" in plan) return plan || null;
  const { ops, ...rest } = plan;
  if (!ops.length) return { ...rest, ops };
  return { ...rest, ops, order: ops.map(nestedOrder), done: done(core, project, ops, agent) };
}

const itemOf = (core: Core, project: Project, id: string) => core.planners.edit.findItem(project, id)?.item;

const beatsOf = (snap: Json) => (snap.beats ? { beats: new Map(Object.entries<Array<number>>(snap.beats)), ppf: snap.pixelsPerFrame } : undefined);

/** What a dragged item snaps to: what the window looks for on every move of the pointer. */
function snapFor(core: Core, project: Project, { snap }: Json, moving: ReadonlyArray<string>) {
  if (!snap) return undefined;
  const targets = core.planners.edit.snapTargets(project, snap.playhead, new Set(moving), beatsOf(snap));
  return { targets, threshold: snap.threshold };
}

function trimSnapFor(core: Core, project: Project, { snap, item, edge }: Json) {
  if (!snap) return undefined;
  return { targets: core.planners.edit.trimSnapTargets(project, snap.playhead, item, edge, beatsOf(snap)), threshold: snap.threshold };
}

function onNewTrack(core: Core, project: Project, input: Json) {
  const { edit } = core.planners;
  const item = itemOf(core, project, input.item);
  const over = input.over === undefined ? undefined : project.tracks.find((t) => t.id === input.over);
  const index = item && over ? edit.newTrackIndexOver(project, item, over) : undefined;
  if (input.over !== undefined && index === undefined) return undefined;
  const place = index === undefined ? input.side : { index };
  return edit.planMoveToNewTrack(project, input.item, place, input.start, snapFor(core, project, input, [input.item]));
}

function trimmed(core: Core, project: Project, input: Json) {
  const { edit } = core.planners;
  const plan = edit.planTrim(project, input.item, input.edge, input.by, trimSnapFor(core, project, input));
  return withOverlays(core, project, input, plan);
}

/** What lies over a clip follows it, where the window has that switched on. */
function withOverlays(core: Core, project: Project, { item, overlays }: Json, plan: any) {
  const { edit } = core.planners;
  const isMain = edit.findItem(project, item)?.track.role === "main";
  return overlays && isMain && !("problem" in plan) ? edit.withOverlayRipple(project, plan) : plan;
}

const alone = (core: Core, plan: any, { item, alone }: Json) => (alone && !("problem" in plan) ? core.planners.edit.soloPlan(plan, item) : plan);

function rolled(core: Core, project: Project, { item, by, atStart }: Json) {
  const { edit } = core.planners;
  const placed = edit.findItem(project, item);
  return placed && edit.planRoll(project, edit.rollTarget(placed, atStart), by);
}

function bladed(core: Core, project: Project, input: Json) {
  const { edit } = core.planners;
  const snap = input.snap && { playhead: input.snap.playhead, threshold: input.snap.threshold, beats: beatsOf(input.snap) };
  const at = edit.bladeFrame(project, input.item, input.frame, snap);
  const plan = edit.planBladeSplit(project, input.item, at.frame, input.alone);
  return "problem" in plan ? plan : { ...plan, at };
}

function deleted(core: Core, project: Project, { items }: Json) {
  const { edit, clipboard } = core.planners;
  return items.length === 1 ? edit.planDelete(project, items[0]) : clipboard.planDeleteMany(project, items);
}

function gaps(core: Core, project: Project, { frames }: Json) {
  const { arrange } = core.planners;
  return project.tracks.map(({ id, items }) => ({
    all: arrange.trackGaps(project, id),
    at: frames.map((frame: number) => arrange.gapAt(project, id, frame) ?? null),
    before: items.map((item) => arrange.gapBefore(project, id, item.id) ?? null),
  }));
}

function cuts(core: Core, project: Project, { frame, modules, wanted }: Json) {
  const { edit } = core.planners;
  const shown = ({ item, prev, index, frame }: any) => ({ item: item.id, previous: prev.id, index, frame });
  const nearest = edit.nearestCut(project, frame);
  const all = edit.mainCuts(project);
  const fits = all.flatMap(({ item }: any) => modules.map((module: string) => edit.cutFit(project, item.id, module, wanted)));
  return { cuts: all.map(shown), nearest: nearest ? shown(nearest) : null, fits };
}

function stretched(core: Core, project: Project, { item, frame }: Json) {
  const { edit } = core.planners;
  const placed = edit.findItem(project, item);
  const module = placed?.item.transitionIn?.module;
  if (!placed || !module) return undefined;
  return edit.planSetTransition(project, item, { module, duration: Math.max(1, Math.round(2 * Math.abs(frame - placed.start))) });
}

function selection(core: Core, project: Project, { items }: Json) {
  const { edit } = core.planners;
  return {
    withGroups: edit.withGroups(project, items),
    isLinkSelection: edit.isLinkSelection(project, items),
    withMates: items.map((id: string) => (edit.findItem(project, id) ? edit.withLinkMates(project, id) : null)),
  };
}

function snapping(core: Core, project: Project, input: Json) {
  const { edit } = core.planners;
  const { snap, moving, trims, frame } = input;
  const beats = beatsOf(snap);
  return {
    moving: edit.snapTargets(project, snap.playhead, new Set<string>(moving), beats),
    trimming: trims.map(({ item, edge }: Json) => edit.trimSnapTargets(project, snap.playhead, item, edge, beats)),
    playhead: edit.snapPlayhead(project, frame, beats, snap.threshold),
    beats: project.tracks.flatMap((t) => t.items.map((item) => edit.visibleBeats(project, item, beats?.beats.get(item.media ?? ""), snap.pixelsPerFrame))),
  };
}

function duplicated(core: Core, project: Project, { items }: Json) {
  const { edit, clipboard } = core.planners;
  const copied = clipboard.copyItems(project, items);
  if (!copied.length) return undefined;
  const ends = items.map((id: string) => edit.findItem(project, id)).map((placed: any) => (placed ? placed.start + placed.item.duration : -Infinity));
  return clipboard.planPaste(project, copied, Math.max(...ends));
}

function editPoints(core: Core, project: Project, { frames }: Json) {
  const { clipboard } = core.planners;
  return {
    all: clipboard.editPoints(project),
    next: frames.map((frame: number) => clipboard.nextEditPoint(project, frame, 1) ?? null),
    previous: frames.map((frame: number) => clipboard.nextEditPoint(project, frame, -1) ?? null),
  };
}

function keys(core: Core, project: Project, { frame, items }: Json) {
  const { clip } = core.planners;
  const props = Object.keys(clip.PROP_NAMES) as Array<Parameters<typeof clip.keyState>[1]>;
  const ofItem = (item: Item) => {
    const frames = clip.keyFrames(item);
    return {
      frames,
      eases: frames.map((at) => clip.keyEase(item, at) ?? null),
      states: [...frames, 3].map((at) => props.map((prop) => clip.keyState(item, prop, at))),
    };
  };
  return {
    items: project.tracks.flatMap((t) => t.items.filter((item) => item.keys).map(ofItem)),
    next: clip.nearbyKey(project, frame, 1, items) ?? null,
    previous: clip.nearbyKey(project, frame, -1, items) ?? null,
  };
}

function volumeLine(core: Core, project: Project, { item, locals, levels, heights }: Json) {
  const { sound } = core.planners;
  const found = itemOf(core, project, item)!;
  return { volumes: locals.map((at: number) => sound.envelopeDbAt(found, at)), heights: levels.map(sound.levelY), levels: heights.map(sound.yLevel) };
}

function links(core: Core, project: Project) {
  const { arrange } = core.planners;
  return project.tracks.flatMap((t) =>
    t.items.map((item) => {
      const drift = arrange.linkDrift(project, item.id);
      return drift === undefined ? null : { drift, label: arrange.driftLabel(drift) };
    }),
  );
}

function names(core: Core, project: Project) {
  const { project: shown } = core.planners;
  const codes = shown.trackCodes(project);
  return {
    items: project.tracks.flatMap((t) => t.items.map((item) => shown.itemLabel(project, item))),
    tracks: shown.displayTracks(project).map((t) => t.id),
    codes: project.tracks.map((t) => codes.get(t.id)),
  };
}

function mediaUse(core: Core, project: Project) {
  const { media } = core.planners;
  return {
    used: [...media.usedMediaIds(project)].sort(),
    uses: project.media.map(({ id }) => media.mediaUses(project, id).map((use) => use.item.id)),
    videoEnd: media.videoEnd(project),
  };
}

function placed(core: Core, project: Project, { media, frame, track, imageSeconds, part }: Json) {
  const files = media.map((id: string) => project.media.find((m) => m.id === id)!);
  const { arrange } = core.planners;
  const at = { frame, track, imageSeconds, range: part };
  return arrange.planPlaceMedia(project, files, at, arrange.takenIds(project));
}

function replacedMarks(core: Core, project: Project, { media, marks, selected, from }: Json) {
  return core.planners.replace.planReplaceMarks(project, media, { markIn: marks[0] ?? undefined, markOut: marks[1] ?? undefined, selected }, from);
}

function retimed(core: Core, project: Project, { ops }: Json) {
  const { graphics } = core.planners;
  const { ops: all, retimed: done } = graphics.withGraphicRetime(project, ops);
  return { ops: all, order: all.map(nestedOrder), graphics: done, notes: graphics.retimeNotes(done, project.canvas.fps) };
}

function views(core: Core, project: Project, { marks, selected, shares, slips, starts }: Json) {
  const { slip, spans, filmstrip } = core.planners;
  const { fps } = project.canvas;
  const [markIn, markOut] = marks;
  const [first, ...also] = selected;
  const windowOf = (item: Item) => {
    const subject = slip.slipSubject(project, item.id, true);
    if (!subject) return null;
    const { total, from, span, lo, hi, readOnly } = subject;
    return {
      ...{ total, from, span, lo, hi, readOnly },
      windows: slips.map((by: number) => slip.windowStart(subject, by)),
      offsets: starts.map((start: number) => slip.offsetFor(subject, start)),
    };
  };
  const media = (item: Item) => project.media.find((m) => m.id === item.media);
  const secondsOf = (item: Item) => (media(item)?.probe?.frames ?? 0) / fps;
  const clips = project.tracks.flatMap((t) => t.items.filter((item) => item.type === "clip"));
  return {
    ...spans.exportSpans(project, { markIn: markIn ?? undefined, markOut: markOut ?? undefined, selected: first, also }),
    slips: project.tracks.flatMap((t) => t.items.map(windowOf)),
    seconds: clips.map((item) => shares.map((share: number) => filmstrip.mediaTimeAt(item, fps, share * 100, 100, secondsOf(item)))),
  };
}

function speedAll(core: Core, project: Project, { items, speed }: Json) {
  const { multi, arrange } = core.planners;
  const plan = multi.planForAll(
    project,
    items,
    (p, id) => arrange.planSetSpeed(p, id, speed),
    (count) => `Speed of ${count} items`,
  );
  return "problem" in plan ? plan : { ...plan, ids: plan.ids };
}

function fixes(core: Core, project: Project, { ops }: Json) {
  const { agentPlace } = core.planners;
  const after = agentPlace.projectAfter(project, ops);
  return agentPlace.refusalFixes(project, ops, core.rules.timelineProblems(after));
}

function difference(core: Core, project: Project, { ops }: Json) {
  const { agentPlace } = core.planners;
  return agentPlace.projectDiff(project, agentPlace.projectAfter(project, ops));
}

const shapes = (core: Core, { texts, ops }: Json) => ({ hint: core.planners.shapes.shapeHint(...texts), unknown: core.planners.shapes.unknownOp(ops) ?? null });

function speedMaths(core: Core, { item, at, part }: Json) {
  const { speed } = core.planners;
  const keys = item.speedKeys ?? [];
  return {
    at: at.map((local: number) => ({
      speed: speed.speedAt(item, local),
      source: speed.sourceFrames(item, local),
      local: speed.localForSource(item, local),
      whole: speed.inShift(item, local),
    })),
    part: speed.trimSpeedKeys(speed.shiftSpeedKeys(keys, part.from), part.duration),
    preset: speed.presetOf(keys, item.duration) ?? null,
  };
}

const presets = (core: Core, { duration }: Json) => {
  const { RAMP_PRESETS, presetKeys } = core.planners.speed;
  return Object.entries(RAMP_PRESETS).map(([id, preset]) => ({ id, label: preset.label, keys: presetKeys(preset, duration) }));
};

function speedLimits(core: Core, project: Project, { seconds }: Json) {
  const { speed } = core.planners;
  return project.tracks.flatMap((t) =>
    t.items.map((item) => ({
      reverse: speed.reverseProblem(project, item) ?? null,
      ramp: speed.rampProblem(project, item) ?? null,
      locals: item.media ? seconds.map((at: number) => speed.localAtSeconds(project, item, at)) : [],
    })),
  );
}

type Planner = (core: Core, input: Json, project: Project) => unknown;

/** Planners: their answer goes through `planned`. */
const PLANNERS: Readonly<Record<string, Planner>> = {
  "plan.move": (core, input, project) =>
    alone(core, core.planners.edit.planMove(project, input.item, input.track, input.start, snapFor(core, project, input, [input.item])), input),
  "plan.moveToNewTrack": (core, input, project) => onNewTrack(core, project, input),
  "plan.layer": (core, { item, step }, project) => core.planners.edit.planLayer(project, item, step),
  "plan.moveGroup": (core, input, project) =>
    core.planners.edit.planGroupMove(project, input.items, input.by, input.lanesDown, input.lanes, snapFor(core, project, input, input.items)),
  "plan.trim": (core, input, project) => alone(core, trimmed(core, project, input), input),
  "plan.trimGroup": (core, input, project) =>
    core.planners.edit.planGroupTrim(project, input.item, input.edge, input.by, trimSnapFor(core, project, input)),
  "plan.slip": (core, input, project) => alone(core, core.planners.slipRoll.planSlipBy(project, input.item, input.by), input),
  "plan.slipDrag": (core, { item, by }, project) => core.planners.edit.planSlip(project, item, by),
  "plan.roll": (core, input, project) => rolled(core, project, input),
  "plan.split": (core, { items, frame }, project) => core.planners.edit.planSplit(project, items[0], frame, items.slice(1)),
  "plan.splitAll": (core, { frame }, project) => core.planners.edit.planSplitAll(project, frame),
  "plan.blade": (core, input, project) => bladed(core, project, input),
  "plan.delete": (core, input, project) => deleted(core, project, input),
  "plan.deleteClosingUp": (core, { items }, project) => core.planners.edit.planRippleDelete(project, items),
  "plan.closeGap": (core, { track, next }, project) => core.planners.arrange.planCloseGap(project, track, next),
  "plan.group": (core, { items, on }, project) => core.planners.edit.planGrouping(project, items, on),
  "plan.nest": (core, { items }, project) => core.planners.edit.planNest(project, items),
  "plan.unnest": (core, { item }, project) => core.planners.edit.planUnnest(project, item),
  "plan.setTransition": (core, { item, to }, project) => core.planners.edit.planSetTransition(project, item, to),
  "plan.stretchTransition": (core, input, project) => stretched(core, project, input),
  "plan.paste": (core, { copied, frame }, project) => core.planners.clipboard.planPaste(project, copied, frame),
  "plan.duplicate": (core, input, project) => duplicated(core, project, input),
  "plan.volume": (core, { item, db }, project) => core.planners.sound.planGain(project, item, db),
  "plan.fade": (core, { item, edge, frames }, project) => core.planners.sound.planFade(project, item, edge === "start" ? "in" : "out", frames),
  "plan.addVolumeKey": (core, { item, frame, db }, project) => core.planners.sound.planAddGainKey(project, item, frame, db),
  "plan.moveVolumeKey": (core, { item, index, frame, db }, project) => core.planners.sound.planMoveGainKey(project, item, index, frame, db),
  "plan.removeVolumeKey": (core, { item, index }, project) => core.planners.sound.planRemoveGainKey(project, item, index),
  "plan.trackVolume": (core, { track, db }, project) => core.planners.sound.planTrackGain(project, track, db),
  "plan.switchTrack": (core, { track, flag }, project) => core.planners.edit.planTrackFlag(project, track, flag),
  "plan.detachAudio": (core, { item, id, track }, project) =>
    core.planners.arrange.planDetachAudio(project, item, core.planners.arrange.takenIds(project), { id, track }),
  "plan.putOnMain": (core, { item, frame }, project) => core.planners.arrange.planPutOnMain(project, item, { frame }),
  "plan.link": (core, { items }, project) => core.planners.arrange.planLink(project, items),
  "plan.unlink": (core, { items }, project) => core.planners.arrange.planUnlink(project, items),
  "plan.moveIntoSync": (core, { item }, project) => core.planners.arrange.planMoveIntoSync(project, item),
  "plan.replaceRange": (core, { with: replacement }, project) => core.planners.arrange.planReplaceRange(project, replacement),
  "plan.replaceMarks": (core, input, project) => replacedMarks(core, project, input),
  "plan.toggleKey": (core, { item, property, frame }, project) => core.planners.clip.planToggleKey(project, item, property, frame),
  "plan.keyEase": (core, { item, local, ease }, project) => core.planners.clip.planKeyEase(project, item, local, ease),
  "plan.loop": (core, { item, on }, project) => core.planners.clip.planLoop(project, item, on),
  "plan.hold": (core, { item, on }, project) => core.planners.clip.planHold(project, item, on),
  "plan.placeMedia": (core, input, project) => placed(core, project, input),
  "plan.addMedia": (core, { media, frame, part }, project) => core.planners.project.planAddMedia(project, media, frame, part),
  "plan.addAtPlayhead": (core, { media, frame }, project) => core.planners.project.planAddAtPlayhead(project, media, frame),
  "plan.dropMedia": (core, { media, frame, track, part }, project) => core.planners.project.planDropMedia(project, media, { frame, track, range: part }),
  "plan.addLibrarySound": (core, { sound, frame }, project) => core.planners.project.planAddLibrarySound(project, sound, frame),
  "plan.addText": (core, { preset, frame, at }, project) =>
    core.planners.project.planAddText(project, core.planners.project.TEXT_PRESETS[preset % core.planners.project.TEXT_PRESETS.length]!, frame, at),
  "plan.addBackground": (core, { props, frame, behind }, project) => core.planners.text.planAddBackground(project, props, frame, behind),
  "plan.addComponent": (core, { component, props, frame, at }, project) => core.planners.components.planAddComponent(project, component, frame, { at, props }),
  "plan.setDevice": (core, { item, device }, project) => core.planners.components.planDevice(project, item, device),
  "plan.setScreen": (core, { item, media }, project) => core.planners.components.planScreenFootage(project, item, media),
  "plan.alignScreen": (core, { item }, project) => core.planners.components.planAlignScreen(project, item),
  "plan.fitToVideo": (core, { item }, project) => core.planners.media.planFitToVideo(project, item),
  "plan.speedOfAll": (core, input, project) => speedAll(core, project, input),
  "speed.set": (core, input, project) =>
    withOverlays(core, project, input, core.planners.arrange.planSetSpeed(project, input.item, input.speed, input.keepPitch)),
  "speed.ramp": (core, input, project) => withOverlays(core, project, input, core.planners.arrange.planSpeedRamp(project, input.item, input.ramp)),
  "speed.reverse": (core, { item, on }, project) => core.planners.arrange.planReverse(project, item, on),
};

/** Actions of the window that plan in their bodies: the input's `with` is what they are called with. */
const ACTIONS: Readonly<Record<string, string>> = {
  "plan.renameItem": "renameItem",
  "plan.renameTrack": "renameTrack",
  "plan.renameMedia": "renameMedia",
  "plan.switchItem": "toggleItem",
  "plan.replaceMedia": "replaceMedia",
  "plan.removeMedia": "removeMedia",
  "plan.addTrack": "addTrack",
  "plan.deleteTrack": "deleteTrack",
};

function acted(core: Core, action: string, input: Json, project: Project): unknown {
  const { store, actions } = core.planners;
  const plan: unknown = store.planOf(project, () => actions[action]!(...input.with));
  return plan instanceof Promise ? null : planned(core, project, plan);
}

/** Questions without an edit in their answer, and the edits of agents. */
const OTHERS: Readonly<Record<string, Answerer>> = {
  "plan.gaps": (core, input, project) => gaps(core, project, input),
  "plan.cuts": (core, input, project) => cuts(core, project, input),
  "plan.selection": (core, input, project) => selection(core, project, input),
  "plan.snapping": (core, input, project) => snapping(core, project, input),
  "plan.copy": (core, { items }, project) => core.planners.clipboard.copyItems(project, items),
  "plan.editPoints": (core, input, project) => editPoints(core, project, input),
  "plan.keys": (core, input, project) => keys(core, project, input),
  "plan.volumeLine": (core, input, project) => volumeLine(core, project, input),
  "plan.links": (core, _input, project) => links(core, project),
  "plan.names": (core, _input, project) => names(core, project),
  "plan.mediaUse": (core, _input, project) => mediaUse(core, project),
  "plan.canGoBehind": (core, _input, project) =>
    project.tracks.flatMap((t) => t.items.map((item) => core.planners.text.canGoBehind(project, item.id))),
  "plan.retimeGraphics": (core, input, project) => retimed(core, project, input),
  "plan.views": (core, input, project) => views(core, project, input),
  "plan.expand": (core, { ops, looks }, project) => planned(core, project, core.planners.expand.expandConvenienceOps(project, ops, looks), true),
  "plan.fixes": (core, input, project) => fixes(core, project, input),
  "plan.difference": (core, input, project) => difference(core, project, input),
  "plan.shapes": (core, input) => shapes(core, input),
  "speed.maths": (core, input) => speedMaths(core, input),
  "speed.presets": (core, input) => presets(core, input),
  "speed.limits": (core, input, project) => speedLimits(core, project, input),
};

const fromEntries = (entries: ReadonlyArray<[string, Answerer]>) => Object.fromEntries(entries);

export const PLAN_ANSWERERS: Readonly<Record<string, Answerer>> = {
  ...fromEntries(Object.entries(PLANNERS).map(([fn, plan]) => [fn, (core, input, project) => planned(core, project, plan(core, input, project))])),
  ...fromEntries(Object.entries(ACTIONS).map(([fn, action]) => [fn, (core, input, project) => acted(core, action, input, project)])),
  ...OTHERS,
};
