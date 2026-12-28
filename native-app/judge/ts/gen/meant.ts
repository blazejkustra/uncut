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
 * are shared out evenly between cards and lines, so the captions are left out where that changes them.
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

/** The captions that are split another way at a frame. */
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

const TIMES = ["speed", "speedKeys", "reverse", "loop", "hold"] as const;

/**
 * A project to edit without what the native app does in another way: linked sound always goes along and
 * makes room, and a locked section can hold captions that are split by what is said after it.
 */
export function projectOfSameEdits(project: Project): Project {
  const unlink = ({ link, linkedTo, ...item }: Item): Item => item;
  const tracks = project.tracks.map((track) => ({ ...track, items: track.items.map(unlink) }));
  const { sections, ...open } = project;
  return { ...(hasCaptions(project) ? open : project), tracks };
}

const hasCaptions = (project: Project) => project.tracks.some((track) => track.items.some((item) => item.type === "captions"));

/**
 * Whether both apps make the edit in the same way. It links nothing, leaves the time of sounds alone and
 * locks nothing beside captions.
 */
export function isSameEdit(project: Project, step: Step): boolean {
  if (step.do !== "edit") return true;
  if (/"link(edTo)?":"/.test(JSON.stringify(step.ops))) return false;
  const items = new Map(project.tracks.flatMap((track) => track.items.map((item) => [item.id, item])));
  const ops = step.ops as ReadonlyArray<any>;
  const differs = (op: any) => {
    const item = items.get(op?.item);
    if (!item) return hasCaptions(project) && !!op?.set?.sections;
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

/** The frames of every run of words that takes several cards or lines, or has a word alone after a short pause. */
function splitSpans(core: Core, project: Project, item: Item): Array<readonly [number, number]> {
  const { pause } = core.captionRules.captionSettings(item, project);
  const shortPause = pause * 3 * project.canvas.fps;
  const breaks = new Set(item.breaks ?? []);
  const withoutWindow: Item = { ...item, coversMain: true };
  const runs: Array<Array<Card>> = [];
  let isLone = false;
  for (const card of core.captions.captionCards(project, withoutWindow)) {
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
  return resplit.map((cards) => [cards[0]!.from, cards.at(-1)!.to]);
}

function endsSentence(core: Core, word: string): boolean {
  const { SENTENCE_END, ABBREVIATIONS } = core.captionRules;
  return SENTENCE_END.test(word) && !ABBREVIATIONS.has(word.toLowerCase().replace(/["'”’)\]]+$/, ""));
}

const MIXED_SPEEDS = "; mixed speeds in one demo read as dishonest.";
const MIXED_SPEEDS_NOW = ". In a demo, viewers can't tell what runs at its real speed.";
const ONE_SPEED = /"Use (one speed for all footage and say it once in the post \(.*?\)\.)"/g;
const ONE_SPEED_NOW = '"If this is a demo, use $1 In other videos this is fine."';

/** The answer with the sentences that have other words in the native app. */
export function inNativeWords(answer: Answer): Answer {
  return JSON.parse(JSON.stringify(answer).replaceAll(MIXED_SPEEDS, MIXED_SPEEDS_NOW).replace(ONE_SPEED, ONE_SPEED_NOW));
}

/** Whether captions name a media for single words: the native app looks for that media too. */
export function namesOtherTakes({ fn, input }: Question): boolean {
  if (fn !== "validate.project") return false;
  const lists = (value: any, key: string): Array<any> => (Array.isArray(value?.[key]) ? value[key] : []);
  const items = lists(input.project, "tracks").flatMap((track) => lists(track, "items"));
  return items.some((item) => item?.type === "captions" && lists(item, "words").some((word) => word?.source));
}
