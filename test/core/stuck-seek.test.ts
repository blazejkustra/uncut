// Issue #55: the compositor's seek issues a seek again once it has been pending past STUCK_SEEK_MS.
import { test } from "node:test";
import assert from "node:assert/strict";

Object.assign(globalThis, {
  window: { dispatchEvent: () => true, addEventListener: () => {}, removeEventListener: () => {} },
});

// A path tsc doesn't follow: media.ts brings in the renderer's Window.uncut, which clashes with test/globals.d.ts.
const mediaPath = "../../apps/web/src/preview/compositor/media.ts";
const { seek, STUCK_SEEK_MS, wanted } = (await import(mediaPath)) as {
  seek: (el: HTMLVideoElement, t: number) => void;
  STUCK_SEEK_MS: number;
  wanted: WeakMap<HTMLVideoElement, number>;
};

let now = 0;
performance.now = () => now;

function fakeVideo() {
  const sets: Array<number> = [];
  let time = 0;
  const el = {
    seeking: false,
    duration: 60,
    get currentTime() {
      return time;
    },
    set currentTime(t: number) {
      sets.push(t);
      time = t;
      el.seeking = true;
    },
  };
  return { el: el as unknown as HTMLVideoElement, sets };
}

test("a seek pending past the threshold is issued again at the latest target", () => {
  now = 10_000;
  const { el, sets } = fakeVideo();
  seek(el, 5);
  assert.deepEqual(sets, [5]);
  now += STUCK_SEEK_MS + 1;
  seek(el, 7);
  assert.deepEqual(sets, [5, 7]);
  assert.equal(wanted.get(el), 7);
});

test("a seek pending under the threshold is left alone and only its target moves", () => {
  now = 20_000;
  const { el, sets } = fakeVideo();
  seek(el, 5);
  now += STUCK_SEEK_MS / 2;
  seek(el, 6);
  now += STUCK_SEEK_MS / 2 - 1;
  seek(el, 7);
  assert.deepEqual(sets, [5]);
  assert.equal(wanted.get(el), 7);
});
