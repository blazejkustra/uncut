import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { Random } from "../../lib/random.ts";
import type { Play } from "./play.ts";

type Json = Record<string, any>;
type Analyzer = "loudness" | "video" | "transcript" | "beats";

/** A media of the film with what was measured of it. The files hold only their names. */
interface Footage {
  readonly id: string;
  readonly kind: "video" | "audio" | "image";
  readonly name: string;
  readonly probe?: Json;
  readonly isGone?: boolean;
  readonly results: Partial<Record<Analyzer, Json>>;
}

const FPS = 30;
/** A take from this length on is read phrase by phrase. */
const PHRASES_FROM_S = 15;
const ENVELOPE = { rate: 100, db0: -100, step: 0.5 };
const VERSIONS: Readonly<Record<Analyzer, number>> = { loudness: 2, video: 4, transcript: 2, beats: 2 };
const SAMPLE_BYTES = 1 << 20;
const ENGLISH = "So this is the app. um Uh, erm you know I mean, right? no tests it's **now** 🚀 umm… say".split(" ");
const POLISH = "No, znaczy jakby tak jakby, wiesz yyy eee, hmm żółw Gęś. aplikacja działa no yyy… mhm teraz".split(" ");
const ms = (seconds: number) => Number(seconds.toFixed(3));

function study(rng: Random, seconds: number, cuts: number): Json {
  const isSharp = rng.chance(0.7);
  const windows = Array.from({ length: seconds }, (_, start) => ({
    start,
    end: start === seconds - 1 ? ms(start + rng.decimal(0.2, 1)) : start + 1,
    frames: rng.int(24, 30),
    jitter: rng.chance(0.1) ? null : rng.decimal(0, rng.pick([0.001, 0.004, 0.02]), 5),
    motion: rng.chance(0.1) ? null : rng.decimal(0, 0.4, 4),
    tracked: rng.decimal(0, 1),
    blur: rng.chance(0.05) ? null : rng.decimal(isSharp ? 4 : 6, 12),
    brightness: rng.decimal(0.02, 0.98, 3),
    dark: rng.decimal(0, 0.2, 3),
    bright: rng.decimal(0, 0.1, 3),
    frozen: rng.chance(0.15) ? rng.decimal(0, 1) : 0,
  }));
  const moments = (count: number) => Array.from({ length: count }, () => rng.decimal(0.5, seconds - 0.5, 3)).sort((a, b) => a - b);
  const kept = windows.filter(({ start }) => start === 0 || !rng.chance(0.04));
  return {
    hasVideo: true,
    seconds: ms(kept.at(-1)!.end),
    frames: kept.reduce((sum, { frames }) => sum + frames, 0),
    fps: rng.pick([29.97, 30, 59.94]),
    cutThreshold: 10,
    cuts: moments(cuts).map((time) => ({ time: rng.chance(0.3) ? Math.round(time) : time, score: rng.decimal(10, 90) })),
    drops: moments(rng.int(0, 3)).map((time) => ({ time, missing: rng.decimal(0.1, 2, 3) })),
    frozen: moments(rng.int(0, 3)).map((start) => ({ start, end: ms(start + rng.decimal(0.5, 4)) })),
    windows: kept,
  };
}

function stored(envelope: ReadonlyArray<number>): Json {
  const levels = envelope.map((db) => Math.max(0, Math.min(255, Math.round((Math.fround(db) - ENVELOPE.db0) / ENVELOPE.step))));
  return { ...ENVELOPE, data: Buffer.from(levels).toString("base64") };
}

function speech(rng: Random, count: number, hasPhrases: boolean): { readonly transcript: Json; readonly loudness: Json } {
  const language = rng.pick(["en", "pl"]);
  const texts = language === "pl" ? POLISH : ENGLISH;
  const words: Array<Json> = [];
  const spans: Array<Json> = [];
  const silences: Array<Json> = [];
  let at = rng.decimal(0, 1.5, 3);
  const lastStart = hasPhrases ? Infinity : PHRASES_FROM_S - 5;
  while (words.length < count && at < lastStart) {
    const again = spans.at(-1);
    const repeated = again && rng.chance(0.25) ? words.slice(again.words[0], again.words[1]).map((word) => word.text as string) : [];
    const first = words.length;
    const said = [...repeated, ...Array.from({ length: rng.int(1, 9) }, () => rng.pick(texts))];
    for (const text of said) {
      if (at >= lastStart) break;
      const length = rng.chance(0.1) ? 0 : rng.decimal(0.05, 0.5, 3);
      words.push({ text, start: ms(at), end: ms(at + length), p: rng.decimal(0.2, 1, 3) });
      at += length + (rng.chance(0.15) ? rng.decimal(0.3, 1.2, 3) : rng.decimal(0, 0.1, 3));
    }
    const [start, end] = [words[first]!.start, words.at(-1)!.end];
    spans.push({
      text: words
        .slice(first)
        .map((word) => word.text)
        .join(" "),
      start,
      end: ms(end + rng.pick([0, 0.2])),
      words: [first, words.length],
    });
    const pause = rng.decimal(0.2, 2.5, 3);
    if (rng.chance(0.8)) silences.push({ start: ms(end + rng.decimal(0, 0.15, 3)), end: ms(at + pause) });
    at += pause;
  }
  const seconds = ms(at);
  const envelope = Array.from({ length: Math.ceil(seconds * 100) }, () => rng.decimal(-75, -60));
  for (const { start, end } of words)
    for (let window = Math.floor(start * 100); window < (end + 0.08) * 100; window++) envelope[window] = rng.decimal(-32, -12);
  const spoken = hasPhrases ? { phrases: spans } : {};
  return {
    transcript: { hasAudio: true, seconds, language, requestedLanguage: "auto", model: "large-v3-turbo-q5_0", segments: spans, words, ...spoken },
    loudness: { ...loud(rng, seconds, silences), ...(hasPhrases ? { envelope: stored(envelope) } : {}) },
  };
}

const loud = (rng: Random, seconds: number, ranges: ReadonlyArray<Json>): Json => ({
  hasAudio: true,
  seconds,
  integratedLufs: rng.decimal(-40, -8, 1),
  loudnessRangeLu: rng.decimal(0, 20, 1),
  truePeakDbtp: rng.chance(0.1) ? null : rng.decimal(-20, 1, 1),
  silence: { thresholdDb: -40, minSeconds: 0.3, ranges },
});

function rhythm(rng: Random, seconds: number, hasLevels: boolean): Json {
  const bpm = rng.decimal(70, 160);
  const count = Math.floor((seconds * bpm) / 60);
  const beats = Array.from({ length: count }, (_, beat) => ms((beat * 60) / bpm + 0.13));
  const drop = rng.int(12, Math.max(12, count - 8));
  const onsets = beats.flatMap((beat, index) => {
    const isBusy = index >= drop || rng.chance(0.4);
    const main = { t: ms(beat + rng.decimal(-0.02, 0.02, 3)), strength: rng.decimal(isBusy ? 0.5 : 0.05, isBusy ? 1 : 0.4, 3) };
    return isBusy ? [main, { t: ms(beat + 30 / bpm), strength: rng.decimal(0.05, 0.9, 3) }] : [main];
  });
  const levels = beats.map((_, beat) => rng.decimal(beat < drop ? 0.05 : 0.6, beat < drop ? 0.2 : 1, 3));
  return { hasAudio: true, seconds, bpm, confidence: rng.decimal(0.2, 1), beats, onsets, ...(hasLevels ? { beatLevels: levels } : {}) };
}

const probe = (seconds: number, more: Json = {}) => ({ frames: Math.round(seconds * FPS), fps: FPS, hasAudio: true, ...more });

function footageOf(rng: Random): Array<Footage> {
  const talk = speech(rng, 70, true);
  const cam = speech(rng, 40, false);
  const lecture = speech(rng, 1700, true);
  const silences = Array.from({ length: 450 }, (_, second) => ({ start: second + 0.2, end: ms(second + 0.2 + rng.decimal(0.01, 0.7, 3)) }));
  return [
    { id: "cam", kind: "video", name: "Cam 1.mp4", probe: probe(cam.transcript.seconds), results: { ...cam, video: study(rng, 40, 3) } },
    { id: "cam-2", kind: "video", name: "Cam 2.mp4", probe: probe(12.4), results: { video: study(rng, 12, 0) } },
    { id: "cam-3", kind: "video", name: "Cam 3.mp4", results: { video: study(rng, 20, 9) } },
    { id: "long", kind: "video", name: "Long.mov", probe: probe(640), results: { video: study(rng, 640, 210), loudness: loud(rng, 640, silences) } },
    {
      id: "blind",
      kind: "video",
      name: "Blind.mp4",
      probe: probe(3),
      results: { video: { hasVideo: false }, transcript: { hasAudio: false }, loudness: { hasAudio: false } },
    },
    { id: "mute", kind: "video", name: "Mute.mp4", probe: probe(9, { hasAudio: false }), results: { video: study(rng, 9, 1) } },
    { id: "gone", kind: "video", name: "Gone.mp4", probe: probe(9), isGone: true, results: {} },
    { id: "mic", kind: "audio", name: "Mic.wav", probe: probe(talk.transcript.seconds), results: talk },
    { id: "lecture", kind: "audio", name: "Lecture.wav", probe: probe(lecture.transcript.seconds), results: { transcript: lecture.transcript } },
    { id: "breath", kind: "audio", name: "Breath.wav", probe: probe(4), results: { transcript: { ...cam.transcript, segments: [], words: [] } } },
    { id: "song", kind: "audio", name: "Song.mp3", probe: probe(120), results: { beats: rhythm(rng, 120, true) } },
    { id: "loop", kind: "audio", name: "Loop.mp3", probe: probe(40), results: { beats: rhythm(rng, 40, false) } },
    {
      id: "hum",
      kind: "audio",
      name: "Hum.wav",
      probe: probe(8),
      results: { beats: { hasAudio: true, seconds: 8, bpm: null, confidence: 0.04, beats: [], onsets: [] } },
    },
    { id: "still", kind: "image", name: "Still.png", probe: { width: 100, height: 100 }, results: {} },
  ];
}

const FOLDER = "footage";
const pathOf = ({ id, name }: Footage) => (id === "cam-2" ? `${FOLDER}/other/${name}` : `${FOLDER}/${name}`);

function store(play: Play, footage: Footage) {
  const file = play.path(pathOf(footage));
  mkdirSync(dirname(file), { recursive: true });
  if (footage.isGone) return;
  writeFileSync(file, footage.name);
  keepResults(play, file, footage.results);
}

/** A file's name in the cache: its size and a sample of its start, its middle and its end. */
function fingerprint(file: string): string {
  const bytes = readFileSync(file);
  const length = Math.min(SAMPLE_BYTES, bytes.length);
  const starts = [0, Math.max(0, Math.floor(bytes.length / 2) - SAMPLE_BYTES / 2), bytes.length - length];
  const hash = createHash("sha256").update(`uncut-fingerprint/1\0${bytes.length}\0`);
  for (const start of starts) hash.update(bytes.subarray(start, start + length));
  return hash.digest("hex").slice(0, 32);
}

/** The open film knows these results of a file as if it had measured it. */
function keepResults(play: Play, file: string, results: Footage["results"]) {
  const print = fingerprint(file);
  const folder = join(play.folder, ".cache/analysis", print);
  mkdirSync(folder, { recursive: true });
  for (const [analyzer, measured] of Object.entries(results) as Array<[Analyzer, Json]>) {
    const result = analyzer === "video" ? { ...measured, dissolves: [] } : measured;
    const kept = { format: "uncut.analysis/0", analyzer, version: VERSIONS[analyzer], fingerprint: print, createdAt: new Date().toISOString(), result };
    writeFileSync(join(folder, `${analyzer}.json`), `${JSON.stringify(kept)}\n`);
  }
}

/** What is said in a file, by the start and the end of each word, so that no speech model is asked. */
export function keepSpeech(play: Play, file: string, seconds: number, said: ReadonlyArray<readonly [string, number, number]>) {
  const words = said.map(([text, start, end]) => ({ text, start, end, p: 0.9 }));
  const segments = [{ text: words.map(({ text }) => text).join(" "), start: words[0]!.start, end: words.at(-1)!.end, words: [0, words.length] }];
  const model = "large-v3-turbo-q5_0";
  keepResults(play, file, { transcript: { hasAudio: true, seconds, language: "en", requestedLanguage: "auto", model, segments, words, phrases: segments } });
}

function timelineOf(rng: Random): Array<Json> {
  const insert = (track: string, item: Json) => ({ op: "insert_item", track, item });
  return [
    insert("main", { id: "take", type: "clip", media: "cam", in: 0, duration: 240, link: "talk" }),
    insert("main", { id: "second", type: "clip", media: "cam-2", in: 10, duration: 200, mute: true }),
    insert("main", { id: "picture", type: "clip", media: "still", duration: 60 }),
    insert("audio", { id: "voice", type: "audio", media: "mic", start: 0, in: 0, duration: 240, link: "talk" }),
    insert("audio", { id: "music", type: "audio", media: "song", start: 300, in: rng.int(0, 200), duration: rng.int(900, 2400) }),
    insert("audio", { id: "beat", type: "audio", media: "loop", start: 3000, in: rng.int(0, 60), duration: 300, speed: rng.pick([1.5, 0.5]) }),
    insert("audio", { id: "noise", type: "audio", media: "hum", start: 3400, duration: 100 }),
    insert("text", { id: "words", type: "text", start: 0, duration: 60, text: "Hello", style: { preset: "text.title" } }),
  ];
}

/** Any file is a model to the server. Without one it downloads 574 MB before it finds that there is nothing to hear. */
function installSpeechModel(play: Play) {
  mkdirSync(play.path("data/models"), { recursive: true });
  writeFileSync(play.path("data/models/ggml-large-v3-turbo-q5_0.bin"), "no model");
}

/** Fills the open film with footage that was measured already. */
export async function fillFilm(play: Play, seed: number) {
  installSpeechModel(play);
  const rng = new Random(seed);
  const footage = footageOf(rng);
  for (const one of footage) store(play, one);
  const media = footage.map((one) => ({
    op: "add_media",
    media: { id: one.id, kind: one.kind, name: one.name, path: play.path(pathOf(one)), ...(one.probe ? { probe: one.probe } : {}) },
  }));
  await play.ok("project.edit", { ops: [...media, ...timelineOf(rng)] });
}

const analyze = (args: Json) => ({ tool: "media_analyze", args });
const rank = (args: Json) => ({ tool: "media_rank", args });
const grid = (args: Json) => ({ tool: "beat_grid", args });
const read = (args: Json) => ({ tool: "transcript_read", args });

/** What the tools refuse and the answers that have a shape of their own. */
export const KNOWN_QUESTIONS: ReadonlyArray<Json> = [
  ...[{}, { media: 3 }, { media: "nothing" }].map(analyze),
  ...[[], "loudness", ["description"], ["weather"], ["loudness", 4], ["constructor"]].map((analyzers) => analyze({ media: "cam", analyzers })),
  ...[{ start: 5, end: 5 }, { start: -1, end: 5 }, { start: 0.5, end: 5 }, { start: 1 }, "all", []].map((range) => analyze({ media: "cam", range })),
  analyze({ media: "cam", analyzers: ["silence", "shots", "transcript", "loudness"] }),
  analyze({ media: "mic", analyzers: ["transcript"] }),
  analyze({ media: "blind", analyzers: ["video", "transcript"] }),
  analyze({ media: "mute", analyzers: ["loudness", "transcript", "beats"] }),
  analyze({ media: "still", analyzers: ["video", "beats"] }),
  analyze({ media: "gone", analyzers: ["loudness", "video"] }),
  analyze({ media: "song", analyzers: ["tempo"] }),
  analyze({ media: "hum", analyzers: ["beats"] }),
  analyze({ media: "long", analyzers: ["video", "silence"] }),
  ...[{}, { by: null, window: null }, { by: "best", window: 3 }, { by: "stability" }, { by: "sharpness" }, { by: "exposure", window: 600 }].map(rank),
  ...[{ by: "size" }, { by: 4 }, { window: 0 }, { window: 2.5 }, { window: 601 }, { window: "5" }, { media: ["cam"], folder: "/x" }].map(rank),
  ...[[], "cam", ["cam", "cam-3", "cam"], ["cam", 3], ["x", "cam", "y"], ["still", "mic"], ["still", "blind", "gone", "cam-2"], {}].map((media) =>
    rank({ media }),
  ),
  ...[
    "<scratch>/footage/other",
    "'<scratch>/footage/other/'",
    "<scratch>/foot",
    "footage",
    " ",
    4,
    "~/none",
    "~/",
    "~/a/.././none//b/",
    "$HOME",
    "<scratch>/footage/Cam 1.mp4",
  ].map((folder) => rank({ folder })),
  ...[{}, { item: "beat" }, { item: "noise" }, { item: "take" }, { item: 5 }, { item: "music", range: { start: 400, end: 700 } }].map(grid),
  ...[{ range: { start: 1 } }, { range: "all" }, { range: { start: 9, end: 2 } }, { snap: [0, 311, 500, -4, 3.5, "x", 2000] }, { snap: 40 }].map(grid),
  grid({ item: "beat", range: { start: 5000, end: 6000 }, snap: [3100] }),
  ...[{}, { media: 4 }, { media: "nothing" }, { item: 4 }, { item: "nothing" }, { item: "words" }, { item: "take", media: "cam" }, { media: "still" }].map(
    read,
  ),
  ...[{ format: "json" }, { from: -1 }, { from: 1.5 }, { language: "English" }, { language: 4 }, { range: { start: 3, end: 1 } }].map((args) =>
    read({ media: "cam", ...args }),
  ),
  ...[{ item: "take" }, { item: "voice", media: "mic", format: "words" }, { media: "cam" }, { media: "cam", format: "words", language: "auto" }].map(read),
  ...[{ media: "mute" }, { media: "blind" }, { media: "breath" }, { media: "breath", format: "words" }].map(read),
  ...[{ from: 60 }, { from: 5000 }, { range: { start: 100_000, end: 100_001 } }, { range: { start: 30, end: 300 } }].map((args) =>
    read({ media: "mic", ...args }),
  ),
  read({ media: "lecture", from: 40 }),
  read({ media: "lecture", from: 1190, format: "words" }),
  read({ media: "lecture", from: 1500, format: "words", range: { start: 0, end: 90_000 } }),
];

export function randomQuestion(rng: Random): Json {
  const range = (most: number) => {
    const start = rng.int(0, most);
    return rng.chance(0.6) ? { range: { start, end: start + rng.int(1, Math.ceil(most / 2)) } } : {};
  };
  switch (rng.int(0, 5)) {
    case 0:
      return analyze({ media: rng.pick(["cam", "cam-2", "cam-3"]), analyzers: ["video"], ...range(900) });
    case 1:
      return analyze({ media: rng.pick(["song", "loop"]), analyzers: ["beats"], ...range(1200) });
    case 2:
      return analyze({ media: rng.pick(["cam", "mic"]), analyzers: rng.pick([["loudness"], ["loudness", "transcript"]]), ...range(900) });
    case 3:
      return rank({ by: rng.pick(["clean", "best", "stability", "sharpness", "exposure"]), window: rng.int(1, 30), media: ["cam", "cam-2", "cam-3"] });
    case 4:
      return grid({ item: rng.pick(["music", "beat"]), ...range(3300), snap: Array.from({ length: rng.int(0, 5) }, () => rng.int(0, 3300)) });
    default:
      return read({ media: rng.pick(["cam", "mic"]), format: rng.pick(["text", "words"]), from: rng.pick([0, 0, 7, 20]), ...range(900) });
  }
}

const SAMPLE_RATE = 8000;

/** Clicks at 120 beats a minute, between two silences. */
export function writeClicks(play: Play, name: string, seconds: number) {
  const samples = new Int16Array(seconds * SAMPLE_RATE);
  for (let beat = 4; beat < (seconds - 2) * 2; beat++)
    for (let at = 0; at < 400; at++) samples[(beat * SAMPLE_RATE) / 2 + at] = Math.round(24_000 * Math.exp(-at / 90) * Math.sin(at * 0.9));
  const header = Buffer.alloc(44);
  header.write("RIFF", 0);
  header.writeUInt32LE(36 + samples.byteLength, 4);
  header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20);
  header.writeUInt16LE(1, 22);
  header.writeUInt32LE(SAMPLE_RATE, 24);
  header.writeUInt32LE(SAMPLE_RATE * 2, 28);
  header.writeUInt16LE(2, 32);
  header.writeUInt16LE(16, 34);
  header.write("data", 36);
  header.writeUInt32LE(samples.byteLength, 40);
  writeFileSync(play.path(name), Buffer.concat([header, Buffer.from(samples.buffer)]));
}

/** An ffmpeg that waits with a file until `<scratch>/go` is there, and then can't read it. */
export function writeSlowFfmpeg(play: Play) {
  const folder = play.path("bin");
  mkdirSync(folder, { recursive: true });
  const waits = `case "$*" in *"-i "*) while [ ! -e "${play.path("go")}" ]; do sleep 0.02; done ;; esac`;
  writeFileSync(join(folder, "ffmpeg"), `#!/bin/sh\n${waits}\necho "take.mp4: Invalid data found when processing input" >&2\nexit 8\n`, { mode: 0o755 });
}
