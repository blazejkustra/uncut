import { mkdirSync } from "node:fs";
import type { Play, Scenario } from "../play.ts";
import { fillFilm } from "../measured.ts";
import { answerAll } from "./bringing.ts";
import { putMedia, putText, sayOverTake } from "./files.ts";
import { shot, shootFilm } from "./looking.ts";

type Json = Record<string, unknown>;
const call = (tool: string, args: Json = {}) => ({ tool, args });
const READ = call("project_read");
const edit = (summary: string, ...ops: ReadonlyArray<Json>) => call("timeline_edit", { baseRevision: "$rev", summary, ops });

const HTML = `<style>body{margin:0}h1{position:absolute;left:40px;top:40px;font:700 60px "DM Sans";color:#fff}</style><h1>Hello</h1>
<script>function render(t, info) { document.querySelector("h1").style.opacity = Math.min(1, t); }</script>`;
const SCRIPT = `import { text } from "uncut";
export default function render(t) {
  return text({ x: 40, y: 40, text: "Hello", font: "DM Sans", size: 60, weight: 700, opacity: Math.min(1, t) });
}`;
/** The same picture in the words of each app. */
const opener = { graphic: "opener", html: HTML, js: SCRIPT };

const SUBTITLED = "1\n00:00:00,200 --> 00:00:01,200\nThis is a test card\n\n2\n00:00:01,500 --> 00:00:02,800\nAnd it counts\n";
const card = (id: string, start: number, text: string) => ({
  op: "insert_item",
  track: "text",
  item: { id, type: "text", start, duration: 60, text, style: { preset: "text.title" } },
});

/** Uncut reminds the agent of the critic after the first turn, which plays an entry too. */
const MAKING: ReadonlyArray<ReadonlyArray<Json>> = [
  [
    READ,
    call("media_import", { path: "<scratch>/Footage" }),
    READ,
    call("media_analyze", { media: "m-take", analyzers: ["loudness"] }),
    call("transcript_read", { media: "m-take" }),
    edit(
      "Put the shots in order",
      { op: "insert_item", track: "main", item: { id: "first", type: "clip", media: "m-take", in: 0, duration: 90 } },
      { op: "insert_item", track: "main", item: { id: "second", type: "clip", media: "m-warm", in: 0, duration: 75 } },
      { op: "insert_item", track: "main", item: { id: "third", type: "clip", media: "m-cool", in: 0, duration: 75 } },
    ),
    READ,
    edit("Tighten", { op: "trim_item", item: "second", edge: "end", frames: -15 }, { op: "split_item", item: "first", at: 45, newId: "first-b" }),
    READ,
    call("transcript_edit", { media: "m-take", fillers: true }),
    call("captions_make", { media: "m-take" }),
    call("media_import", { path: "<scratch>/Footage/talk.srt" }),
    { text: "The shots are in order." },
  ],
  [{ text: "The critic looks at it once it has titles and music." }],
  [
    READ,
    opener,
    edit(
      "Add the opener",
      { op: "add_track", index: 0, track: { id: "graphics", kind: "video", name: "Graphics", items: [] } },
      { op: "insert_item", track: "graphics", item: { id: "opener", type: "graphic", src: "<opener>", start: 0, duration: 60 } },
    ),
    READ,
    edit("Titles", card("one", 60, "A film"), card("two", 130, "Made of cards")),
    READ,
    edit(
      "Music under it all",
      { op: "add_track", track: { id: "music", kind: "audio", name: "Music", items: [] } },
      { op: "insert_item", track: "music", item: { id: "song-1", type: "audio", media: "m-song", start: 0, in: 0, duration: 200, gainDb: -8, fadeOut: 30 } },
      { op: "update_track", track: "main", set: { mixer: { gainDb: -3 } } },
    ),
    call("render_frames", { frames: [0, 30, 100] }),
    call("project_check", { severity: "warn" }),
    { text: "It has an opener, titles and music." },
  ],
  [
    READ,
    call("subtitles_export", { path: "<scratch>/Film.uncut/Film.srt" }),
    edit("Colour", { op: "update_item", item: "first", set: { effects: [{ module: "effect.color", params: { contrast: 0.2 } }] } }),
    call("timeline_edit", { baseRevision: 0, summary: "Old", ops: [card("late", 400, "Late")] }),
    edit("Remove the second title", { op: "delete_item", item: "two" }),
    call("ui_show", { frame: 60, select: ["one"] }),
    call("export_video", { preset: "draft", folder: "Desktop", name: "Film" }),
    { text: "Saved on the Desktop." },
  ],
];

const CHANGES: ReadonlyArray<Json> = [
  call("media_import", { path: "<scratch>/Footage/more.mp4" }),
  call("transcript_edit", { item: "take", fillers: true }),
  call("transcript_edit", { item: "take", fillers: true, dryRun: true }),
  call("captions_make", { item: "take" }),
  call("media_describe", { media: "cam", moments: [{ start: 0, end: 30, text: "A face" }] }),
  call("subtitles_export", { path: "<scratch>/Film.uncut/Words.srt" }),
  call("export_video", { preset: "draft", folder: "Desktop" }),
  call("library_add", { id: "sfx:nothing" }),
  call("generate_media", { generator: "generate.svg", prompt: "A red dot" }),
  call("media_download", { url: "https://127.0.0.1/logo.png" }),
  call("shader_write", { name: "dim", body: "(uv, t, size) { return frame(uv) * 0.5; }" }),
  READ,
  edit("Many", ...Array.from({ length: 13 }, (_, at) => card(`many-${at}`, 1000 + at * 70, `Title ${at}`))),
  READ,
  edit("One", card("single", 2500, "Alone")),
];

async function allowed(play: Play, access: string, reply: Json) {
  await play.film();
  await fillFilm(play, 1);
  await play.send("Do all of this", { access });
  await answerAll(play, reply);
  await play.over(1);
}

const withMore = (play: Play) => {
  putMedia(play, { "Footage/more.mp4": "warm" });
  mkdirSync(play.path("home/Desktop"), { recursive: true });
};

const TIMELINE_FILES: ReadonlyArray<Json> = [{ format: "xml" }, { overwrite: "yes" }, {}, {}, { overwrite: true }, { format: "edl" }];

export const FILM: ReadonlyArray<Scenario> = [
  {
    name: "the timeline for another editor",
    prepare: shot,
    plan: [TIMELINE_FILES.map((args) => call("timeline_export", args))],
    run: async (play) => {
      await shootFilm(play);
      await play.send("Save the timeline for Resolve");
      await answerAll(play, { allow: true });
      await play.over(1);
    },
  },
  {
    name: "a whole film",
    prepare: (play) => {
      putMedia(play, { "Footage/take.mp4": "take", "Footage/warm.mp4": "warm", "Footage/cool.mp4": "cool", "Footage/song.wav": "song" });
      putText(play, { "Footage/talk.srt": SUBTITLED, "home/Desktop/.keep": "" });
    },
    plan: MAKING,
    run: async (play) => {
      await play.film();
      await play.ok("project.edit", { ops: [{ op: "update_project", set: { canvas: { width: 640, height: 360, fps: 30 } } }] });
      await sayOverTake(play, "Footage/take.mp4");
      for (const prompt of [`Make a film of ${play.path("Footage")}`, "Give it titles and music", "Finish it and export it to the Desktop"]) {
        await play.send(prompt, { access: "auto" });
        await answerAll(play, { allow: true });
        await play.over(play.state.turns.length);
      }
      const ids = play.state.turns.map((turn: any) => turn.id);
      for (const turnId of [...ids].reverse()) await play.call("agent.undoTurn", { turnId });
      await play.until("every undo", (state) => state.turns.every((turn: any) => turn.undo?.state === "undone"));
      play.noteProject("project.json after the undo");
      for (const turnId of ids) await play.call("agent.redoTurn", { turnId });
      play.noteFolder("home/Desktop");
      play.noteHistory();
    },
  },
  { name: "every change in a chat that only looks", prepare: withMore, plan: [CHANGES], run: (play) => allowed(play, "look", { allow: true }) },
  { name: "every change when the user says no", prepare: withMore, plan: [CHANGES], run: (play) => allowed(play, "ask", { allow: false }) },
  {
    name: "the user edits beside a tool that adds",
    prepare: shot,
    plan: [
      [
        READ,
        { await: "<scratch>/go.json" },
        call("captions_make", {}),
        call("media_import", { path: "<scratch>/Footage/still.png" }),
        call("media_import", { path: "<scratch>/Footage/again.wav" }),
        edit("On what I read", { op: "update_item", item: "words", set: { text: "Mine" } }),
      ],
    ],
    run: async (play) => {
      putMedia(play, { "Footage/again.wav": "song" });
      await shootFilm(play);
      await sayOverTake(play, "Footage/take.mp4");
      await play.send(`Add ${play.path("Footage")}`);
      await play.until("the read", (state) => state.turns[0]?.items.length > 0);
      await play.ok("project.edit", { ops: [{ op: "update_item", item: "words", set: { text: "By hand" } }], summary: "By hand" });
      play.goOn("go.json");
      await answerAll(play, { allow: true });
      await play.over(1);
    },
  },
];
