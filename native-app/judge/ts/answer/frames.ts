import type { Core, DuckCurve, Item, Project, SpeechEnvelope, Visual } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";

export type Envelope = null | { readonly rate: number; readonly runs: ReadonlyArray<readonly [count: number, db: number]> };
export type Envelopes = { readonly [mediaId: string]: Envelope };

export function layoutOf(core: Core, project: Project) {
  const { starts, duration } = core.timeline.layout(project);
  return { starts: Object.fromEntries(starts), duration, end: core.rules.projectDuration(project), mainEnd: core.rules.mainEnd(project) };
}

export function visualsAt(core: Core, project: Project, frames: ReadonlyArray<number>) {
  const flat = core.nesting.flattenSequences(project);
  const { starts } = core.timeline.layout(flat);
  const stored = new Set(flat.tracks.flatMap((t) => t.items));
  const describe = ({ item, track, ...drawn }: Visual) => ({ item: item.id, track: track.id, ...drawn, ...(stored.has(item) ? {} : { drawn: item }) });
  return frames.map((frame) => ({ frame, visuals: core.timeline.visualsAt(flat, starts, frame).map(describe) }));
}

const takesMoves = ({ type, animation }: Item) => (type === "graphic" || type === "component") && (animation?.in || animation?.out || animation?.loop);

/**
 * Graphics and components take the moves of texts in the native app, so the TypeScript app's own moves of
 * a text say where they are. The keys of a text move it too, while those of a component move its box: only its
 * opacity takes both.
 */
export function withMoves(core: Core, project: Project, frames: ReadonlyArray<number>) {
  const moving = new Set(project.tracks.flatMap((track) => track.items.filter(takesMoves).map((item) => item.id)));
  const seen = visualsAt(core, changed(project, moving, { text: "" }), frames);
  const unkeyed = visualsAt(core, changed(project, moving, { text: "", keys: undefined }), frames);
  return seen.map(({ frame, visuals }, index) => ({
    frame,
    visuals: visuals.map((visual, layer) => (moving.has(visual.item) ? { ...visual, motion: unkeyed[index]!.visuals[layer]!.motion } : visual)),
  }));
}

const changed = (project: Project, ids: ReadonlySet<string>, change: object): Project => ({
  ...project,
  tracks: project.tracks.map((track) => ({ ...track, items: track.items.map((item) => (ids.has(item.id) ? { ...item, ...change } : item)) })),
});

export function decodeEnvelopes(envelopes: Envelopes): Map<string, SpeechEnvelope | null> {
  return new Map(Object.entries(envelopes).map(([id, envelope]) => [id, envelope && decodeEnvelope(envelope)]));
}

function decodeEnvelope({ rate, runs }: NonNullable<Envelope>): SpeechEnvelope {
  const db = new Float32Array(runs.reduce((sum, [count]) => sum + count, 0));
  let at = 0;
  for (const [count, level] of runs) {
    db.fill(level, at, at + count);
    at += count;
  }
  return { rate, db };
}

function duckOf(core: Core, project: Project, envelopes: Envelopes | undefined) {
  if (!envelopes) return undefined;
  const curves = core.ducking.duckCurves(project, decodeEnvelopes(envelopes));
  return (trackId: string, frame: number) => core.ducking.duckDbAt(curves.get(trackId)?.keys, frame);
}

export function audibleAt(core: Core, project: Project, frames: ReadonlyArray<number>, envelopes?: Envelopes) {
  const flat = core.nesting.flattenSequences(project);
  const { starts } = core.timeline.layout(flat);
  const duck = duckOf(core, flat, envelopes);
  return frames.map((frame) => ({
    frame,
    heard: core.audio.audibleAt(flat, starts, frame, duck).map(({ item, track, ...sound }) => ({ item: item.id, track: track.id, ...sound })),
  }));
}

export function outputGains(core: Core, project: Project, at: ReadonlyArray<{ item: string; local: number; duckDb?: number }>) {
  const flat = core.nesting.flattenSequences(project);
  return at.map(({ item: id, local, duckDb }) => {
    const track = flat.tracks.find((t) => t.items.some((i: Item) => i.id === id));
    if (!track) throw new Error(`No item ${id} to measure`);
    const index = track.items.findIndex((i) => i.id === id);
    return core.audio.outputGains(flat, track, index, local, duckDb);
  });
}

export function duckCurves(core: Core, project: Project, envelopes: Envelopes, frames: ReadonlyArray<number>) {
  const flat = core.nesting.flattenSequences(project);
  const curves = core.ducking.duckCurves(flat, decodeEnvelopes(envelopes));
  const describe = (curve: DuckCurve, trackId: string) => ({
    ...curve,
    note:
      core.ducking.duckNote(
        flat,
        flat.tracks.find((t) => t.id === trackId)!,
        curve,
      ) ?? null,
    at: frames.map((frame) => core.ducking.duckDbAt(curve.keys, frame)),
  });
  return {
    media: core.ducking.duckMediaIds(flat),
    curves: Object.fromEntries([...curves].map(([id, curve]) => [id, describe(curve, id)])),
  };
}

export const flatten = (core: Core, project: Project) => asJson(core.nesting.flattenSequences(project));
