import { SPOKEN_ANSWERERS } from "../answer/spoken.ts";
import type { Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import type { Draft, Generation } from "./families.ts";
import * as parts from "./parts.ts";
import { captionFile, cuesToImport } from "./subtitleFiles.ts";
import { type Talk, talkOf, talkProject } from "./talk.ts";

type Json = Record<string, any>;
const { maybe, without } = parts;

const QUESTIONS = 12;
const SPEAKING = ["cam", "voice", "phone"] as const;
const LOOKS = ["text.caption", "text.title", "text.highlight", "text.lower-third"] as const;
const STYLES = ["box", "outline", "karaoke", "highlight", "word-box", "big-yellow", "minimal", "card", "gone"] as const;
const MODES = ["line", "word", "single"] as const;
const PAUSES = [0.3, 0.3, 0.5, 0.5, 0.5, 0.8, 1, 0.12, 0.01, 0] as const;
const FIXES = [null, "", " ", "Argent", "two  words", " żółw\n", "a word that is much longer than thirty letters"] as const;

const WRONG_RANGES: ReadonlyArray<(count: number) => Json> = [
  () => ({ from: 4, to: 2 }),
  () => ({ from: 0.5, to: 2 }),
  () => ({ from: -1, to: 0 }),
  (count) => ({ from: 0, to: count }),
];
const WRONG_LINES: ReadonlyArray<Json> = [{ maxChars: 3 }, { maxLines: 3 }, { maxWords: 1.5 }, { pause: 11 }, { colour: 2 }, { maxSeconds: 0 }];
const WRONG_AGENT_FIELDS: ReadonlyArray<Json> = [
  { item: 7 },
  { words: [] },
  { words: "w1" },
  { words: [{ word: "one", text: "x" }] },
  { words: [{ word: 1 }] },
  { words: [null] },
  { breaks: null },
  { breaks: [{ word: "w1", on: "yes" }] },
  { lines: [2] },
  { hideFillers: 1 },
  { mode: null },
  { mode: ["line"] },
  { text: "x", colour: "red" },
  { cover: "yes" },
];

/** Asks about the speech of one project. */
class SpokenWriter {
  readonly project: Project;
  readonly rng: Random;
  readonly generation: Generation;
  private readonly talks: ReadonlyMap<string, Talk>;

  constructor(generation: Generation, project: Project, rng: Random) {
    this.generation = generation;
    this.project = project;
    this.rng = rng;
    this.talks = new Map(SPEAKING.map((media) => [media, talkOf(project, media, rng)]));
  }

  chance = (share: number) => this.rng.chance(share);
  pick = <T>(values: ReadonlyArray<T>) => this.rng.pick(values);
  maybe = <T>(share: number, make: () => T) => maybe(this.rng, share, make);

  private items = () => this.project.tracks.flatMap((t) => t.items);
  private ids = (wanted: (type: string) => boolean) => this.items().flatMap((i) => (wanted(i.type) ? [i.id] : []));
  private wordsIn = (item: string) => this.items().find((i) => i.id === item)?.words ?? [];

  speech = (media: string): Talk => this.talks.get(media) ?? { words: [] };

  media(): string {
    return this.chance(0.04) ? this.pick(["gone", "drone", "photo", "hum"]) : this.pick(["cam", "cam", "cam", "voice", "voice", "phone"]);
  }

  /** An item off the main track, or none for what the main track says. */
  source(): string | undefined {
    const off = this.project.tracks.filter((t) => t.role !== "main").flatMap((t) => t.items);
    return off.length && this.chance(0.45) ? this.pick(off).id : undefined;
  }

  captions(): string {
    const captions = this.ids((type) => type === "captions");
    return captions.length && this.chance(0.96) ? this.pick(captions) : "gone";
  }

  transcribed(): Json {
    const some = this.rng.some(SPEAKING, 0.85);
    return Object.fromEntries(some.map((media) => [media, this.speech(media)]));
  }

  /** The words on the timeline, by their recognised times. */
  countOfWords({ transcribed, source }: Json): number {
    const { panel } = this.generation.core.spoken;
    const words = new Map(Object.entries<any>(transcribed).map(([id, { words }]) => [id, { words }]));
    return panel.wordsOfEdit(this.project, words, panel.scopeOf(this.project, source)).length;
  }

  private wordRange(count: number): Json {
    if (this.chance(0.03)) return this.pick(WRONG_RANGES)(count);
    const from = this.rng.int(0, count - 1);
    return { from, to: Math.min(count - 1, from + this.pick([0, 0, 1, 2, 3, 8])) };
  }

  cutRequest(media: string): Json {
    const { rng } = this;
    const count = this.speech(media).words.length;
    const main = this.project.tracks.find((t) => t.role === "main")!.items.map((i) => i.id);
    const scope = this.chance(0.35) ? this.scopeItems() : undefined;
    const owners = scope?.length ? scope : main;
    const range = () => without({ ...this.wordRange(count), clip: owners.length ? this.maybe(0.15, () => rng.pick(owners)) : undefined });
    return without({
      remove: count ? this.maybe(0.9, () => Array.from({ length: rng.int(1, 4) }, range)) : undefined,
      pauses: this.maybe(0.35, () => ({ min: rng.pick(PAUSES) })),
      fillers: this.maybe(0.35, () => true),
      clips: this.maybe(0.12, () => rng.some(main, 0.6)),
      items: scope,
    });
  }

  private scopeItems(): Array<string> {
    const source = this.source();
    const scope = source === undefined ? undefined : this.generation.core.spoken.transcript.transcriptScope(this.project, source);
    if (scope && this.chance(0.85)) return [...scope.items];
    const playing = this.ids((type) => type === "clip" || type === "audio");
    return this.rng.some(playing, 0.4);
  }

  private captionLines(): Json {
    const { rng } = this;
    if (rng.chance(0.06)) return { ...rng.pick(WRONG_LINES) };
    return without({
      maxChars: this.maybe(0.5, () => rng.int(4, 60)),
      maxLines: this.maybe(0.5, () => rng.int(1, 2)),
      maxSeconds: this.maybe(0.3, () => rng.decimal(0.1, 5)),
      maxWords: this.maybe(0.3, () => rng.int(1, 8)),
      pause: this.maybe(0.3, () => rng.decimal(0, 2)),
    });
  }

  private word(item: string): number {
    const count = this.wordsIn(item).length;
    return this.chance(0.03) ? this.pick([count, -1, 1.5]) : this.rng.int(0, Math.max(0, count - 1));
  }

  private fixes(item: string): Array<Json> {
    return Array.from({ length: this.pick([1, 1, 1, 2, 4]) }, () => {
      const index = this.word(item);
      return { index, text: this.pick([...FIXES, this.wordsIn(item)[index]?.text ?? "x"]) };
    });
  }

  private breaks = (item: string) => Array.from({ length: this.pick([1, 1, 2, 3]) }, () => ({ index: this.word(item), on: this.chance(0.7) }));

  private resetLines(): Json {
    const lines = this.captionLines();
    for (const key of Object.keys(lines)) if (this.chance(0.2)) lines[key] = null;
    return lines;
  }

  captionEdit(item: string): Json {
    return without({
      words: this.maybe(0.5, () => this.fixes(item)),
      breaks: this.maybe(0.35, () => this.breaks(item)),
      mode: this.maybe(0.25, () => (this.chance(0.05) ? "loud" : this.pick(MODES))),
      lines: this.maybe(0.25, () => this.resetLines()),
      hideFillers: this.maybe(0.25, () => this.chance(0.6)),
      cover: this.maybe(0.2, () => this.chance(0.9)),
    });
  }

  /** The same edit as an agent writes it, some with a mistake. */
  agentOp(item: string): Json {
    if (this.chance(0.15)) return { op: "update_item", item, set: this.pick<Json>([{ mode: "single" }, { edits: null }, { breaks: null }]) };
    const { words, breaks, ...rest } = this.captionEdit(item);
    const id = (index: number) => this.pick<number | string>([index, `w${index}`, `${index}`]);
    const op = without({
      op: "edit_captions",
      item,
      words: words?.map((w: Json) => ({ word: id(w.index), text: w.text })),
      breaks: breaks?.map((b: Json) => without({ word: id(b.index), on: b.on && this.chance(0.5) ? undefined : b.on })),
      ...rest,
    });
    return this.chance(0.12) ? { ...op, ...this.pick(WRONG_AGENT_FIELDS) } : op;
  }

  captionRequest(): Json {
    const media = this.media();
    const { rng } = this;
    return without({
      media,
      speech: this.speech(media),
      mode: this.maybe(0.5, () => (rng.chance(0.03) ? "loud" : rng.pick(MODES))),
      look: this.maybe(0.5, () => (rng.chance(0.03) ? "text.unknown" : rng.pick(LOOKS))),
      captionStyle: this.maybe(0.4, () => rng.pick(STYLES)),
      lines: this.maybe(0.4, () => this.captionLines()),
      hideFillers: this.maybe(0.3, () => rng.chance(0.6)),
      id: this.maybe(0.1, () => rng.pick(["my-captions", "main", "cam", ...this.ids(() => true).slice(0, 2)])),
    });
  }
}

type Write = (w: SpokenWriter) => Json;
type Table = Readonly<Record<string, readonly [weight: number, write: Write]>>;

const read: Write = (w) => ({ transcribed: w.transcribed(), source: w.source() });

const cut: Write = (w) => {
  const media = w.media();
  return { media, speech: w.speech(media), request: w.cutRequest(media) };
};

const cutWords: Write = (w) => {
  const asked = read(w);
  const from = w.rng.int(0, Math.max(0, w.countOfWords(asked) - 1));
  return { ...asked, from, to: from + w.pick([0, 1, 1, 2, 3, 6, 15, 40]) };
};

const transcriptQuestions: Table = {
  "transcript.heard": [2, (w) => ({ speech: w.speech(w.pick(SPEAKING)) })],
  "transcript.fillers": [1, (w) => ({ speech: w.speech(w.pick(SPEAKING)) })],
  "transcript.pauses": [2, (w) => ({ speech: w.speech(w.pick(SPEAKING)), min: w.pick([0.3, 0.5, 1]) })],
  "transcript.margins": [0.1, () => ({ fps: parts.FPS })],
  "transcript.envelope": [0.4, (w) => ({ stored: storedEnvelope(w.rng) })],
  "transcript.cut": [8, cut],
  "transcript.words": [2, read],
  "transcript.cutWords": [4, cutWords],
  "transcript.removePauses": [2, (w) => ({ ...read(w), min: w.pick(PAUSES) })],
  "transcript.removeFillers": [2, read],
  "transcript.makeCaptions": [2, (w) => ({ ...read(w), mode: w.pick(MODES), look: w.pick(LOOKS), captionStyle: w.maybe(0.5, () => w.pick(STYLES)) })],
};

function storedEnvelope(rng: Random): Json {
  const bytes = Buffer.from(Array.from({ length: rng.int(0, 40) }, () => rng.int(0, 255)));
  const data = rng.weighted<string>([
    [8, bytes.toString("base64")],
    [2, bytes.toString("base64").replaceAll("=", "")],
    [1, "not base64!"],
    [1, "QUI"],
    [1, "Q"],
  ]);
  return without({ rate: rng.pick([100, 100, 50, 0]), db0: maybe(rng, 0.95, () => -100), step: 0.5, data });
}

const edit: Write = (w) => {
  const item = w.captions();
  return { item, edit: w.captionEdit(item) };
};

const agentEdit: Write = (w) => {
  const item = w.captions();
  return { ops: Array.from({ length: w.pick([1, 1, 2, 3]) }, () => w.agentOp(item)) };
};

const CANVASES = [
  { width: 1920, height: 1080, fps: 30 },
  { width: 1080, height: 1920, fps: 25 },
  { width: 640, height: 361, fps: 60 },
] as const;
const CODES = ["en", "ENG", " pl-PL", "de_AT", "xx", "xyz", "", "żół", "english"];
const NAMES = ["a.srt", "B.VTT", "a.b/c", "srt", "x.srt.txt", "c:\\x.y\\file", ".srt", "a.", "żółw.Srt"];

const captionQuestions: Table = {
  "captions.cards": [2, (w) => ({ item: w.captions() })],
  "captions.make": [5, (w) => w.captionRequest()],
  "captions.edit": [6, edit],
  "captions.style": [2, (w) => ({ item: w.captions(), style: w.pick(STYLES) })],
  "captions.highlight": [2, (w) => ({ item: w.captions(), patch: highlight(w.rng) })],
  "captions.agent": [4, agentEdit],
  "captions.styles": [0.1, (w) => ({ canvas: w.pick(CANVASES) })],
  "captions.cues": [3, () => ({})],
  "captions.readFile": [5, (w) => captionFile(w.rng)],
  "captions.importFiles": [2, (w) => ({ files: Array.from({ length: w.pick([1, 1, 2]) }, () => cuesToImport(w.rng)) })],
  "captions.fileNames": [0.2, () => ({ codes: CODES, names: NAMES })],
};

function highlight(rng: Random): Json {
  const color = () => rng.pick([null, "#FFD23F", "#3DDC84", ""]);
  return without({ accent: maybe(rng, 0.5, color), karaoke: maybe(rng, 0.4, () => rng.pick([true, false])), accentBox: maybe(rng, 0.4, color) });
}

const WITHOUT_PROJECT = new Set([
  "transcript.heard",
  "transcript.fillers",
  "transcript.pauses",
  "transcript.margins",
  "transcript.envelope",
  "captions.styles",
  "captions.readFile",
  "captions.fileNames",
]);

const CUTS = new Set(["transcript.cut", "transcript.cutWords", "transcript.removePauses", "transcript.removeFillers"]);

/**
 * Whether the planner of the TypeScript app trips over itself: the ops can't be an edit, or a
 * second cut of one plan changes what the one before it left in memory (an animation inside an op
 * already made, or the loop that the pieces of a split share until the project is read again).
 */
function tripsOverItself({ core }: Generation, project: Project, fn: string, input: Json): boolean {
  if (!CUTS.has(fn)) return false;
  const { ops = [], done } = SPOKEN_ANSWERERS[fn]!(core, input, project) as { ops?: Array<Json>; done?: Json };
  if (done?.refusal?.kind === "malformed") return true;
  if (fn === "transcript.cut") return false;
  const animated = ops.filter((op) => op.set?.animation).map((op) => op.item);
  const looped = new Set(project.tracks.flatMap((track) => track.items.filter((item) => item.animation?.loop).map((item) => item.id)));
  return new Set(animated).size < animated.length || ops.some((op) => op.op === "split_item" && looped.has(op.item));
}

function* drafts(generation: Generation, project: Project, rng: Random, family: string, table: Table): Generator<Draft> {
  const define = `@${family}-${generation.seed}`;
  yield { define, project };
  const writer = new SpokenWriter(generation, project, rng);
  const choices = Object.entries(table).map(([fn, [weight]]) => [weight, fn] as const);
  for (let index = 0; index < QUESTIONS; index++) {
    const fn = rng.weighted(choices);
    const input = asJson(table[fn]![1](writer));
    if (tripsOverItself(generation, project, fn, input)) continue;
    const on = WITHOUT_PROJECT.has(fn) ? {} : { project: define };
    yield { id: `${fn}.${generation.seed}.${index}`, fn, input: { ...on, ...input }, tolerance: "float-sum" };
  }
}

/** The questions about captions need some. */
function withCaptions(project: Project, rng: Random): Project {
  if (project.tracks.some((t) => t.items.some((i) => i.type === "captions"))) return project;
  const { words, mode, edits, breaks, lines, style } = parts.captionFields(rng);
  const item = without({ id: "captions-7", type: "captions", source: "cam", start: 0, duration: 300, coversMain: true, words, mode, edits, breaks, lines, style });
  const track = { id: "captions-track-7", kind: "text", name: "Captions", items: [item] };
  return { ...project, tracks: [track, ...project.tracks] } as unknown as Project;
}

export const transcriptDrafts = (generation: Generation, rng: Random) => drafts(generation, talkProject(generation, rng), rng, "transcript", transcriptQuestions);
export const captionDrafts = (generation: Generation, rng: Random) => drafts(generation, withCaptions(talkProject(generation, rng), rng), rng, "captions", captionQuestions);
