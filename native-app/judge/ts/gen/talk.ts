import type { Core, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import type { Generation } from "./families.ts";
import { openedProject } from "./gestures.ts";
import * as parts from "./parts.ts";
import { randomProject, repaired } from "./world.ts";

type Json = Record<string, any>;
const { maybe, without } = parts;

const ENGLISH = "So this is the app. um Uh, erm you know I mean, right? Dr. no tests it's **now** 🚀 extraordinarily-long Umm… say".split(" ");
const POLISH = "No, znaczy jakby tak jakby, wiesz yyy eee, hmm żółw Gęś. aplikacja działa no Yyy… mhm teraz [to]".split(" ");

/** What was recognised in a file and heard in its sound. */
export interface Talk {
  readonly words: ReadonlyArray<Json>;
  readonly language?: string;
  readonly seconds?: number;
  readonly segments?: ReadonlyArray<Json>;
  readonly silences?: ReadonlyArray<Json>;
  readonly envelope?: { readonly rate: number; readonly runs: ReadonlyArray<readonly [number, number]> };
}

const ms = (seconds: number) => Number(Math.max(0, seconds).toFixed(3));

type Stretch = [from: number, to: number];

function wordsWithin(rng: Random, stretches: ReadonlyArray<Stretch>, texts: ReadonlyArray<string>, most: number): Array<Json> {
  const words: Array<Json> = [];
  let at = 0;
  for (const [from, to] of stretches) {
    at = Math.max(at, from);
    while (at < to && words.length < most) {
      const length = rng.chance(0.12) ? 0 : rng.decimal(0.04, 0.6, 3);
      words.push({ text: `${rng.chance(0.1) ? " " : ""}${rng.pick(texts)}`, start: ms(at), end: ms(at + length) });
      at += length + (rng.chance(0.25) ? rng.decimal(0.25, 1.6, 3) : rng.chance(0.5) ? 0 : rng.decimal(0, 0.15, 3));
    }
  }
  if (words.length > 2 && rng.chance(0.05)) {
    const word = rng.pick(words);
    word.end = ms(word.end + 0.4);
  }
  return words;
}

function segmentsOf(rng: Random, words: ReadonlyArray<Json>): Array<Json> {
  const segments: Array<Json> = [];
  for (let first = 0; first < words.length; ) {
    const end = Math.min(words.length, first + rng.int(1, 9));
    const early = rng.pick([0, 0, 0.12, 0.3]);
    const late = rng.pick([0, 0.05, 0.2, 0.6]);
    segments.push({ start: ms(words[first]!.start - early), end: ms(words[end - 1]!.end + late), words: [first, end] });
    first = end;
  }
  if (rng.chance(0.05)) segments.push({ start: 0, end: 1, words: [words.length, words.length + 2] });
  return segments;
}

function silencesOf(rng: Random, words: ReadonlyArray<Json>, seconds: number): Array<Json> {
  const ends = [0, ...words.map((w) => w.end)];
  const starts = [...words.map((w) => w.start), seconds];
  const silences = ends.flatMap((end, index) => {
    const start = starts[index]!;
    if (start - end < 0.2 || rng.chance(0.15)) return [];
    const silence = { start: ms(end + rng.decimal(-0.1, 0.15, 3)), end: ms(start + rng.decimal(-0.15, 0.1, 3)) };
    return silence.end > silence.start ? [silence] : [];
  });
  if (words.length && rng.chance(0.2)) {
    const word = rng.pick(words);
    silences.push({ start: ms(word.start - 0.2), end: ms(word.end + 0.3) });
    silences.sort((a, b) => a.start - b.start);
  }
  return silences;
}

/** Loud where words are said and a little after, quiet elsewhere. */
function envelopeOf(rng: Random, words: ReadonlyArray<Json>, seconds: number): Talk["envelope"] {
  const rate = rng.chance(0.85) ? 100 : 50;
  const quiet = rng.pick([-70, -62.5, -45, -28]);
  const runs: Array<[number, number]> = [];
  let at = 0;
  const until = (time: number, level: number) => {
    const windows = Math.round(time * rate) - at;
    if (windows <= 0) return;
    runs.push([windows, level]);
    at += windows;
  };
  for (const { start, end } of words) {
    until(start + rng.pick([0, 0, -0.08, 0.05, -0.3]), quiet + rng.pick([0, 0, 2.5]));
    until((start + end) / 2, -rng.int(14, 30));
    until(end + rng.pick([0, 0.03, 0.1, 0.25, 0.5]), -rng.int(14, 38));
  }
  until(seconds, quiet);
  return { rate, runs };
}

/** What is said in a media, most of it where the timeline plays it. */
export function talkOf(project: Project, media: string, rng: Random, most = 45): Talk {
  const { fps } = project.canvas;
  const playing = project.tracks.flatMap((t) => t.items).filter((i) => i.media === media && (i.type === "clip" || i.type === "audio"));
  const margin = rng.decimal(0, 1);
  const stretches = playing
    .map((i): Stretch => [Math.max(0, (i.in ?? 0) / fps - margin), ((i.in ?? 0) + i.duration * (i.speed ?? 1)) / fps + margin])
    .sort((a, b) => a[0] - b[0]);
  const language = rng.weighted([
    [5, "en"],
    [4, "pl"],
    [1, "de"],
    [1, undefined],
  ] as const);
  const words = wordsWithin(rng, stretches, language === "pl" ? POLISH : ENGLISH, most);
  const last = words.at(-1)?.end ?? 0;
  const seconds = ms(rng.chance(0.1) ? last : Math.max(last, parts.lengthOf(media) / fps));
  return without({
    words,
    language,
    seconds: maybe(rng, 0.92, () => seconds),
    segments: maybe(rng, 0.6, () => segmentsOf(rng, words)),
    silences: maybe(rng, 0.65, () => silencesOf(rng, words, seconds)),
    envelope: maybe(rng, 0.5, () => envelopeOf(rng, words, seconds)),
  }) as Talk;
}

/** An edit of someone who talks: a take cut into pieces, its microphone, and what lies over it. */
class TalkBuilder {
  private readonly rng: Random;
  private readonly sounds: Array<Json> = [];
  private count = 0;

  constructor(rng: Random) {
    this.rng = rng;
  }

  project(): Json {
    const { rng } = this;
    const main = { id: "main", kind: "video", role: "main", name: "Main", locked: maybe(rng, 0.03, () => true), items: this.pieces() };
    const sounds = { id: "a1", kind: "audio", name: rng.pick(["Voiceover", "Audio 1", "Mic"]), items: this.sounds };
    const over = [...this.captions(), ...this.subtitles(), ...rng.some([this.titles(), this.graphics()], 0.5)];
    const tracks = [...over, ...this.take(), main, sounds, ...rng.some([this.music()], 0.4)];
    const [width, height] = rng.pick([
      [1920, 1080],
      [1080, 1920],
      [1080, 1350],
    ] as const);
    return {
      format: "uncut/0",
      name: "Talk",
      canvas: { width, height, fps: rng.chance(0.4) ? 30 : rng.pick(parts.FPS) },
      media: structuredClone(parts.MEDIA),
      tracks: tracks.map(without),
    };
  }

  private id = (base: string) => (this.rng.chance(0.2) ? `${base}${++this.count}` : `${base}-${++this.count}`);

  private pieces(): Array<Json> {
    const { rng } = this;
    const items: Array<Json> = [];
    let next = rng.int(0, 60);
    let start = 0;
    const count = rng.int(1, 6);
    for (let index = 0; index < count; index++) {
      const media = rng.weighted([
        [75, "cam"],
        [8, "phone"],
        [8, "drone"],
        [4, "photo"],
        [5, "raw"],
      ] as const);
      const duration = rng.int(8, 150);
      const still = media === "photo";
      const speed = still ? undefined : maybe(rng, 0.25, () => rng.pick([0.5, 0.75, 1.3, 2]));
      const item = without({
        id: this.id(rng.pick(["clip", "talk", "talk-9"])),
        type: "clip",
        media,
        gap: maybe(rng, 0.2, () => rng.int(1, 30)),
        in: still ? undefined : media === "cam" ? next : rng.int(0, 200),
        duration,
        speed,
        speedKeys: speed || still ? undefined : maybe(rng, 0.08, () => parts.speedKeys(rng, duration)),
        mute: maybe(rng, 0.15, () => true),
        locked: maybe(rng, 0.04, () => true),
        group: maybe(rng, 0.1, () => "take"),
        transitionIn: index ? maybe(rng, 0.3, () => parts.transitionInto(rng)) : undefined,
        ...this.looks(duration),
      });
      if (!item.speedKeys && !still && media !== "raw" && rng.chance(0.05)) item.reverse = true;
      start += item.gap ?? 0;
      if (!still) this.addSound(item, start);
      items.push(item);
      if (media === "cam") next += Math.ceil(duration * (speed ?? 1)) + rng.pick([0, 0, 1, 2, 4, rng.int(0, 60)]);
      start += duration;
    }
    return items;
  }

  private looks(duration: number): Json {
    const { rng } = this;
    const fade = () => rng.int(1, Math.max(1, Math.floor(duration / 2)));
    return {
      fadeIn: maybe(rng, 0.2, fade),
      fadeOut: maybe(rng, 0.2, fade),
      gainKeys: maybe(rng, 0.25, () => parts.gainKeys(rng, duration)),
      keys: maybe(rng, 0.25, () => parts.boxKeys(rng, duration)),
      animation: maybe(rng, 0.25, () => parts.animation(rng, duration)),
    };
  }

  /** The sound that belongs to a piece: its own, detached, or a microphone's. */
  private addSound(clip: Json, start: number) {
    const { rng } = this;
    if (rng.chance(0.45)) return;
    const own = rng.chance(0.5);
    const linked = rng.chance(0.75);
    if (own) clip.mute = true;
    if (linked) clip.link = this.id("link");
    else clip.group ??= this.id("group");
    this.sounds.push(
      without({
        id: this.id("sound"),
        type: "audio",
        media: own ? clip.media : rng.pick(["voice", "voice", "hum", "music"]),
        name: maybe(rng, 0.2, () => rng.pick(["Microphone", "Voice", "Room"])),
        start: start + (rng.chance(0.08) ? 3 : 0),
        in: own ? clip.in : rng.int(0, 200),
        duration: clip.duration,
        speed: clip.speed,
        mute: maybe(rng, 0.06, () => true),
        link: linked ? clip.link : undefined,
        group: clip.group,
      }),
    );
  }

  /** Items one after another, some with room between them. */
  private row(length: number, make: () => Json): Array<Json> {
    let at = this.rng.int(0, 40);
    return Array.from({ length }, () => {
      const item: Json = { ...make(), start: at };
      at += item.duration + (this.rng.chance(0.5) ? 0 : this.rng.int(1, 40));
      return without(item);
    });
  }

  /** A recording that isn't on the main track: its pictures and its microphone, in pieces. */
  private take(): Array<Json> {
    const { rng } = this;
    if (rng.chance(0.4)) return [];
    const group = maybe(rng, 0.8, () => "take");
    const pieces = this.row(rng.int(1, 3), () => ({ duration: rng.int(10, 160), in: rng.int(0, 120) }));
    const part = (media: string, type: string) =>
      pieces.map((piece) =>
        without({
          id: this.id(type === "clip" ? "take" : "mic"),
          type,
          media,
          ...piece,
          group,
          locked: maybe(rng, 0.04, () => true),
          ...(type === "clip" && rng.chance(0.3) ? this.looks(piece.duration) : {}),
        }),
      );
    const pictures = [
      { id: "screen", kind: "video", name: "Screen", items: part("drone", "clip") },
      { id: "camera", kind: "video", name: "Camera", items: part(rng.pick(["phone", "cam"]), "clip") },
    ];
    const microphone = { id: "mic", kind: "audio", name: rng.pick(["Voiceover 2", "Audio 3"]), locked: maybe(rng, 0.05, () => true), items: part("voice", "audio") };
    return [...rng.some(pictures, 0.7), ...rng.some([microphone], 0.8)];
  }

  private titles(): Json {
    const { rng } = this;
    const title = () => ({ id: this.id("title"), type: "text", text: rng.pick(parts.TEXTS), duration: rng.int(10, 200) });
    return { id: "titles", kind: "text", name: "Titles", items: this.row(rng.int(1, 2), title) };
  }

  private graphics(): Json {
    const { rng } = this;
    const graphic = () => ({ id: this.id("graphic"), type: "graphic", src: "graphics/intro.html", duration: rng.int(20, 250), skips: maybe(rng, 0.3, () => parts.skips(rng, 20)) });
    return { id: "over", kind: "video", name: "Video 2", items: this.row(rng.int(1, 2), graphic) };
  }

  private music(): Json {
    const { rng } = this;
    const song = () => ({ id: this.id("song"), type: "audio", media: rng.pick(["music", "cam"]), duration: rng.int(100, 500) });
    return { id: "a9", kind: "audio", name: "Music", items: this.row(1, song) };
  }

  private captions(): Array<Json> {
    const { rng } = this;
    const track = (id: string, name: string, items: Array<Json>) => ({ id, kind: "text", name, hidden: maybe(rng, 0.08, () => true), locked: maybe(rng, 0.08, () => true), items });
    const captions = (source: string) =>
      without({
        id: this.id("captions"),
        type: "captions",
        source,
        start: rng.int(0, 40),
        duration: rng.int(20, 600),
        locked: maybe(rng, 0.05, () => true),
        transform: maybe(rng, 0.4, () => parts.transform(rng)),
        ...parts.captionFields(rng),
      });
    const second = track("captions-2", rng.pick(["Captions 2", "Words"]), rng.chance(0.4) ? [] : [captions("voice")]);
    return rng.some([track("captions-track", "Captions", [captions("cam")]), second], 0.45);
  }

  private subtitles(): Array<Json> {
    const { rng } = this;
    const cue = () => ({ id: this.id("sub"), type: "text", text: `${rng.pick(parts.TEXTS)}${rng.chance(0.3) ? "\n **two**  lines\u200b, <b>R&D 1 --> 2" : ""}`, duration: rng.int(3, 80) });
    const track = (id: string, name: string) => ({ id, kind: "text", name, hidden: maybe(rng, 0.1, () => true), items: this.row(rng.int(1, 4), cue) });
    return rng.some([track("subs", "Subtitles"), track("subs-2", rng.pick(["Subtitles 2", "Subtitles, pl", "Subtitlesque"]))], 0.4);
  }
}

/** A project with speech in it, sometimes after an earlier cut by text. */
export function talkProject({ core, examples }: Pick<Generation, "core" | "examples">, rng: Random): Project {
  const project = openedProject(core, rng.chance(0.2) ? randomProject(core, rng, examples) : validTalk(core, rng));
  return rng.chance(0.4) ? cutBefore(core, project, rng) : project;
}

function validTalk(core: Core, rng: Random): Project {
  let valid: Project | undefined;
  while (!valid) valid = repaired(core, new TalkBuilder(rng).project());
  return valid;
}

function cutBefore(core: Core, project: Project, rng: Random): Project {
  const { words, language, seconds } = talkOf(project, "cam", rng);
  if (!words.length) return project;
  const from = rng.int(0, words.length - 1);
  const to = Math.min(words.length - 1, from + rng.int(0, 5));
  const request = { remove: [{ from, to }], ...(rng.chance(0.3) ? { pauses: { min: 0.5 } } : {}) };
  const plan = core.spoken.transcript.planTextCut(project, "cam", { words: words as never, language, seconds }, request);
  if ("problem" in plan) return project;
  const cut = asJson(plan.project);
  return core.validation.validateProject(cut, core.modules).length ? project : cut;
}
