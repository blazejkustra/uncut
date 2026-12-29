import type { Answer, Case } from "../lib/cases.ts";
import type { Core, Item, Op, Problem, Project } from "../lib/core.ts";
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

/** Inter stands in for the system font in the native app and counts as one typeface with it. Here those texts name the house font. */
export function withOneHouseFont(project: Project): Project {
  if ("sans" in (project.theme?.fonts ?? {})) return project;
  const named = (item: Item): Item => (item.style?.font === "Inter" ? { ...item, style: { ...item.style, font: "DM Sans" } } : item);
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

/** Graphics and components take the moves of texts in the native app. Here they keep only entrances that begin alike in both. */
export function withSameEntrances(core: Core, project: Project): Project {
  const opacityOf = (item: Item, text?: string) => core.timeline.animationAt({ ...item, text }, 0, project.canvas).opacity;
  const plain = (item: Item): Item => {
    const isMoved = item.type === "component" || item.type === "graphic";
    if (!isMoved || !item.animation?.in || opacityOf(item) === opacityOf(item, "")) return item;
    const { in: _, ...animation } = item.animation;
    return { ...item, animation };
  };
  return { ...project, tracks: project.tracks.map((track) => ({ ...track, items: track.items.map(plain) })) };
}

/**
 * Where a sequence is cut inside a volume curve, the native app keeps the level at the new end. Here
 * the sounds that are cut there have no curve.
 */
export function withUncutCurves(core: Core, project: Project): Project {
  const MARK = 1000;
  const curved = new Set<string>();
  const inSequences = (change: (item: Item) => Item): Project => ({
    ...project,
    sequences: project.sequences?.map((sequence) => ({
      ...sequence,
      tracks: sequence.tracks.map((track) => ({ ...track, items: track.items.map(change) })),
    })),
  });
  const marked = inSequences((item) => {
    if (!item.gainKeys?.length) return item;
    curved.add(item.id);
    return { ...item, gainKeys: item.gainKeys.map((key, index, keys) => (index === keys.length - 1 ? { ...key, db: MARK } : key)) };
  });
  const played = core.nesting.flattenSequences(marked).tracks.flatMap((track) => track.items);
  const isCut = (id: string) => played.some((item) => item.id.endsWith(`--${id}`) && item.gainKeys?.at(-1)?.db !== MARK);
  const cut = new Set([...curved].filter(isCut));
  return inSequences(({ gainKeys, ...item }) => (cut.has(item.id) || !gainKeys ? item : { ...item, gainKeys }));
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
 * locks nothing beside captions, adds no review notes or captions over the whole film, takes no
 * sequence of several tracks apart, and cuts none with volume curves where a section is locked: the
 * TypeScript app loses the level at the cut and takes that for a change of the section.
 */
export function isSameEdit(project: Project, step: Step): boolean {
  if (step.do !== "edit") return true;
  if (/"link(edTo)?":"|"coversMain":true|"reviewNotes":\[\{/.test(JSON.stringify(step.ops))) return false;
  const items = new Map(project.tracks.flatMap((track) => track.items.map((item) => [item.id, item])));
  if (project.sections?.length && /"type":"captions"/.test(JSON.stringify(step.ops))) return false;
  const ops = step.ops as ReadonlyArray<any>;
  const layered = new Set(project.sequences?.filter((sequence) => sequence.tracks.length > 1).map((sequence) => sequence.id));
  const isLockedOverCurves = !!project.sections?.length && JSON.stringify(project.sequences ?? []).includes('"gainKeys"');
  const differs = (op: any) => {
    const item = items.get(op?.item);
    if (!item) return hasCaptions(project) && !!op?.set?.sections;
    const isCut = item.type === "sequence" && ["split_item", "trim_item"].includes(op.op);
    if (isCut && isLockedOverCurves) return true;
    if (op.op === "unnest_item" && layered.has(item.sequence!)) return true;
    const setsTime = TIMES.some((key) => key in (op.set ?? {}));
    const slipsTimed = op.op === "slip_item" && TIMES.some((key) => item[key]);
    return slipsTimed || (setsTime && (item.type === "audio" || ops.length > 1));
  };
  return !ops.some(differs);
}

/**
 * Whether the native app makes more of an edit: a volume curve that reaches past the new end of its
 * item is cut there, and captions of a part of the film go along with the speech they stand over.
 * Undoing a turn makes the edits after it again, so there it asks nothing of films that have captions.
 */
export function carriesMore(core: Core, first: Project, project: Project, step: Step, linksFollow: boolean): boolean {
  if (step.do === "undoTurn" || step.do === "redoTurn") return hasCaptions(first) || hasCaptions(project);
  if (step.do !== "edit") return false;
  const made = unchecked(core, project, step.ops as ReadonlyArray<Op>, linksFollow);
  if (!made) return false;
  const reachesPast = ({ code, path }: Problem) => code === "key-range" && path.endsWith("/gainKeys");
  return made.problems.some(reachesPast) || (hasCaptions(project) && speechOf(core, project) !== made.speech);
}

/** What an edit leaves, also when that has problems. Nothing for an edit that can't be made at all. */
function unchecked(core: Core, project: Project, ops: ReadonlyArray<Op>, linksFollow: boolean): { speech: string; problems: ReadonlyArray<Problem> } | undefined {
  try {
    const linked = linksFollow ? core.follow.withLinks(project, ops) : { ops };
    if ("problem" in linked) return undefined;
    const edited = core.ops.applyEdit(core.ops.createSession(project), { actor: "user", ops: linked.ops }).project;
    return { speech: speechOf(core, edited), problems: core.validation.validateProject(asJson(edited), core.modules) };
  } catch {
    return undefined;
  }
}

/** All that is heard or lies on the main track, with its times. */
function speechOf(core: Core, project: Project): string {
  const flat = core.nesting.flattenSequences(project);
  const starts = core.rules.resolveStarts(flat);
  const items = flat.tracks.filter((track) => track.kind !== "text").flatMap((track) => track.items);
  const timed = items.map((item) => [item.id, item.media, item.mute, starts.get(item.id), item.in, item.duration, ...TIMES.map((key) => item[key])]);
  return JSON.stringify(timed);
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

const LOOKS_REFUSED = '"path":"/textLooks","message":"must be equal to constant"';
const LOOKS_REFUSED_NOW = '"path":"/textLooks","message":"must be equal to one of the allowed values (1, 2)"';

/** The answer with the sentences that have other words in the native app. */
export function inNativeWords(answer: Answer): Answer {
  const text = JSON.stringify(answer)
    .replaceAll(MIXED_SPEEDS, MIXED_SPEEDS_NOW)
    .replaceAll(UNNESTED_BEFORE, UNNESTED)
    .replaceAll(LOOKS_REFUSED, LOOKS_REFUSED_NOW);
  return JSON.parse(text.replace(ONE_SPEED, ONE_SPEED_NOW));
}

/** Whether the native app checks a project in another way: captions may name a media for single words, and sounds may ramp and play backwards. */
export function isCheckedOtherwise({ fn, input }: Question): boolean {
  if (fn !== "validate.project") return false;
  const lists = (value: any, key: string): Array<any> => (Array.isArray(value?.[key]) ? value[key] : []);
  const items = lists(input.project, "tracks").flatMap((track) => lists(track, "items"));
  const namesTakes = (item: any) => item?.type === "captions" && lists(item, "words").some((word) => word?.source);
  const isTurned = (item: any) => item?.type === "audio" && (item.reverse || lists(item, "speedKeys").length > 0);
  return items.some((item) => namesTakes(item) || isTurned(item));
}

/** The native app has one action more. */
export function withNativeActions(core: Core): Core {
  const { ACTION_IDS, ACTIONS } = core.keymap;
  const id = "zoomToPart";
  const action = { id, group: "Edit", keys: ["Z"], does: "Zoom to a part of the picture" };
  const ids = ACTION_IDS as unknown as Array<string>;
  if (!ids.includes(id)) {
    ids.splice(ids.indexOf("deselect"), 0, id);
    (ACTIONS as unknown as Array<typeof action>).push(action);
  }
  return core;
}
