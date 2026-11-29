import type { ChildProcess } from "node:child_process";
import { setPriority } from "node:os";

/**
 * How much less CPU an export's helpers (ffmpeg, the rasteriser) get than the app (a nice value):
 * the window and the server stay smooth while they use what's left, and an idle Mac is as fast.
 */
export const EXPORT_NICE = 10;

/** How long after its start a helper's priority is set again (ms): see lowerPriority. */
const PRIORITY_AGAIN_MS = 50;

/**
 * Lowers a started helper's priority (EXPORT_NICE); a process already gone is left alone. Set again
 * a moment later: on macOS about 1 child in 200 still ended up at the app's priority when it was set
 * only as spawn returned.
 */
export const lowerPriority = (child: ChildProcess) => {
  const lower = () => {
    if (child.pid === undefined || child.exitCode !== null || child.signalCode !== null) return;
    try {
      setPriority(child.pid, EXPORT_NICE);
    } catch {}
  };
  lower();
  setTimeout(lower, PRIORITY_AGAIN_MS).unref();
};
