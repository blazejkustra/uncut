// Closing a gap (D350, Premiere's ripple delete of a gap): every item after an empty stretch of one
// track moves left by its length, and the items linked to them go along (withLinks).
import { itemLabel, secs } from "../edit-log.ts";
import { layout } from "../timeline.ts";
import type { Id, Item, Op, Project, Track } from "../types.ts";
import { followProblem, withLinks } from "./linkFollow.ts";
import { linkMates } from "./links.ts";
import { tryOps } from "./place.ts";

/** An empty stretch [from, to) of a track, before item `next` (the first item after it). */
export interface Gap {
  readonly track: Id;
  readonly from: number;
  readonly to: number;
  readonly next: Id;
}

/** The track's gaps in time order: before its first item and between items. Captions tracks have none. */
export function trackGaps(project: Project, trackId: Id): Array<Gap> {
  const track = project.tracks.find((t) => t.id === trackId);
  if (!track || track.items.some((i) => i.type === "captions")) return [];
  const { starts } = layout(project);
  const startOf = (item: Item) => starts.get(item.id) ?? 0;
  const gaps: Array<Gap> = [];
  let end = 0;
  for (const item of [...track.items].sort((a, b) => startOf(a) - startOf(b))) {
    const start = startOf(item);
    if (start > end) gaps.push({ track: trackId, from: end, to: start, next: item.id });
    end = Math.max(end, start + item.duration);
  }
  return gaps;
}

/** The gap on a track that holds `frame`, if any. */
export const gapAt = (project: Project, trackId: Id, frame: number): Gap | undefined =>
  trackGaps(project, trackId).find((g) => g.from <= frame && frame < g.to);

/** The gap right before item `next` on its track, if there is one. */
export const gapBefore = (project: Project, trackId: Id, next: Id): Gap | undefined => trackGaps(project, trackId).find((g) => g.next === next);

/** The ops that move the items after `gap` on `track` left by its length (V1: the next item's gap goes, the rest follows). */
function shiftOps(project: Project, track: Track, gap: Gap): Array<Op> | { readonly problem: string } {
  if (track.role === "main") return [{ op: "update_item", item: gap.next, set: { gap: null } }];
  const later = track.items.filter((item) => (item.start ?? 0) >= gap.to);
  if (later.some((item) => item.locked)) return { problem: "A locked item after the gap can't move to close it." };
  return later.map((item) => ({ op: "move_item", item: item.id, start: (item.start ?? 0) - (gap.to - gap.from) }));
}

/** The items a closed gap moves: those after it on its track and their unlocked linked items. */
function movingIds(project: Project, track: Track, gap: Gap): Set<Id> {
  const { starts } = layout(project);
  const later = track.items.filter((item) => (starts.get(item.id) ?? 0) >= gap.to);
  const mates = later.flatMap((item) => linkMates(project, item.id)).filter((mate) => !mate.item.locked && !mate.track.locked);
  return new Set([...later.map((item) => item.id), ...mates.map((mate) => mate.item.id)]);
}

/** The first item that isn't `frames` earlier (`moved`) or where it was (the rest) in `after`: a mate that had no room. */
function outOfStep(before: Project, after: Project, moved: ReadonlySet<Id>, frames: number): Id | undefined {
  const now = layout(after).starts;
  for (const [id, start] of layout(before).starts) {
    const want = moved.has(id) ? start - frames : start;
    if (now.has(id) && now.get(id) !== want) return id;
  }
  return undefined;
}

/**
 * Close the gap before item `next` on track `trackId` (D350): the items after it on that track move
 * left by its length in one edit, the items linked to them with them (a V1 clip's sound on A1 stays
 * in sync); items on other tracks stay. Refused when the track or a later item on it is locked, or
 * when a linked item has no room to go along. Locked mates stay where they are (D347).
 */
export function planCloseGap(
  project: Project,
  trackId: Id,
  next: Id,
): { readonly ops: ReadonlyArray<Op>; readonly summary: string } | { readonly problem: string } {
  const track = project.tracks.find((t) => t.id === trackId);
  const gap = gapBefore(project, trackId, next);
  if (!track || !gap) return { problem: "There's no gap there to close." };
  if (track.locked) return { problem: `The ${track.name} track is locked. Unlock it to close the gap.` };
  const ops = shiftOps(project, track, gap);
  if ("problem" in ops) return ops;
  const linked = withLinks(project, ops);
  if ("problem" in linked) return linked;
  const frames = gap.to - gap.from;
  const after = tryOps(project, linked.ops);
  if ("problem" in after) return after;
  const stuck = outOfStep(project, after.project, movingIds(project, track, gap), frames);
  if (stuck) return { problem: followProblem(`${itemLabel(project, stuck)} has no room`) };
  return { ops: linked.ops, summary: `Close the ${secs(frames, project.canvas.fps)} gap before ${itemLabel(project, next)}` };
}
