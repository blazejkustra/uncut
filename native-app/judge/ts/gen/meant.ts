import type { Answer, Case } from "../lib/cases.ts";
import type { Core, Item, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import { visualsAt } from "../answer/frames.ts";

type Question = Pick<Case, "id" | "fn" | "input">;
type Card = ReturnType<Core["captions"]["captionCards"]>[number];

/**
 * What the native app does differently on purpose at a frame. Graphics and components take the moves
 * of texts, so the TypeScript app's own moves of a text say where they are. The words of a sentence
 * are shared out evenly between cards and lines, so the captions are left out where that changes them.
 */
export function visualsAsMeant(core: Core, project: Project, question: Question): Array<Question & { expect: Answer }> {
  const flat = core.nesting.flattenSequences(project);
  const splits = flat.tracks.flatMap((track) => track.items.filter((item) => item.type === "captions")).map((item) => ({ item, spans: splitSpans(core, flat, item) }));
  const byCaptions = Map.groupBy(question.input.frames as ReadonlyArray<number>, (frame) => {
    const at = Math.floor(frame + 1e-9);
    const isSplit = splits.filter(({ spans }) => spans.some(([from, to]) => at >= from && at < to));
    return isSplit.map(({ item }) => item.id).join(" ");
  });
  return [...byCaptions].map(([hidden, frames]) => {
    const seen = hidden ? without(flat, new Set(hidden.split(" "))) : flat;
    const id = hidden ? `${question.id}.without.${hidden.replaceAll(" ", ".")}` : question.id;
    const input = { project: hidden ? seen : question.input.project, frames };
    return { ...question, id, input, expect: { ok: asJson(withMoves(core, seen, frames)) } };
  });
}

const without = (project: Project, ids: ReadonlySet<string>): Project => ({
  ...project,
  tracks: project.tracks.map((track) => ({ ...track, items: track.items.filter((item) => !ids.has(item.id)) })),
});

const takesMoves = ({ type, animation }: Item) => (type === "graphic" || type === "component") && (animation?.in || animation?.out || animation?.loop);

/** The keys of a text move it too, while those of a component move its box: only its opacity takes both. */
function withMoves(core: Core, project: Project, frames: ReadonlyArray<number>) {
  const moving = new Set(project.tracks.flatMap((track) => track.items.filter(takesMoves).map((item) => item.id)));
  const seen = visualsAt(core, changed(project, moving, { text: "" }), frames);
  const unkeyed = visualsAt(core, changed(project, moving, { text: "", keys: undefined }), frames);
  return seen.map(({ frame, visuals }, index) => ({
    frame,
    visuals: visuals.map((visual, layer) => (moving.has(visual.item) ? { ...visual, motion: unkeyed[index]!.visuals[layer]!.motion } : visual)),
  }));
}

const changed = (project: Project, ids: ReadonlySet<string>, change: object): Project => ({
  ...project,
  tracks: project.tracks.map((track) => ({ ...track, items: track.items.map((item) => (ids.has(item.id) ? { ...item, ...change } : item)) })),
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
