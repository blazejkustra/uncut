import type { Play, Scenario } from "../play.ts";
import { answerAll } from "./bringing.ts";
import { mediaOf, putMedia, putText } from "./files.ts";

type Json = Record<string, unknown>;
type Ops = ReadonlyArray<Json>;
const READ = { tool: "project_read", args: { detail: "items" } };
const insert = (track: string, item: Json) => ({ op: "insert_item", track, item });
const SEEN = { fps: 30, width: 640, height: 360 };

const TIMELINE: Ops = [
  { op: "update_project", set: { canvas: { width: 640, height: 360, fps: 30 } } },
  insert("main", { id: "a", type: "clip", media: "take", in: 0, duration: 90 }),
  insert("main", {
    id: "b",
    type: "clip",
    media: "warm",
    in: 0,
    duration: 60,
    effects: [{ module: "effect.color", params: { exposure: 0.3, saturation: 0.4 } }],
  }),
  insert("main", { id: "c", type: "clip", media: "cool", in: 30, duration: 60 }),
  insert("text", { id: "words", type: "text", start: 10, duration: 60, text: "Hello there", style: { preset: "text.title" } }),
  insert("text", { id: "small", type: "text", start: 100, duration: 60, text: "Very small words down here", style: { preset: "text.title", size: 9 } }),
  insert("audio", { id: "music", type: "audio", media: "song", start: 0, in: 0, duration: 210, gainDb: -6 }),
];

/** A film of footage that ffmpeg made: a test card, a warm and a cool shot, a song and titles. */
export async function shootFilm(play: Play, more: Ops = []) {
  await play.film();
  const media = [
    mediaOf(play, "take", "video", "Footage/take.mp4", { frames: 180, hasAudio: true, ...SEEN }),
    mediaOf(play, "warm", "video", "Footage/warm.mp4", { frames: 120, hasAudio: false, ...SEEN }),
    mediaOf(play, "cool", "video", "Footage/cool.mp4", { frames: 120, hasAudio: false, ...SEEN }),
    mediaOf(play, "song", "audio", "Footage/song.wav", { frames: 360, hasAudio: true }),
    mediaOf(play, "still", "image", "Footage/still.png", { width: 320, height: 240, hasAudio: false }),
  ];
  await play.ok("project.edit", { ops: [...media, ...TIMELINE, ...more] });
}

export const shot = (play: Play) =>
  putMedia(play, {
    "Footage/take.mp4": "take",
    "Footage/warm.mp4": "warm",
    "Footage/cool.mp4": "cool",
    "Footage/song.wav": "song",
    "Footage/still.png": "still",
  });

async function asked(play: Play, prompt: string, reply: Json = { allow: true }, rest: Json = {}) {
  await play.send(prompt, rest);
  await answerAll(play, reply);
  await play.over(play.state.turns.length);
}

const render = (args: Json) => ({ tool: "render_frames", args });
const sheet = (args: Json) => ({ tool: "contact_sheet", args });
const measure = (args: Json) => ({ tool: "measure", args });
const check = (args: Json) => ({ tool: "project_check", args });
const modules = (args: Json) => ({ tool: "modules_list", args });
const shader = (args: Json) => ({ tool: "shader_write", args });
const film = (args: Json) => ({ tool: "export_video", args });

const FRAMES: ReadonlyArray<Json> = [
  ...[{}, { frames: [] }, { frames: [-1] }, { frames: [1.5] }, { frames: "1" }, { frames: Array.from({ length: 13 }, (_, at) => at) }].map(render),
  ...[{ start: 0 }, { start: 0, count: 1 }, { start: 0, count: 49 }, { start: -1, count: 4 }, { start: 5000, count: 4 }, "all", null].map((run) =>
    render({ run }),
  ),
  render({ frames: [1], run: { start: 0, count: 4 } }),
  render({ frames: [0] }),
  render({ frames: [30], scale: 1 }),
  render({ frames: [20, 120], phone: true }),
  render({ frames: [0, 30, 60, 90, 120, 150] }),
  render({ frames: [0, 30, 60, 90, 120], sheet: false }),
  render({ frames: [209, 210, 9000] }),
  render({ run: { start: 0, count: 6 } }),
  render({ run: { start: 206, count: 20 } }),
];

const SHEETS: ReadonlyArray<Json> = [
  ...[
    { at: "beats" },
    { at: "shots" },
    { at: "shots", media: "take", every: 10 },
    { every: 0 },
    { every: 1.5 },
    { columns: 0 },
    { columns: 11 },
    { max: 0 },
    { max: 61 },
  ].map(sheet),
  ...[{ range: "all" }, { range: { start: 4 } }, { range: { start: -1, end: 4 } }, { range: { start: 9, end: 4 } }, { range: { start: 9000, end: 9001 } }].map(
    sheet,
  ),
  ...["nothing", "song", "still"].map((media) => sheet({ media })),
  sheet({ media: "take", range: { start: 500, end: 600 } }),
  sheet({}),
  sheet({ max: 6, columns: 3 }),
  sheet({ every: 45 }),
  sheet({ range: { start: 60, end: 120 }, max: 4 }),
  sheet({ media: "take" }),
  sheet({ media: "take", every: 20, columns: 4 }),
  sheet({ media: "warm", range: { start: 0, end: 60 }, max: 3 }),
];

const MEASURES: ReadonlyArray<Json> = [
  ...[
    {},
    { what: "light" },
    { what: "colour" },
    { what: "colour", frames: [] },
    { what: "colour", frames: [-1] },
    { what: "colour", items: ["nothing"] },
    { what: "colour", items: ["words"] },
  ].map(measure),
  ...[{ frames: [240] }, { region: { x: 0, y: 0, width: 100, height: 50 } }, { frames: [0], region: { x: 0, y: 0, width: 3, height: 50 } }].map((args) =>
    measure({ what: "position", ...args }),
  ),
  measure({ what: "position", frames: [0], region: { x: 600, y: 0, width: 100, height: 50 } }),
  measure({ what: "sound" }),
  measure({ what: "colour", frames: [100, 170] }),
  measure({ what: "colour", items: ["b", "c"] }),
  measure({ what: "position", frames: [240], region: { x: 0, y: 100, width: 640, height: 160 } }),
  measure({ what: "position", frames: [240], region: { x: 0, y: 0, width: 640, height: 80 } }),
];

/** Words on one flat colour, whose place and light are the same in every decoder. */
const FLAT: Ops = [
  insert("main", { id: "flat", type: "clip", media: "still", in: 0, duration: 60 }),
  insert("text", { id: "placed", type: "text", start: 210, duration: 60, text: "Placed", style: { preset: "text.title" } }),
];

const CHECKS: ReadonlyArray<Json> = [
  check({ severity: "bad" }),
  check({ rules: ["nothing"] }),
  check({ rules: ["safe-areas", "readability"] }),
  check({ severity: "warn" }),
  check({ severity: "info" }),
  check({}),
];

const PARAM = { key: "amount", label: "Amount", type: "number", min: 0, max: 1, step: 0.01, default: 0.5 };
const BODY = "let c = textureSampleLevel(inputTexture, inputSampler, uv, 0.0);\nreturn vec4f(c.rgb * params.amount, c.a);";
const SHADERS: ReadonlyArray<Json> = [
  ...[{}, { name: "Bad Name", body: BODY }, { name: "dim" }, { name: "dim", body: " " }, { name: "dim", body: "x".repeat(17_000) }].map(shader),
  shader({ name: "dim", body: BODY, params: Array.from({ length: 17 }, (_, at) => ({ ...PARAM, key: `a${at}` })) }),
  shader({ name: "dim", body: BODY, params: [PARAM, PARAM] }),
];

const MODULES: ReadonlyArray<Json> = [
  modules({}),
  ...["transition", "move", "text-style", "component", "effect", "audio-processor", "analyzer", "generator", "capture-source", "nothing"].map((kind) =>
    modules({ kind }),
  ),
  ...[["effect.color"], ["effect.color", "nothing"], ["nothing"], []].map((ids) => modules({ ids })),
  modules({ kind: "effect", ids: ["move.push-in"] }),
];

const WRONG_FILMS: ReadonlyArray<Json> = [
  ...[
    { preset: "best" },
    { loudness: "loud" },
    { codec: "av1" },
    { transparent: "yes" },
    { transparent: true },
    { motionBlur: "yes" },
    { fps: "30" },
    { shortSide: "720" },
    { name: " " },
    { folder: 4 },
  ].map(film),
  ...[
    { range: "some" },
    { range: "marks" },
    { range: "selection" },
    { from: 10 },
    { from: 10, to: 5 },
    { from: 0, to: 9000 },
    { marker: "nothing" },
    { range: "marks", from: 0, to: 10 },
  ].map(film),
  ...[
    "<scratch>/data",
    "<scratch>/Film.uncut",
    "~/Library",
    "~/.hidden",
    "/etc",
    "relative/folder",
    "<scratch>/nothing",
    "<scratch>/Footage/take.mp4",
    "Desktop",
  ].map((folder) => film({ folder })),
];

export const LOOKING: ReadonlyArray<Scenario> = [
  { name: "looking at the edit", prepare: shot, plan: [FRAMES], run: async (play) => (await shootFilm(play), asked(play, "Look at it")) },
  { name: "sheets of footage", prepare: shot, plan: [SHEETS], run: async (play) => (await shootFilm(play), asked(play, "Show me sheets")) },
  { name: "measured sound, colour and place", prepare: shot, plan: [MEASURES], run: async (play) => (await shootFilm(play, FLAT), asked(play, "Measure it")) },
  {
    name: "checks of the film",
    prepare: shot,
    plan: [CHECKS, [{ tool: "project_check", args: {} }]],
    run: async (play) => {
      const off = insert("text", {
        id: "off",
        type: "text",
        start: 80,
        duration: 10,
        text: "Off the picture",
        transform: { x: 900, y: 900 },
        style: { preset: "text.title", font: "No Such Font" },
      });
      await shootFilm(play, [off]);
      await asked(play, "Check it");
      await play.ok("project.edit", {
        ops: [
          { op: "delete_item", item: "off" },
          { op: "delete_item", item: "small" },
        ],
      });
      await asked(play, "And now?");
    },
  },
  { name: "modules and shaders", plan: [[...MODULES, ...SHADERS]], run: async (play) => (await play.film(), asked(play, "What is there?")) },
  {
    name: "exports that aren't made",
    prepare: (play) => (shot(play), putText(play, { "home/Movies/.keep": "", "home/Library/.keep": "", "home/.hidden/.keep": "" })),
    plan: [WRONG_FILMS, [film({ folder: "Movies", name: "Refused" })], [film({ folder: "Movies" })]],
    run: async (play) => {
      await shootFilm(play);
      await asked(play, "Make the film", { allow: false });
      await asked(play, "Export it to Movies", { allow: false }, { access: "ask" });
      await asked(play, "Look", { allow: true }, { access: "look" });
    },
  },
  {
    name: "exports for the user",
    prepare: (play) => (shot(play), putText(play, { "home/Movies/Film.mp4": "taken", "home/Desktop/.keep": "" })),
    plan: [
      [film({ preset: "draft" }), film({ preset: "draft", folder: "Desktop", name: "../a/b:c.mp4", from: 0, to: 30 })],
      [
        film({ preset: "draft", range: "marks", folder: "Desktop", loudness: "off" }),
        ...[1, 2, 3].map(() => film({ preset: "draft", range: "marks", folder: "Desktop", name: "Part" })),
      ],
      [film({ preset: "draft", codec: "prores422", folder: "~/Desktop", name: "Master", from: 0, to: 15, shortSide: 180, fps: 15 })],
    ],
    run: async (play) => {
      await shootFilm(play);
      await asked(play, "Make the film");
      await asked(play, "Export the marked part to Desktop", { allow: true }, { ranges: { marks: { from: 0, to: 20 } } });
      await asked(play, "A master in ~/Desktop", { allow: true });
      play.noteFolder("home/Movies");
      play.noteFolder("home/Desktop");
    },
  },
  {
    name: "a reference that the user points at",
    prepare: (play) => {
      putMedia(play, { "home/Footage/take.mp4": "take", "home/Footage/warm.mp4": "warm", "home/Footage/song.wav": "song" });
      putText(play, { "home/Footage/notes.txt": "notes" });
    },
    plan: [
      [
        ...[
          {},
          { path: "<scratch>/home/Footage/nothing.mp4" },
          { path: "<scratch>/home/Footage/notes.txt" },
          { path: "<scratch>/home/Footage/song.wav" },
          { path: "<scratch>/home/Footage/take.mp4", count: 0 },
        ].map((args) => ({
          tool: "reference_frames",
          args,
        })),
        { tool: "reference_frames", args: { path: "<scratch>/home/Footage/take.mp4", count: 4 } },
        { tool: "reference_frames", args: { path: "<scratch>/home/Footage/warm.mp4" } },
      ],
    ],
    run: async (play) => (await play.film(), asked(play, `Make it like ${play.path("home/Footage")}`)),
  },
  {
    name: "pages to read",
    plan: [
      [
        ...["edits", "production", "text", "picture", "sound", "components", "footage", "nothing", undefined, 4].map((topic) => ({
          tool: "docs_read",
          args: { topic },
        })),
        ...["nothing", "", 4, "launch-video"].map((name) => ({ tool: "skill_read", args: { name } })),
      ],
    ],
    run: async (play) => (await play.film(), asked(play, "Read them")),
  },
  {
    name: "the outline of the film",
    prepare: shot,
    plan: [[READ, { tool: "project_read", args: { detail: "full" } }]],
    run: async (play) => (await shootFilm(play), asked(play, "Read it")),
  },
];
