import { getPlayback, playback } from "../../preview/playback.ts";

/** How often (ms) a cursor reads its target again when nothing said the layout moved (a panel's contents reflowing). */
export const REREAD_MS = 500;

/**
 * Calls `moved` when what a cursor points at may have moved on screen: a scroll anywhere, the window
 * or a panel resized, the timeline zoomed. Targets are read only then, so an animation frame doesn't
 * force a layout (issue #215).
 */
export function watchLayout(moved: () => void): () => void {
  const resized = new ResizeObserver(moved);
  resized.observe(document.documentElement);
  for (const panel of document.querySelectorAll(".app > *")) resized.observe(panel);
  let zoom = getPlayback().zoom;
  const offPlayback = playback.subscribe(() => {
    if (getPlayback().zoom === zoom) return;
    zoom = getPlayback().zoom;
    moved();
  });
  document.addEventListener("scroll", moved, { capture: true, passive: true });
  return () => {
    resized.disconnect();
    offPlayback();
    document.removeEventListener("scroll", moved, { capture: true });
  };
}
