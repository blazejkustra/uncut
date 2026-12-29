import type { Play, Scenario } from "../play.ts";
import { putLink, putMedia, putOtherProject, putText } from "./files.ts";

type Json = Record<string, unknown>;
const bring = (args: Json) => ({ tool: "media_import", args });
const fetch = (url: unknown, more: Json = {}) => ({ tool: "media_download", args: { url, ...more } });
const peek = (project: string, more: Json = {}) => ({ tool: "project_peek", args: { project, ...more } });
const find = (args: Json) => ({ tool: "media_search", args });
const describe = (args: Json) => ({ tool: "media_describe", args });

/** Answers every card of the turn. */
export async function answerAll(play: Play, reply: Json) {
  while (await play.answerNext(reply));
}

/** The index takes new footage and descriptions in a moment after they are kept. */
const untilCounted = (play: Play, clips: number) => play.told("footage.status", (status) => status.clips === clips);

async function untilFound(play: Play, query: string) {
  const isFound = async () => (await play.ok("footage.search", { query, thisProject: true })).hits.length > 0;
  for (let tries = 0; !(await isFound()); tries++) {
    if (tries > 200) throw new Error(`"${query}" is never found`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
}

const CAPTIONS = "1\n00:00:00,500 --> 00:00:01,500\nHello there\n\n2\n00:00:02,000 --> 00:00:03,000\nTwo <i>lines</i>\nof it\n";

/** Keeps the red of a colour. Its id in a project comes from its colours. */
const ONLY_RED = `TITLE "Only red"\nLUT_3D_SIZE 2\n${"0 0 0\n1 0 0\n".repeat(4)}`;
const ONLY_RED_ID = "lut-ece2cce566392dc3";

const WRONG_IMPORTS: ReadonlyArray<Json> = [
  {},
  { path: "<scratch>/Footage/take.mp4", paths: ["<scratch>/Footage/take.mp4"] },
  { paths: "<scratch>/Footage/take.mp4" },
  { paths: [] },
  { path: 4 },
  { path: "" },
  { path: "<scratch>/Footage/take.mp4", name: " " },
  { path: "<scratch>/Footage", name: "Two at once" },
  { path: "<scratch>/Footage/nothing.mp4" },
  { path: "<scratch>/Footage/notes.txt" },
  { path: "<scratch>/Footage/broken.mp4" },
  { path: "<scratch>/Empty" },
  { path: "Footage/take.mp4" },
  { path: "<scratch>/Footage/nowhere.mp4" },
  { path: "<scratch>/Footage/keys.mp4" },
  { path: "~/.ssh/id_rsa.png" },
  { path: "~/Library/Keychains/login.png" },
  { path: "<scratch>/Film.uncut/project.json" },
];

export const BRINGING: ReadonlyArray<Scenario> = [
  {
    name: "files that an agent brings in",
    prepare: (play) => {
      putMedia(play, {
        "Footage/take.mp4": "take",
        "Footage/warm.mp4": "warm",
        "Footage/song.wav": "song",
        "Footage/Pictures/still.png": "still",
        "Single/one.png": "still",
      });
      putText(play, { "Footage/titles.srt": CAPTIONS, "Footage/notes.txt": "notes", "Broken/bad.mp4": "no film" });
      putLink(play, "Links/song again.wav", "Footage/song.wav");
    },
    plan: [
      [
        { tool: "project_read", args: {} },
        bring({ path: "<scratch>/Single/one.png", name: "The logo" }),
        bring({ path: "<scratch>/Footage" }),
        bring({ paths: ["<scratch>/Footage/take.mp4", "<scratch>/Broken/bad.mp4", "<scratch>/Nothing.mp4", "<scratch>/Links/song again.wav"] }),
        bring({ paths: ["<scratch>/Footage/titles.srt"] }),
        { tool: "timeline_edit", args: { baseRevision: "$rev", summary: "On an old revision", ops: [{ op: "update_project", set: { name: "New" } }] } },
        { tool: "project_read", args: { detail: "items" } },
        { text: "All in." },
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.send("Bring the footage in <scratch>/Footage".replace("<scratch>", play.path("")));
      await answerAll(play, { allow: true });
      await play.over(1);
      await play.call("agent.undoTurn", { turnId: play.state.turns[0].id });
      await play.until("the undo", (state) => state.turns[0].undo.state === "undone");
    },
  },
  {
    name: "a colour table that grades a clip",
    prepare: (play) => {
      putMedia(play, { "Footage/take.mp4": "take" });
      putText(play, { "Looks/red.cube": ONLY_RED, "Looks/broken.cube": "LUT_3D_SIZE 2\nred green blue\n" });
    },
    plan: [
      [
        bring({ path: "<scratch>/Looks/red.cube" }),
        bring({ paths: ["<scratch>/Looks/red.cube", "<scratch>/Looks/broken.cube", "<scratch>/Footage/take.mp4"] }),
        {
          tool: "timeline_edit",
          args: {
            baseRevision: "$rev",
            summary: "Only red",
            ops: [
              {
                op: "insert_item",
                track: "main",
                item: {
                  id: "shot",
                  type: "clip",
                  media: "m-take",
                  in: 0,
                  duration: 60,
                  effects: [{ module: "effect.look", params: { look: ONLY_RED_ID, intensity: 1 } }],
                },
              },
            ],
          },
        },
        { tool: "render_frames", args: { frames: [30] } },
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.send("Grade the film with the table in <scratch>/Looks".replace("<scratch>", play.path("")));
      await answerAll(play, { allow: true });
      await play.over(1);
      await play.call("agent.undoTurn", { turnId: play.state.turns[0].id });
      await play.until("the undo", (state) => state.turns[0].undo.state === "undone");
    },
  },
  {
    name: "files that can't be brought in",
    prepare: (play) => {
      putMedia(play, { "Footage/take.mp4": "take" });
      putText(play, {
        "Footage/notes.txt": "notes",
        "Footage/broken.mp4": "no film",
        "Empty/.hidden.mp4": "hidden",
        "home/.ssh/id_rsa.png": "a key",
        "home/Library/Keychains/login.png": "a key",
      });
      putLink(play, "Footage/nowhere.mp4", "Footage/gone.mp4");
      putLink(play, "Footage/keys.mp4", "home/.ssh/id_rsa.png");
    },
    plan: [WRONG_IMPORTS.map(bring)],
    run: async (play) => {
      await play.film();
      await play.send("Bring these in");
      await answerAll(play, { allow: false });
      await play.over(1);
    },
  },
  {
    name: "addresses that aren't downloaded",
    plan: [
      [
        ...[
          "",
          "logo",
          "ftp://example.com/logo.png",
          "file:///etc/hosts",
          "http://127.0.0.1:9/logo.png",
          "https://127.0.0.1/logo.png",
          "https://localhost/logo.png",
          "https://10.0.0.1/a.png",
        ].map((url) => fetch(url)),
        ...[
          "https://[::1]/a.png",
          "https://169.254.169.254/latest/meta-data",
          "https://192.168.1.1/a.png",
          "https://user:word@127.0.0.1/a.png",
          "https://2130706433/a.png",
        ].map((url) => fetch(url)),
        fetch(4),
        fetch("https://127.0.0.1/a.png", { name: "" }),
        fetch("https://127.0.0.1/a.png", { name: 4 }),
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.send("Get the logo");
      await answerAll(play, { allow: true });
      await play.over(1);
    },
  },
  {
    name: "a look at another project",
    prepare: putOtherProject,
    plan: [
      [
        ...[
          "Other",
          "Other.uncut",
          "<scratch>/Other.uncut",
          "Nothing",
          "",
          "../Other.uncut",
          "<scratch>/Film.uncut",
          "Film",
          "~",
          "<scratch>/home",
          "/etc",
        ].map((one) => peek(one)),
        ...["card.html", "notes.txt", "large.html", "away.html", "nowhere.html", "../project.json", "", "nothing.html"].map((graphic) =>
          peek("Other", { graphic }),
        ),
        { builtin: "WebFetch", args: { url: "https://example.com/a", prompt: "Read it" }, result: "page" },
        peek("Other"),
        find({ query: "hello", scope: "all" }),
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.send("Look at the other film");
      await answerAll(play, { allow: true });
      await play.over(1);
    },
  },
  {
    name: "searching and describing the footage",
    prepare: (play) => putMedia(play, { "Footage/take.mp4": "take", "Footage/warm.mp4": "warm", "Footage/song.wav": "song" }),
    plan: [
      [
        bring({ path: "<scratch>/Footage" }),
        { await: "<scratch>/counted.json" },
        ...[
          {},
          { query: "" },
          { query: "take" },
          { query: "nothing at all" },
          { kind: "audio" },
          { kind: "film" },
          { scope: "world" },
          { query: 4 },
          { kind: "video", query: "warm" },
        ].map(find),
        ...[{}, { media: "m-take" }, { media: "nothing", moments: [{ start: 0, end: 30, text: "A" }] }, { media: "m-take", moments: [] }].map(describe),
        ...[
          { start: 30, end: 30, text: "A" },
          { start: -1, end: 30, text: "A" },
          { start: 0, end: 30, text: " " },
          { start: 0, end: 90_000, text: "Late" },
        ].map((moment) => describe({ media: "m-take", moments: [moment] })),
        describe({
          media: "m-take",
          moments: [
            { start: 0, end: 60, text: "A test card with moving bars" },
            { start: 90, end: 180, text: "The counter goes on" },
          ],
        }),
        { await: "<scratch>/bars.json" },
        find({ query: "moving bars" }),
        describe({ media: "m-take", moments: [{ start: 0, end: 60, text: "A red car" }] }),
        { await: "<scratch>/car.json" },
        find({ query: "moving bars" }),
        find({ query: "red car" }),
        { tool: "media_analyze", args: { media: "m-take", analyzers: ["description"] } },
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.send(`Find the best moments in ${play.path("Footage")}`);
      await untilCounted(play, 3);
      play.goOn("counted.json");
      await untilFound(play, "moving bars");
      play.goOn("bars.json");
      await untilFound(play, "red car");
      play.goOn("car.json");
      await answerAll(play, { allow: true });
      await play.over(1);
    },
  },
];
