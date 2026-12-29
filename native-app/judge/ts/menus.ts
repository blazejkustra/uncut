// What each entry of a context menu does to a project, asked from the TypeScript window's actions.
// The window test crates/uncut/tests/ui/context.rs chooses the same entries in the app.
//   node judge/ts/menus.ts     writes crates/uncut/tests/ui/context.json
import { writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { EditingSession } from "./answer/session.ts";
import { type Core, loadCore, type Project } from "./lib/core.ts";

type Json = Record<string, any>;
type Plan = (project: Project) => unknown;

/** Where the menu opens: an item, the head of a track, a place on a lane or the ruler, a mark, or a media. */
type Place = Json;

interface Entry {
  readonly place: Place;
  /** Selected before, in this order. */
  readonly select?: ReadonlyArray<string>;
  readonly playhead?: number;
  readonly marks?: readonly [number, number];
  readonly choose: ReadonlyArray<string>;
  readonly type?: string;
  readonly after?: Project;
}

const clip = (id: string, media: string, from: number, duration: number, more: Json = {}) => ({ id, type: "clip", media, in: from, duration, ...more });
const sound = (id: string, media: string, start: number, duration: number, more: Json = {}) => ({ id, type: "audio", media, start, in: 0, duration, ...more });
const text = (id: string, words: string, start: number, more: Json = {}) => ({ id, type: "text", text: words, start, duration: 30, ...more });

const PROJECT = {
  format: "uncut/0",
  name: "Film",
  canvas: { width: 1920, height: 1080, fps: 30 },
  media: [
    { id: "coast", kind: "video", name: "Coast", path: "media/coast.mp4", probe: { frames: 900, fps: 30, width: 1920, height: 1080, hasAudio: true } },
    { id: "road", kind: "video", name: "Road", path: "media/road.mp4", probe: { frames: 600, fps: 30, width: 1920, height: 1080, hasAudio: true } },
    { id: "photo", kind: "image", name: "Photo", path: "media/photo.png", probe: { width: 1200, height: 800 } },
    { id: "song", kind: "audio", name: "Song", path: "media/song.wav", probe: { frames: 3000, hasAudio: true } },
  ],
  tracks: [
    {
      id: "over",
      kind: "video",
      name: "Over",
      items: [
        clip("inset", "photo", 0, 60, { start: 30, transform: { x: 100, y: 100, w: 400 } }),
        clip("second", "road", 0, 60, { start: 200, mute: true }),
      ],
    },
    { id: "titles", kind: "text", name: "Titles", items: [text("one", "One", 10, { group: "pair" }), text("two", "Two", 50, { group: "pair" }), text("three", "Three", 100), text("four", "Four", 160)] },
    {
      id: "main",
      kind: "video",
      role: "main",
      name: "Main",
      items: [clip("first", "coast", 0, 90, { mute: true, link: "takes" }), clip("middle", "coast", 200, 60), clip("last", "road", 0, 150, { mute: true, link: "drift" })],
    },
    { id: "voices", kind: "audio", name: "Voices", items: [sound("first-sound", "coast", 0, 90, { link: "takes" }), sound("last-sound", "road", 160, 140, { link: "drift" })] },
    { id: "music", kind: "audio", name: "Music", items: [sound("tune", "song", 0, 200)] },
  ],
  sections: [{ id: "weak", start: 100, end: 140, state: "redo", note: "Too slow" }, { id: "kept", start: 440, end: 460, state: "locked" }],
  reviewNotes: [
    { id: "note-1", frame: 45, text: "Shorter", author: "Sam" },
    { id: "note-2", frame: 175, text: "Louder", author: "Sam", resolved: true },
  ],
};

function entriesOf({ planners, sections, review }: Core & Json): ReadonlyArray<readonly [Entry, Plan]> {
  const { edit, arrange, clipboard, clip: boxes, replace, actions, store } = planners;
  const action =
    (name: string, ...input: ReadonlyArray<unknown>): Plan =>
    (project) =>
      store.planOf(project, () => actions[name]!(...input));
  const duplicate = (id: string): Plan => (project) => {
    const placed = edit.findItem(project, id)!;
    return clipboard.planPaste(project, clipboard.copyItems(project, [id]), placed.start + placed.item.duration);
  };
  const speed = (value: number, keepsPitch?: boolean): Plan => (project) => edit.withOverlayRipple(project, arrange.planSetSpeed(project, "middle", value, keepsPitch) as any);
  const on = (item: string): Place => ({ item });
  return [
    [{ place: on("middle"), playhead: 120, choose: ["Split at the playhead"] }, (p) => edit.planSplit(p, "middle", 120, [])],
    [{ place: on("three"), choose: ["Duplicate"] }, duplicate("three")],
    [{ place: on("three"), choose: ["Cut"] }, (p) => edit.planDelete(p, "three")],
    [{ place: on("three"), choose: ["Delete"] }, (p) => edit.planDelete(p, "three")],
    [{ place: on("three"), select: ["three", "four"], choose: ["Delete 2 items"] }, (p) => clipboard.planDeleteMany(p, ["three", "four"])],
    [{ place: on("three"), choose: ["Delete and close the gap"] }, (p) => edit.planRippleDelete(p, ["three"])],
    [{ place: on("inset"), choose: ["Arrange", "Put on the main track"] }, (p) => edit.withOverlayRipple(p, arrange.planPutOnMain(p, "inset") as any)],
    [{ place: on("middle"), choose: ["Detach audio"] }, (p) => arrange.planDetachAudio(p, "middle", arrange.takenIds(p))],
    [{ place: on("middle"), choose: ["Speed", "1.5×"] }, speed(1.5)],
    [{ place: on("middle"), choose: ["Speed", "Custom…"], type: "0.8" }, speed(0.8)],
    [{ place: on("middle"), choose: ["Speed", "Keep pitch"] }, speed(1, false)],
    [{ place: on("tune"), choose: ["Fit to video"] }, action("fitToVideo", "tune")],
    [{ place: on("three"), choose: ["Rename"], type: "Opening" }, action("renameItem", "three", "Opening")],
    [{ place: on("middle"), choose: ["Replace with", "Road"] }, action("replaceMedia", "middle", "road")],
    [{ place: on("middle"), choose: ["Replace with", "Photo"] }, action("replaceMedia", "middle", "photo")],
    [{ place: on("middle"), choose: ["Mute"] }, action("toggleItem", "middle", "mute")],
    [{ place: on("second"), choose: ["Unmute"] }, action("toggleItem", "second", "mute")],
    [{ place: on("three"), choose: ["Lock"] }, action("toggleItem", "three", "locked")],
    [{ place: on("middle"), choose: ["Nest"] }, (p) => edit.planNest(p, ["middle"])],
    [{ place: on("first"), choose: ["Unlink"] }, (p) => arrange.planUnlink(p, ["first"])],
    [{ place: on("last"), choose: ["Move into sync"] }, (p) => arrange.planMoveIntoSync(p, "last")],
    [{ place: on("middle"), select: ["middle", "tune"], choose: ["Link 2 items"] }, (p) => arrange.planLink(p, ["middle", "tune"])],
    [{ place: on("three"), select: ["three", "four"], choose: ["Arrange", "Group 2 items"] }, (p) => edit.planGrouping(p, ["three", "four"], true)],
    [{ place: on("one"), choose: ["Arrange", "Ungroup"] }, (p) => edit.planGrouping(p, ["one"], false)],
    [{ place: { head: "titles" }, choose: ["Rename"], type: "Words" }, action("renameTrack", "titles", "Words")],
    [{ place: { head: "titles" }, choose: ["Hide"] }, (p) => edit.planTrackFlag(p, "titles", "hidden")],
    [{ place: { head: "music" }, choose: ["Mute"] }, (p) => edit.planTrackFlag(p, "music", "mute")],
    [{ place: { head: "music" }, choose: ["Solo"] }, (p) => edit.planTrackFlag(p, "music", "solo")],
    [{ place: { head: "titles" }, choose: ["Lock"] }, (p) => edit.planTrackFlag(p, "titles", "locked")],
    [{ place: { head: "titles" }, choose: ["Add track", "Video track"] }, action("addTrack", "video", "titles")],
    [{ place: { head: "voices" }, choose: ["Add track", "Audio track"] }, action("addTrack", "audio", "voices")],
    [{ place: { head: "titles" }, choose: ["Delete track"] }, action("deleteTrack", "titles")],
    [{ place: { ruler: 160 }, marks: [150, 190], choose: ["Lock In to Out"] }, (p) => sections.planMarkSection(p, 150, 190, "locked")],
    [{ place: { ruler: 20 }, marks: [150, 190], choose: ["Mark In to Out as not OK"] }, (p) => sections.planMarkSection(p, 150, 190, "redo")],
    [{ place: { ruler: 20 }, choose: ["Lock the rest"] }, (p) => sections.planLockRest(p)],
    [{ place: { section: "weak" }, choose: ["Mark as OK"] }, (p) => sections.planRemoveSection(p, "weak")],
    [{ place: { section: "weak" }, choose: ["Lock the rest"] }, (p) => sections.planLockRest(p)],
    [{ place: { section: "kept" }, choose: ["Unlock"] }, (p) => sections.planRemoveSection(p, "kept")],
    [{ place: { note: "note-1" }, choose: ["Resolve"] }, () => review.planResolveReviewNote("note-1", true)],
    [{ place: { note: "note-2" }, choose: ["Reopen"] }, () => review.planResolveReviewNote("note-2", false)],
    [{ place: { lane: "titles", frame: 90 }, choose: ["Close gap"] }, (p) => arrange.planCloseGap(p, "titles", "three")],
    [{ place: { lane: "over", frame: 150 }, playhead: 120, choose: ["Split all tracks"] }, (p) => edit.planSplitAll(p, 120)],
    [{ place: { picture: [300, 200] }, playhead: 40, choose: ["Send backward"] }, (p) => edit.planLayer(p, "inset", 1)],
    [{ place: { picture: [300, 200] }, playhead: 40, choose: ["Reset position"] }, (p) => boxes.planResetPosition(p, "inset")],
    [{ place: { media: "Photo" }, marks: [100, 140], choose: ["Replace In to Out with this"] }, (p) => replace.planReplaceMarks(p, "photo", { markIn: 100, markOut: 140, selected: undefined }, 0)],
    [{ place: { media: "Song" }, choose: ["Rename"], type: "Anthem" }, action("renameMedia", "song", "Anthem")],
    [{ place: { media: "Song" }, choose: ["Remove from the project"] }, action("removeMedia", "song")],
  ];
}

const core = await loadCore();
const source = (path: string) => import(resolve(import.meta.dirname, "../../../packages/core/src/timeline", path));
const known = { ...core, sections: await source("sections.ts"), review: await source("review.ts") };

function afterwards(plan: Plan, name: string): Project {
  const session = new EditingSession(core, structuredClone(PROJECT) as unknown as Project);
  const planned = plan(session.snapshot.project) as Json;
  if ("problem" in planned) throw new Error(`${name}: ${planned.problem}`);
  return withFollowingNotes(PROJECT as unknown as Project, session.run({ do: "edit", ops: planned.ops }).project);
}

/** In the native app a review note stays at its place in the clip of the main track that it is about. */
function withFollowingNotes(before: Project, after: Project): Project {
  const starts = core.timeline.layout(after).starts;
  const placed = [...core.timeline.layout(before).starts].map(([id, start]) => ({ id, start, item: mainItem(before, id) }));
  const follow = (frame: number) => {
    const clip = placed.find(({ item, start }) => item && frame >= start && frame < start + item.duration);
    const now = clip && mainItem(after, clip.id) ? starts.get(clip.id) : undefined;
    return now === undefined ? frame : now + frame - clip!.start;
  };
  return { ...after, reviewNotes: after.reviewNotes?.map((note) => ({ ...note, frame: follow(note.frame) })) };
}

const mainItem = (project: Project, id: string) => project.tracks.find((track) => track.role === "main")?.items.find((item) => item.id === id);

const entries = entriesOf(known).map(([entry, plan]) => ({ ...entry, after: afterwards(plan, entry.choose.join(", ")) }));
const out = join(import.meta.dirname, "../../crates/uncut/tests/ui/context.json");
const lines = entries.map((entry) => `  ${JSON.stringify(entry)}`);
writeFileSync(out, `{"project": ${JSON.stringify(PROJECT)},\n"entries": [\n${lines.join(",\n")}\n]}\n`);
console.log(`${entries.length} entries`);
