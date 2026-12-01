// Issue #215: the agent cursor reads its target's position only when the layout may have moved
// (watchLayout): a scroll, a resize the ResizeObserver reports, a timeline zoom. A playhead move
// isn't one, and stopping the watch removes its listeners.
import { test } from "node:test";
import assert from "node:assert/strict";

type Listener = () => void;
const scrolls = new Set<Listener>();
const observers: Array<{ cb: Listener; observed: number; gone: boolean }> = [];
Object.assign(globalThis, {
  requestAnimationFrame: () => 0,
  cancelAnimationFrame: () => {},
  ResizeObserver: class {
    readonly entry = { cb: () => {}, observed: 0, gone: false };
    constructor(cb: Listener) {
      this.entry.cb = cb;
      observers.push(this.entry);
    }
    observe() {
      this.entry.observed++;
    }
    disconnect() {
      this.entry.gone = true;
    }
  },
  document: {
    documentElement: {},
    querySelectorAll: () => [{}, {}, {}],
    addEventListener: (type: string, l: Listener) => type === "scroll" && scrolls.add(l),
    removeEventListener: (type: string, l: Listener) => type === "scroll" && scrolls.delete(l),
  },
});
const { watchLayout } = await import("../../apps/web/src/editor/cursors/layoutWatch.ts");
const { playback } = await import("../../apps/web/src/preview/playback.ts");

test("watchLayout: a scroll, a resize and a zoom say the layout moved; a playhead move doesn't", () => {
  let moved = 0;
  const stop = watchLayout(() => moved++);
  assert.equal(observers.at(-1)!.observed, 4, "the window and the editor's panels");
  playback.seek(12);
  assert.equal(moved, 0);
  playback.zoomIn();
  assert.equal(moved, 1);
  for (const l of scrolls) l();
  assert.equal(moved, 2);
  observers.at(-1)!.cb();
  assert.equal(moved, 3);
  stop();
  assert.equal(scrolls.size, 0);
  assert.equal(observers.at(-1)!.gone, true);
  playback.zoomOut();
  assert.equal(moved, 3, "nothing after the watch stopped");
});
