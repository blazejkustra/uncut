// D350: closing a gap (Premiere's ripple delete of a gap). The items after it on its track move left
// by its length, their linked items go along, other tracks stay; locks and blocked mates refuse.
import { test } from "node:test";
import assert from "node:assert/strict";
import { applyEdit, createSession, layout, loadModules, validateProject, type Op, type Project } from "../../packages/core/src/index.ts";
import { gapAt, linkDrift, planCloseGap, trackGaps } from "../../packages/core/src/timeline/arrange.ts";

const modules = await loadModules("spec/modules/builtin");
const probe = { frames: 900, fps: 30, width: 320, height: 180, hasAudio: true };

/** V1: a, 2 s gap, b, c (each with its sound on A1); V2: an overlay `o` at 200; A2: a song at 500. */
const project = (): Project => ({
  format: "uncut/0",
  name: "Gaps",
  canvas: { width: 1920, height: 1080, fps: 30 },
  media: [
    { id: "cam", kind: "video", name: "cam.mp4", path: "/cam.mp4", probe },
    { id: "music", kind: "audio", name: "music.m4a", path: "/music.m4a", probe: { frames: 900, fps: 30, hasAudio: true } },
  ],
  tracks: [
    { id: "v2", kind: "video", name: "Video 2", items: [{ id: "o", type: "clip", media: "cam", in: 600, start: 200, duration: 60 }] },
    {
      id: "main",
      kind: "video",
      role: "main",
      name: "Main",
      items: [
        { id: "a", type: "clip", media: "cam", in: 0, duration: 120, mute: true, link: "link-a" },
        { id: "b", type: "clip", media: "cam", in: 200, duration: 120, gap: 60, mute: true, link: "link-b" },
        { id: "c", type: "clip", media: "cam", in: 400, duration: 120, mute: true, link: "link-c" },
      ],
    },
    {
      id: "a1",
      kind: "audio",
      name: "Audio",
      items: [
        { id: "as", type: "audio", media: "cam", in: 0, start: 0, duration: 120, link: "link-a" },
        { id: "bs", type: "audio", media: "cam", in: 200, start: 180, duration: 120, link: "link-b" },
        { id: "cs", type: "audio", media: "cam", in: 400, start: 300, duration: 120, link: "link-c" },
      ],
    },
    { id: "a2", kind: "audio", name: "Music", items: [{ id: "song", type: "audio", media: "music", in: 0, start: 500, duration: 200 }] },
  ],
});

const items = (p: Project) => p.tracks.flatMap((t) => t.items);
const starts = (p: Project, ids: ReadonlyArray<string>) => ids.map((id) => layout(p).starts.get(id));
const withItem = (p: Project, id: string, set: Record<string, unknown>): Project => {
  const q = structuredClone(p);
  Object.assign(
    items(q).find((i) => i.id === id)!,
    set,
  );
  return q;
};
const withTrack = (p: Project, id: string, set: Record<string, unknown>): Project => {
  const q = structuredClone(p);
  Object.assign(
    q.tracks.find((t) => t.id === id)!,
    set,
  );
  return q;
};
const close = (p: Project, track: string, next: string) => {
  const plan = planCloseGap(p, track, next);
  assert.ok(!("problem" in plan), JSON.stringify(plan));
  const after = applyEdit(createSession(p), { actor: "user", ops: plan.ops as ReadonlyArray<Op> }).project;
  assert.deepEqual(validateProject(after, modules), []);
  return after;
};
const problem = (p: Project, track: string, next: string) => {
  const plan = planCloseGap(p, track, next);
  assert.ok("problem" in plan, "refused");
  return plan.problem;
};

test("a track's gaps: before the first item and between items, none after the last", () => {
  const p = project();
  assert.deepEqual(trackGaps(p, "main"), [{ track: "main", from: 120, to: 180, next: "b" }]);
  assert.deepEqual(trackGaps(p, "v2"), [{ track: "v2", from: 0, to: 200, next: "o" }]);
  assert.deepEqual(gapAt(p, "a1", 150), { track: "a1", from: 120, to: 180, next: "bs" });
  assert.equal(gapAt(p, "a1", 200), undefined);
  assert.equal(gapAt(p, "v2", 400), undefined);
});

test("a gap on V1: the clips after it move left by its length, their sounds on A1 with them, other tracks stay", () => {
  const p = project();
  const plan = planCloseGap(p, "main", "b");
  assert.ok(!("problem" in plan));
  assert.equal(plan.summary, "Close the 2.0s gap before cam.mp4 (b)");
  const q = close(p, "main", "b");
  assert.deepEqual(starts(q, ["a", "b", "c", "as", "bs", "cs"]), [0, 120, 240, 0, 120, 240]);
  assert.deepEqual(starts(q, ["o", "song"]), [200, 500]);
  assert.equal(items(q).find((i) => i.id === "b")!.gap, undefined);
  for (const id of ["a", "b", "c"]) assert.equal(linkDrift(q, id), 0, id);
});

test("a gap before the first item closes too: on a free track and on V1", () => {
  const p = project();
  assert.deepEqual(starts(close(p, "v2", "o"), ["o"]), [0]);
  const shifted = ["as", "bs", "cs"].reduce((q, id) => withItem(q, id, { start: starts(q, [id])[0]! + 30 }), withItem(p, "a", { gap: 30 }));
  assert.deepEqual(trackGaps(shifted, "main")[0], { track: "main", from: 0, to: 30, next: "a" });
  const q = close(shifted, "main", "a");
  assert.deepEqual(starts(q, ["a", "b", "c", "as", "bs", "cs"]), [0, 180, 300, 0, 180, 300]);
});

test("a gap on A1: the sounds after it move left and take their V1 clips along", () => {
  const q = close(project(), "a1", "bs");
  assert.deepEqual(starts(q, ["bs", "cs", "b", "c"]), [120, 240, 120, 240]);
  for (const id of ["b", "c"]) assert.equal(linkDrift(q, id), 0, id);
});

test("a mate that can't go along refuses the close with why", () => {
  // Another sound sits in A1's gap: b's sound can't move left with b.
  const p = withTrack(project(), "a1", {
    items: [...project().tracks.find((t) => t.id === "a1")!.items, { id: "fx", type: "audio", media: "music", in: 0, start: 130, duration: 40 }],
  });
  assert.match(problem(p, "main", "b"), /^A linked item can't go along with that/);
  // b's sound starts 40 frames after b, which follows a straight on: b has no room to go along.
  const late = withItem(withItem(project(), "b", { gap: null }), "bs", { start: 160, in: 240, duration: 80 });
  const without = (track: string, id: string) => ({ items: late.tracks.find((t) => t.id === track)!.items.filter((i) => i.id !== id) });
  const two = withTrack(withTrack(late, "main", without("main", "c")), "a1", without("a1", "cs"));
  assert.match(problem(two, "a1", "bs"), /cam\.mp4 \(b\) has no room/);
});

test("locks: a locked track or a locked item after the gap refuses; a locked mate stays where it is", () => {
  const p = project();
  assert.match(problem(withTrack(p, "main", { locked: true }), "main", "b"), /track is locked/);
  assert.match(problem(withItem(p, "o", { locked: true }), "v2", "o"), /locked item after the gap/);
  const q = close(withTrack(p, "a1", { locked: true }), "main", "b");
  assert.deepEqual(starts(q, ["b", "c", "bs", "cs"]), [120, 240, 180, 300]);
});

test("no gap there: nothing to close, and a captions track has no gaps", () => {
  const p = project();
  assert.match(problem(p, "main", "c"), /no gap there/);
  const caps = {
    ...p,
    tracks: [{ id: "caps", kind: "text", name: "Captions", items: [{ id: "cap", type: "captions", start: 60, duration: 300 }] }, ...p.tracks],
  } as Project;
  assert.deepEqual(trackGaps(caps, "caps"), []);
});
