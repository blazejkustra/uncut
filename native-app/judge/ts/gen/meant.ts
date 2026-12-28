import type { Answer, Case } from "../lib/cases.ts";
import type { Core, Item, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import { visualsAt, withMoves } from "../answer/frames.ts";
import type { Step } from "../answer/index.ts";

type Question = Pick<Case, "id" | "fn" | "input">;
type Card = ReturnType<Core["captions"]["captionCards"]>[number];

/**
 * What the native app does differently on purpose at a frame. Graphics and components take the moves
 * of texts, so the TypeScript app's own moves of a text say where they are. The words of a sentence
 * are shared out evenly between cards and lines and only heard inside the block of the captions, so the
 * captions are left out where that changes them.
 */
export function visualsAsMeant(core: Core, project: Project, question: Question): Array<Question & { expect: Answer }> {
  const flat = core.nesting.flattenSequences(project);
  const isSplitAt = splitCaptions(core, flat);
  const byCaptions = Map.groupBy(question.input.frames as ReadonlyArray<number>, (frame) => isSplitAt(frame).join(" "));
  return [...byCaptions].map(([hidden, frames]) => {
    const seen = hidden ? without(flat, new Set(hidden.split(" "))) : flat;
    const id = hidden ? `${question.id}.without.${hidden.replaceAll(" ", ".")}` : question.id;
    const input = { project: hidden ? seen : question.input.project, frames };
    return { ...question, id, input, expect: { ok: asJson(withMoves(core, seen, frames)) } };
  });
}

/** The captions that are split or cut another way at a frame. */
function splitCaptions(core: Core, flat: Project): (frame: number) => Array<string> {
  const captions = flat.tracks.flatMap((track) => track.items.filter((item) => item.type === "captions"));
  const splits = captions.map((item) => ({ item, spans: splitSpans(core, flat, item) }));
  return (frame) => {
    const at = Math.floor(frame + 1e-9);
    return splits.filter(({ spans }) => spans.some(([from, to]) => at >= from && at < to)).map(({ item }) => item.id);
  };
}

/** The frames whose captions are split as in the TypeScript app. */
export function framesOfSameCaptions(core: Core, project: Project, frames: ReadonlyArray<number>): Array<number> {
  const isSplitAt = splitCaptions(core, core.nesting.flattenSequences(project));
  return frames.filter((frame) => !isSplitAt(frame).length);
}

const HOUSE_FONTS: Readonly<Record<string, string>> = { "DM Sans": "sans", "DM Mono": "mono" };

/** A theme's fonts reach the looks in the native app. Here such a text names the font of its look itself. */
export function withFontsOfLooks(core: Core, project: Project): Project {
  const named = (item: Item): Item => {
    const { font } = core.looks.textLook(item.style?.preset);
    const isThemed = HOUSE_FONTS[font] && project.theme?.fonts?.[HOUSE_FONTS[font]];
    return isThemed && !item.style?.font ? { ...item, style: { ...item.style, font } } : item;
  };
  return { ...project, tracks: project.tracks.map((track) => ({ ...track, items: track.items.map(named) })) };
}

const WORDLESS = { component: "component.shape", props: { kind: "rectangle" } };

/**
 * In the native app a kicker with its title is one text, and a component with words that outlasts the
 * texts holds the closing line. Here no texts belong together, and only shapes outlast them.
 */
export function withTextsAlone(core: Core, project: Project): Project {
  const starts = core.rules.resolveStarts(project);
  const endOf = (item: Item) => (starts.get(item.id) ?? 0) + item.duration;
  const shown = project.tracks.filter((track) => track.kind === "text" && !track.hidden);
  const texts = shown.flatMap((track) => track.items).filter((item) => item.type === "text" && /[\p{L}\p{N}]/u.test(item.text ?? ""));
  const lastEnd = Math.max(0, ...texts.map(endOf));
  const alone = ({ group, ...item }: Item): Item => item;
  const plain = (item: Item): Item => {
    if (item.type === "text") return alone(item);
    return item.type === "component" && endOf(item) > lastEnd ? { ...item, ...WORDLESS } : item;
  };
  return { ...project, tracks: project.tracks.map((track) => ({ ...track, items: track.items.map(plain) })) };
}

const TIMES = ["speed", "speedKeys", "reverse", "loop", "hold"] as const;

/**
 * A project to edit without what the native app does in another way: linked sound always goes along and
 * makes room, captions over the whole film grow and shrink with it, review notes move with their shot,
 * and a locked section can hold captions that are split by what is said after it.
 */
export function projectOfSameEdits(project: Project): Project {
  const alone = ({ link, linkedTo, coversMain, ...item }: Item): Item => item;
  const tracks = project.tracks.map((track) => ({ ...track, items: track.items.map(alone) }));
  const { reviewNotes, ...unreviewed } = project;
  const { sections, ...open } = unreviewed;
  return { ...(hasCaptions(project) ? open : unreviewed), tracks };
}

const hasCaptions = (project: Project) => project.tracks.some((track) => track.items.some((item) => item.type === "captions"));

/**
 * Whether both apps make the edit in the same way. It links nothing, leaves the time of sounds alone,
 * locks nothing beside captions, adds no review notes or captions over the whole film, and takes no
 * sequence of several tracks apart.
 */
export function isSameEdit(project: Project, step: Step): boolean {
  if (step.do !== "edit") return true;
  if (/"link(edTo)?":"|"coversMain":true|"reviewNotes":\[\{/.test(JSON.stringify(step.ops))) return false;
  const items = new Map(project.tracks.flatMap((track) => track.items.map((item) => [item.id, item])));
  const ops = step.ops as ReadonlyArray<any>;
  const layered = new Set(project.sequences?.filter((sequence) => sequence.tracks.length > 1).map((sequence) => sequence.id));
  const differs = (op: any) => {
    const item = items.get(op?.item);
    if (!item) return hasCaptions(project) && !!op?.set?.sections;
    if (op.op === "unnest_item" && layered.has(item.sequence!)) return true;
    const setsTime = TIMES.some((key) => key in (op.set ?? {}));
    const slipsTimed = op.op === "slip_item" && TIMES.some((key) => item[key]);
    return slipsTimed || (setsTime && (item.type === "audio" || ops.length > 1));
  };
  return !ops.some(differs);
}

const without = (project: Project, ids: ReadonlySet<string>): Project => ({
  ...project,
  tracks: project.tracks.map((track) => ({ ...track, items: track.items.filter((item) => !ids.has(item.id)) })),
});

/** Where the end of the block cuts a card. The native app shows only the words that are heard inside the block. */
function cutSpans(core: Core, project: Project, item: Item, cards: ReadonlyArray<Card>): Array<readonly [number, number]> {
  const start = item.start ?? 0;
  const end = start + item.duration;
  const film = item.anyTrack ? core.rules.projectDuration(project) : core.rules.mainEnd(project);
  if (item.coversMain && start <= 0 && end >= film) return [];
  const isDrawn = (card: Card) => item.coversMain || (card.from < end && card.to > start);
  const isHeard = ({ from, to }: Card["words"][number]) => (from + to) / 2 >= start && (from + to) / 2 < end;
  const isWhole = (card: Card) => card.from >= start && card.to <= end && card.words.every(isHeard);
  const cut = cards.filter((card) => isDrawn(card) && !isWhole(card));
  return cut.map((card) => [card.from, card.to]);
}

/**
 * The frames of every run of words that takes several cards or lines, or has a word alone after a short
 * pause, and of the cards that the end of the block cuts. Of captions with keys, which move them only in
 * the native app, the frames of every card, and of captions with two voices at once every frame.
 */
function splitSpans(core: Core, project: Project, item: Item): Array<readonly [number, number]> {
  const { pause } = core.captionRules.captionSettings(item, project);
  const shortPause = pause * 3 * project.canvas.fps;
  const breaks = new Set(item.breaks ?? []);
  const withoutWindow: Item = { ...item, coversMain: true };
  const runs: Array<Array<Card>> = [];
  let isLone = false;
  const cards = core.captions.captionCards(project, withoutWindow);
  if (hasVoicesAtOnce(cards)) return [[-Infinity, Infinity]];
  if (item.keys?.length) return cards.map((card) => [card.from, card.to]);
  for (const card of cards) {
    const last = runs.at(-1)?.at(-1);
    const [first] = card.words;
    const lastWord = last?.words.at(-1);
    const isOver = !last || last.clip !== card.clip || breaks.has(first!.index) || endsSentence(core, lastWord!.text);
    const silence = first!.from - (lastWord?.to ?? 0);
    const hasHidden = first!.index > (lastWord?.index ?? 0) + 1;
    const goesOn = silence < pause * project.canvas.fps - 1e-9;
    const joins = silence < shortPause && (isLone || card.words.length === 1);
    if (!isOver && (goesOn || joins || hasHidden)) runs.at(-1)!.push(card);
    else runs.push([card]);
    isLone = card.words.length === 1;
  }
  const resplit = runs.filter((cards) => cards.length > 1 || cards[0]!.lines.length > 1);
  return [...resplit.map((run) => [run[0]!.from, run.at(-1)!.to] as const), ...cutSpans(core, project, item, cards)];
}

/** Whether a clip speaks on after another has begun: there the TypeScript app starts a new card at each change. */
function hasVoicesAtOnce(cards: ReadonlyArray<Card>): boolean {
  const clips = cards.map((card) => card.clip);
  return clips.some((clip, index) => clip !== clips[index - 1] && clips.indexOf(clip) < index);
}

function endsSentence(core: Core, word: string): boolean {
  const { SENTENCE_END, ABBREVIATIONS } = core.captionRules;
  return SENTENCE_END.test(word) && !ABBREVIATIONS.has(word.toLowerCase().replace(/["'”’)\]]+$/, ""));
}

const MIXED_SPEEDS = "; mixed speeds in one demo read as dishonest.";
const MIXED_SPEEDS_NOW = ". In a demo, viewers can't tell what runs at its real speed.";
const ONE_SPEED = /"Use (one speed for all footage and say it once in the post \(.*?\)\.)"/g;
const ONE_SPEED_NOW = '"If this is a demo, use $1 In other videos this is fine."';

const UNNESTED = "can't be unnested: that needs the whole sequence, used once";
const UNNESTED_BEFORE = `${UNNESTED}, with one track`;

/** The answer with the sentences that have other words in the native app. */
export function inNativeWords(answer: Answer): Answer {
  const text = JSON.stringify(answer).replaceAll(MIXED_SPEEDS, MIXED_SPEEDS_NOW).replaceAll(UNNESTED_BEFORE, UNNESTED);
  return JSON.parse(text.replace(ONE_SPEED, ONE_SPEED_NOW));
}

/** Whether captions name a media for single words: the native app looks for that media too. */
export function namesOtherTakes({ fn, input }: Question): boolean {
  if (fn !== "validate.project") return false;
  const lists = (value: any, key: string): Array<any> => (Array.isArray(value?.[key]) ? value[key] : []);
  const items = lists(input.project, "tracks").flatMap((track) => lists(track, "items"));
  return items.some((item) => item?.type === "captions" && lists(item, "words").some((word) => word?.source));
}
