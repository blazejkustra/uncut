import type { Core, Project } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";

/** Frames where something starts, ends, meets a transition, passes a key or changes a caption, with their neighbours, and some between frames. */
export function tellingFrames(core: Core, project: Project, rng: Random, count: number): Array<number> {
  const flat = core.nesting.flattenSequences(project);
  const { starts, duration } = core.timeline.layout(flat);
  const edges = flat.tracks.flatMap((track) =>
    track.items.flatMap((item) => {
      if (item.type === "captions") return core.captions.captionCards(flat, item).flatMap((card) => [card.from, card.to, ...card.words.map((w) => w.from)]);
      const start = starts.get(item.id)!;
      const half = (item.transitionIn?.duration ?? 0) / 2;
      const inner = [...(item.keys ?? []), ...(item.gainKeys ?? []), ...(item.speedKeys ?? [])].map((k) => start + k.frame);
      const moves = [item.animation?.in?.duration ?? 0, item.duration - (item.animation?.out?.duration ?? 0)].map((f) => start + f);
      const fades = [item.fadeIn ?? 0, item.duration - (item.fadeOut ?? 0)].map((f) => start + f);
      return [start, start - half, start + half, start + item.duration, ...inner, ...moves, ...fades];
    }),
  );
  return Array.from({ length: count }, () => {
    if (!edges.length || rng.chance(0.4)) return rng.int(0, duration);
    const shift = rng.pick([0, 0, -1, 1, -3, 5, 0.5, -0.25]);
    return Math.max(0, rng.pick(edges) + shift);
  });
}
