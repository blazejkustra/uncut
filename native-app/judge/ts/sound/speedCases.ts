import type { Item } from "../lib/core.ts";
import type { MediaId } from "./media.ts";
import { clip, main, mix, sound, type SoundCase, track } from "./parts.ts";

const PITCH = "audio.pitch";

const stretched = (entry: SoundCase): SoundCase => ({ ...entry, isStretched: true });

const fast = (name: string, media: MediaId, speed: number, more: Partial<Item> = {}): SoundCase =>
  stretched(mix(name, [media], [track(media, [sound(media, { speed, ...more })])], {}, PITCH));

export const SPEED_CASES: ReadonlyArray<SoundCase> = [
  fast("pitch-slowest", "voice", 0.1),
  fast("pitch-quarter", "voice", 0.25),
  fast("pitch-half", "music", 0.5),
  fast("pitch-slower", "voice", 0.8, { in: 13, start: 9, duration: 160 }),
  fast("pitch-faster", "voice", 1.5),
  fast("pitch-double", "sweep", 2, { duration: 140 }),
  fast("pitch-four-times", "voice", 4, { duration: 74 }),
  fast("pitch-of-44100", "ticks44", 0.75),
  fast("pitch-of-a-loop", "short", 1.25, { loop: true }),
  stretched(
    mix(
      "pitch-across-a-crossfade",
      ["music", "voice"],
      [
        main([
          clip("a", "music", { in: 40, duration: 60, speed: 0.6 }),
          clip("b", "voice", { in: 60, duration: 100, speed: 1.3, transitionIn: { module: "transition.crossfade", duration: 20 }, fadeOut: 20 }),
        ]),
      ],
      {},
      PITCH,
    ),
  ),
  mix(
    "ramp-is-silent",
    ["voice", "music"],
    [main([clip("a", "voice", { duration: 60, speedKeys: [{ frame: 0, speed: 1 }, { frame: 59, speed: 3 }] }), clip("b", "music", { duration: 60 })])],
    {},
    PITCH,
  ),
  mix("reversed", ["ticks", "voice"], [main([clip("a", "ticks", { in: 100, duration: 80, reverse: true }), clip("b", "voice", { in: 90, duration: 100, reverse: true, fadeIn: 10 })])], {}, "transitions.sound"),
  stretched(mix("reversed-faster", ["voice"], [main([clip("a", "voice", { in: 90, duration: 120, reverse: true, speed: 1.5 })])], {}, "transitions.sound")),
];
