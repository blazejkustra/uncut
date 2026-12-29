import { mkdirSync, symlinkSync } from "node:fs";
import type { Play, Scenario } from "../play.ts";
import { Random } from "../../../lib/random.ts";
import { fillFilm } from "../measured.ts";
import { answerAll } from "./bringing.ts";

type Json = Record<string, unknown>;
const READ = { tool: "project_read", args: { detail: "items" } };
const cut = (args: Json) => ({ tool: "transcript_edit", args });
const caption = (args: Json) => ({ tool: "captions_make", args });
const write = (args: Json) => ({ tool: "subtitles_export", args });

const WRONG_CUTS: ReadonlyArray<Json> = [
  {},
  { media: "cam" },
  { item: "take" },
  { item: "take", media: "cam", fillers: true },
  { item: "nothing", fillers: true },
  { media: "nothing", fillers: true },
  { item: 4, fillers: true },
  { item: "words", fillers: true },
  { media: "still", fillers: true },
  { media: "mute", fillers: true },
  { media: "gone", fillers: true },
  { media: "cam-3", pauses: {} },
  ...[
    [],
    "w1",
    [{}],
    [{ from: "w" }],
    [{ from: "nothing" }],
    [{ from: 3.5 }],
    [{ from: -1 }],
    [{ from: 3, to: 1 }],
    [{ from: 9000 }],
    [{ from: "w2", to: "x" }],
    [4],
  ].map((remove) => ({
    item: "take",
    remove,
  })),
  ...[true, { min: "a" }, { min: 0 }, { min: 61 }].map((pauses) => ({ item: "take", pauses })),
  { item: "take", fillers: "yes" },
  { item: "take", fillers: false },
  { item: "take", fillers: true, dryRun: "yes" },
];

const WRONG_CAPTIONS: ReadonlyArray<Json> = [
  { media: "cam", item: "take" },
  { media: "nothing" },
  { item: "nothing" },
  { item: "words" },
  { media: "still" },
  { media: "mute" },
  { media: "gone" },
  { media: "mic", mode: "letter" },
  { media: "mic", look: "caption.nothing" },
  { media: "mic", look: 4 },
  { media: "mic", hideFillers: "yes" },
  ...[{ maxChars: 3 }, { maxChars: 201 }, { maxLines: 3 }, { maxSeconds: 0 }, { maxWords: 0 }, { maxWords: 1.5 }, { pause: -1 }, { pause: 11 }, "short"].map(
    (lines) => ({ media: "mic", lines }),
  ),
];

function randomCut(rng: Random): Json {
  const from = rng.int(0, 60);
  const remove = Array.from({ length: rng.int(1, 3) }, (_, at) => ({ from: from + at * 8, ...(rng.chance(0.6) ? { to: from + at * 8 + rng.int(0, 5) } : {}) }));
  const what = [{ remove }, { fillers: true }, { pauses: rng.chance(0.5) ? {} : { min: rng.decimal(0.2, 1.5) } }, { remove, fillers: true, pauses: {} }];
  return { ...rng.pick([{ item: "take" }, { item: "voice" }, { media: "cam" }, { media: "mic" }]), ...rng.pick(what), dryRun: true };
}

function randomCaptions(rng: Random): Json {
  const lines = {
    maxChars: rng.int(10, 60),
    maxLines: rng.pick([1, 2]),
    maxSeconds: rng.decimal(1, 6),
    maxWords: rng.int(1, 12),
    pause: rng.decimal(0.1, 1.5),
  };
  const some = Object.fromEntries(Object.entries(lines).filter(() => rng.chance(0.5)));
  return {
    ...rng.pick([{ item: "take" }, { item: "voice" }, { media: "mic" }]),
    mode: rng.pick(["line", "word", "single"]),
    ...(rng.chance(0.7) ? { lines: some } : {}),
    ...(rng.chance(0.4) ? { hideFillers: rng.chance(0.5) } : {}),
    ...(rng.chance(0.4) ? { look: rng.pick(["text.caption", "text.captions", "text.highlight", "text.boxed-label"]) } : {}),
  };
}

const FILM = "<scratch>/Film.uncut";
const many = <T>(count: number, make: () => T) => Array.from({ length: count }, make);

async function play(film: Play, seed: number, prompt: string, access = "auto") {
  await film.film();
  await fillFilm(film, seed);
  await film.send(prompt, { access });
  await answerAll(film, { allow: true });
  await film.over(1);
}

function cutting(seed: number): Scenario {
  const rng = new Random(seed);
  return {
    name: `cutting by the words, film ${seed}`,
    plan: [
      [
        READ,
        ...(seed === 1 ? WRONG_CUTS.map(cut) : []),
        ...many(10, () => cut(randomCut(rng))),
        cut({ item: "take", remove: [{ from: 2, to: 4 }] }),
        cut({ media: "mic", fillers: true, pauses: { min: 0.6 } }),
        { tool: "transcript_read", args: { media: "mic" } },
        cut({ media: "mic", fillers: true, pauses: { min: 0.6 } }),
        READ,
        { text: "Tight now." },
      ],
    ],
    run: async (film) => {
      await play(film, seed, "Cut the pauses");
      await film.call("agent.undoTurn", { turnId: film.state.turns[0].id });
      await film.until("the undo", (state) => state.turns[0].undo.state === "undone");
      await film.call("agent.redoTurn", { turnId: film.state.turns[0].id });
      await film.until("the redo", (state) => state.turns[0].undo.state === "available");
    },
  };
}

function captioning(seed: number): Scenario {
  const rng = new Random(seed);
  return {
    name: `captions of what is said, film ${seed}`,
    plan: [
      [
        READ,
        ...(seed === 1 ? [write({}), ...WRONG_CAPTIONS.map(caption)] : []),
        ...many(6, () => caption(randomCaptions(rng))),
        READ,
        ...[{}, { format: "vtt", path: `${FILM}/Words.vtt` }, { path: `${FILM}/Words.vtt` }, { path: `${FILM}/Words.vtt`, overwrite: true }].map(write),
      ],
    ],
    run: async (film) => {
      await play(film, seed, "Caption it");
      await film.call("agent.undoTurn", { turnId: film.state.turns[0].id });
      await film.until("the undo", (state) => state.turns[0].undo.state === "undone");
    },
  };
}

const PLACES: ReadonlyArray<Json> = [
  ...[
    "",
    " ",
    4,
    "words.srt",
    `${FILM}/project.json`,
    `${FILM}/history.db`,
    `${FILM}/agent/words.srt`,
    `${FILM}/Project.JSON`,
    `${FILM}/../Words.srt`,
    "/etc/words.srt",
    "~/Library/words.srt",
    "~/.zshrc",
    "~/.config/words.srt",
  ].map((path) => ({ path })),
  ...["words.txt", "no/such/folder/words.srt", "link.srt", "folder", "brand/active.json"].map((name) => ({ path: `${FILM}/${name}` })),
  { path: `${FILM}/link.srt`, overwrite: true },
  { format: "txt" },
  { overwrite: "yes" },
];

export const WORDS: ReadonlyArray<Scenario> = [
  ...[1, 2, 3].map(cutting),
  ...[1, 2, 3].map(captioning),
  {
    name: "where subtitles may not go",
    plan: [[caption({ media: "mic" }), ...PLACES.map(write)]],
    run: async (film) => {
      await film.film();
      await fillFilm(film, 1);
      mkdirSync(film.path("Film.uncut/folder"));
      symlinkSync(film.path("Film.uncut/project.json"), film.path("Film.uncut/link.srt"));
      await film.send("Write the subtitles");
      await answerAll(film, { allow: true });
      await film.over(1);
    },
  },
];
