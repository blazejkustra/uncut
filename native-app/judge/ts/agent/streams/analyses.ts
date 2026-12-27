import { writeFileSync } from "node:fs";
import { Random } from "../../lib/random.ts";
import { fillFilm, KNOWN_QUESTIONS, randomQuestion, writeClicks, writeSlowFfmpeg } from "./measured.ts";
import type { Scenario } from "./play.ts";

/** Everything the agents may ask about footage that was measured already. */
export function askedAboutFootage(seed: number, random: number): Scenario {
  const rng = new Random(seed);
  return {
    name: "footage that was measured before",
    plan: [[...KNOWN_QUESTIONS, ...Array.from({ length: random }, () => randomQuestion(rng))]],
    run: async (play) => {
      await play.film();
      await fillFilm(play, seed);
      await play.turn("What is in the footage?");
    },
  };
}

const CLICKS = { media: "clicks", analyzers: ["loudness", "beats"] };
const TAKES = ["a", "b", "c"];

export const ANALYSES: ReadonlyArray<Scenario> = [
  askedAboutFootage(1, 16),
  {
    name: "a sound that is measured for the agent",
    plan: [
      [
        { tool: "media_analyze", args: CLICKS },
        { tool: "beat_grid", args: { snap: [31, 100] } },
        { tool: "media_analyze", args: { ...CLICKS, range: { start: 0, end: 90 } } },
      ],
    ],
    run: async (play) => {
      await play.film();
      writeClicks(play, "clicks.wav", 14);
      const media = { id: "clicks", kind: "audio", name: "clicks.wav", path: play.path("clicks.wav"), probe: { frames: 420, hasAudio: true } };
      const item = { id: "music", type: "audio", media: "clicks", start: 0, duration: 420 };
      await play.ok("project.edit", {
        ops: [
          { op: "add_media", media },
          { op: "insert_item", track: "audio", item },
        ],
      });
      await play.turn("Find the beat");
    },
  },
  {
    name: "analyses that take longer than a call",
    variables: { PATH: `<scratch>/bin:${process.env.PATH}`, UNCUT_ANALYZE_WAIT_MS: "150" },
    prepare: writeSlowFfmpeg,
    plan: [
      [
        ...TAKES.map((media) => ({ tool: "media_analyze", args: { media } })),
        { tool: "media_rank", args: {} },
        { tool: "beat_grid", args: {} },
        { text: "It takes a while." },
      ],
      [
        ...TAKES.map((media) => ({ tool: "media_analyze", args: { media } })),
        { tool: "media_rank", args: {} },
        { tool: "beat_grid", args: {} },
      ],
    ],
    run: async (play) => {
      await play.film();
      const takes = TAKES.map((id) => {
        const path = play.path(`${id}.mp4`);
        writeFileSync(path, id);
        return { op: "add_media", media: { id, kind: "video", name: `${id}.mp4`, path, probe: { frames: 300, fps: 30, hasAudio: true } } };
      });
      const song = play.path("song.wav");
      writeFileSync(song, "song");
      const music = { op: "add_media", media: { id: "song", kind: "audio", name: "song.wav", path: song, probe: { frames: 300, hasAudio: true } } };
      const item = { op: "insert_item", track: "audio", item: { id: "music", type: "audio", media: "song", start: 0, duration: 300 } };
      await play.ok("project.edit", { ops: [...takes, music, item] });
      await play.turn("Look at the takes");
      writeFileSync(play.path("go"), "");
      await play.turn("And now?");
    },
  },
];
