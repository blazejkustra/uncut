// project_read's project summary, and edit_captions' expansion.
import {
  type Project,
  subtitleCues,
  layout,
  mixNote,
  type Item,
  captionCardList,
  applyEdit,
  createSession,
  type Op,
  planCaptionEdit,
  locksNote,
  reviewNotesBlock,
  reviewNotesTurnBlock,
  sectionsNote,
  sequencesNote,
  hdrLabel,
} from "@uncut/core";
import { creditsText, creditsOf } from "@uncut/core/library";

/** D105: project_read's line about subtitles (cues from captions and Subtitles tracks), or undefined. */
function subtitleNote(project: Project): string | undefined {
  const n = subtitleCues(project).length;
  return n ? `${n} subtitle cue${n === 1 ? "" : "s"} (captions cards and Subtitles tracks): subtitles_export writes them as .srt or .vtt.` : undefined;
}

/** project_read lists at most this many item lines per track; `more` gives the range of the rest. */
export const OUTLINE_ITEMS = 40;

const OUTLINE_TEXT = 40;

const OUTLINE_NOTE =
  'Outline. Item lines: id type start+duration, then in, media, text and flags, in frames. items [ids] gives every field: read an item that way before update_item. range lists the lines in those frames. detail "items" gives every field of every item (with range, of those); detail "full" gives project.json.';

/** An item on one line: enough to find it, cut it, move it and place things next to it. */
function itemLine(it: Item, start: number): string {
  const x = it as Item & Record<string, unknown>;
  const text = typeof x.text === "string" ? (x.text.length > OUTLINE_TEXT ? `${x.text.slice(0, OUTLINE_TEXT - 3)}...` : x.text) : undefined;
  const transition = x.transitionIn as { module?: string; duration?: number } | undefined;
  const parts = [
    it.id,
    it.type,
    `${start}+${it.duration}`,
    x.in !== undefined ? `in ${x.in}` : "",
    it.media ?? "",
    text !== undefined ? JSON.stringify(text) : "",
    typeof x.component === "string" ? x.component : "",
    typeof x.src === "string" ? x.src : "",
    x.gap ? `gap ${x.gap}` : "",
    transition?.module ? `transition ${transition.module} ${transition.duration ?? ""}`.trim() : "",
    x.link ? `link ${x.link}` : x.linkedTo ? `linkedTo ${x.linkedTo}` : "",
    x.sequence ? `sequence ${x.sequence}` : "",
    x.locked ? "locked" : "",
    x.mute ? "mute" : "",
    it.type === "captions" ? `${Array.isArray(x.words) ? x.words.length : 0} words` : "",
  ];
  return parts.filter(Boolean).join(" ");
}

function mediaLine(m: Project["media"][number], fps: number): string {
  const { frames, width, height, hasAudio } = m.probe ?? {};
  const parts = [
    m.id,
    m.kind,
    JSON.stringify(m.name),
    frames ? `${frames}f ${Number((frames / fps).toFixed(2))}s` : "",
    width && height ? `${width}x${height}` : "",
    hasAudio ? "sound" : "",
    hdrLabel(m.probe?.colour) ?? "",
  ];
  return parts.filter(Boolean).join(" ");
}

function trackHead(t: Project["tracks"][number]) {
  return {
    id: t.id,
    kind: t.kind,
    ...(t.role ? { role: t.role } : {}),
    ...(t.name ? { name: t.name } : {}),
    ...(t.hidden ? { hidden: true } : {}),
    ...(t.locked ? { locked: true } : {}),
  };
}

/** A track's items as lines by start, capped, with where to read on when they don't fit. */
function outlineItems(items: ReadonlyArray<Item>, starts: ReadonlyMap<string, number>) {
  const startOf = (it: Item) => starts.get(it.id) ?? 0;
  const byStart = [...items].sort((a, b) => startOf(a) - startOf(b));
  const rest = byStart.slice(OUTLINE_ITEMS);
  return {
    count: items.length,
    ...(items.length ? { end: Math.max(...items.map((it) => startOf(it) + it.duration)) } : {}),
    items: byStart.slice(0, OUTLINE_ITEMS).map((it) => itemLine(it, startOf(it))),
    ...(rest.length
      ? { more: `${rest.length} more items: range {start ${startOf(rest[0]!)}, end ${Math.max(...rest.map((it) => startOf(it) + it.duration))}} lists them.` }
      : {}),
  };
}

/** What the outline and detail "items" answer beyond the tracks: the master and the notes. */
function projectNotes(project: Project) {
  return {
    ...(project.master ? { master: project.master } : {}),
    // Issue #118: what the user locked (edits that would change it are refused) and flagged to redo.
    ...(sectionsNote(project)
      ? {
          sections: sectionsNote(project),
          sectionsNote:
            "Redo the NOT OK sections. A LOCKED section's picture and sound must stay exactly as they are: change things around it only without shifting it (replace_range or update_item, never a ripple trim, delete or insert on Main before it).",
        }
      : {}),
    ...(locksNote(project)
      ? {
          locked: locksNote(project),
          lockedNote: "Only the user unlocks these. Edits that change or move them are refused: work around them, or ask the user to unlock one.",
        }
      : {}),
    ...(sequencesNote(project)
      ? { sequences: sequencesNote(project), sequencesNote: "Sequence items on Main play these. Change what's in one with edit_sequence." }
      : {}),
    ...(reviewNotesTurnBlock(project) ? { reviewNotes: reviewNotesTurnBlock(project) } : {}),
    // What solo, mutes and the master leave audible, when it needs saying (D83).
    ...(mixNote(project) ? { mixNote: mixNote(project) } : {}),
    // D105: what a subtitles file would hold, when there's anything.
    ...(subtitleNote(project) ? { subtitles: subtitleNote(project) } : {}),
    // D135: the library sounds' credits (CC BY ones need them in the video's description).
    ...(creditsText(project) ? { credits: creditsSummary(project) } : {}),
  };
}

/** project_read's detail "full": project.json with the reviewers' text moved behind its warning. */
export function fullProject(project: Project, revision: number) {
  const { reviewNotes: _, ...rest } = withoutLutTables(project);
  return { revision, project: rest, ...(reviewNotesBlock(project) ? { reviewNotes: reviewNotesBlock(project) } : {}) };
}

/**
 * project_read's answer, with the revision to pass back as baseRevision.
 * - By default an outline: canvas, media and track lines, the items as capped lines, the notes.
 * - `range` narrows to the items in those frames and `items` (ids) to those, without the project's
 *   canvas, media and notes; ids give every field, a range lines.
 * - detail "items" gives every field: of every item with the media and notes, or of a range's.
 */
export function projectSummary(
  project: Project,
  revision: number,
  range?: { start: number; end: number },
  opts: { readonly detail?: "summary" | "items"; readonly items?: ReadonlyArray<string> } = {},
) {
  const { starts, duration } = layout(project);
  const end = project.tracks.some((t) => t.items.length) ? duration : 0;
  const fps = project.canvas.fps;
  const seconds = Number((end / fps).toFixed(2));
  const only = opts.items?.length ? new Set(opts.items) : undefined;
  const everyField = !!only || opts.detail === "items";
  const inRange = (it: Item) => {
    const start = starts.get(it.id) ?? 0;
    return !range || (start < range.end && start + it.duration > range.start);
  };
  const picked = (it: Item) => (only ? only.has(it.id) : inRange(it));
  const full = (it: Item) =>
    it.type === "captions" ? captionsSummary(project, it, starts.get(it.id) ?? 0, range) : { ...it, start: starts.get(it.id), ...mediaNameOf(project, it) };

  if (only || range) {
    const missing = [...(only ?? [])].filter((id) => !project.tracks.some((t) => t.items.some((i) => i.id === id)));
    const tracks = project.tracks.flatMap((t) => {
      const items = t.items.filter(picked);
      if (!items.length) return [];
      return [{ ...trackHead(t), ...(everyField ? { items: items.map(full) } : outlineItems(items, starts)) }];
    });
    return {
      revision,
      duration: end,
      seconds,
      tracks,
      itemsNote: only
        ? `Only the items asked for${missing.length ? `; not found: ${missing.join(", ")}` : ""}.`
        : everyField
          ? "Only the items in the range."
          : OUTLINE_NOTE,
    };
  }

  const tracks = project.tracks.map((t) => {
    const head = { ...trackHead(t), ...(t.mixer ? { mixer: t.mixer } : {}) };
    return everyField ? { ...head, items: t.items.map(full) } : { ...head, ...outlineItems(t.items, starts) };
  });
  const media = everyField
    ? project.media.map((m) => ({
        id: m.id,
        kind: m.kind,
        name: m.name,
        ...(m.probe ? { probe: m.probe } : {}),
        ...(hdrLabel(m.probe?.colour) ? { hdr: hdrLabel(m.probe?.colour) } : {}),
        ...(m.probe?.frames ? { seconds: Number((m.probe.frames / fps).toFixed(2)) } : {}),
      }))
    : project.media.map((m) => mediaLine(m, fps));
  return {
    revision,
    name: project.name,
    canvas: project.canvas,
    duration: end,
    seconds,
    media,
    tracks,
    ...(everyField ? {} : { itemsNote: OUTLINE_NOTE }),
    ...projectNotes(project),
  };
}

/** project_read's credits (D135): who to credit (CC BY) and the CC0 sounds, plus the text to paste. */
function creditsSummary(project: Project) {
  const c = creditsOf(project);
  const line = (x: (typeof c.attribution)[number]) => ({
    title: x.title,
    creator: x.creator,
    license: x.license === "by" ? `CC BY ${x.licenseVersion}` : "CC0",
    url: x.landingUrl,
  });
  return { needAttribution: c.attribution.map(line), publicDomain: c.publicDomain.map(line), text: creditsText(project) };
}

/** G4: the display name of an item's media (renamed in the Media panel), next to its id. */
const mediaNameOf = (project: Project, item: Item) => {
  const name = item.media ? project.media.find((m) => m.id === item.media)?.name : undefined;
  return name ? { mediaName: name } : {};
};

/** At most this many caption cards in project_read and captions_make's answer (a range narrows them). */
export const MAX_CAPTION_CARDS = 40;

/**
 * A captions item (D82) as project_read shows it: the word snapshot as a count (it can be thousands
 * of words; transcript_read has them), and its cards in frames of the edit with their word ids.
 */
export function captionsSummary(project: Project, item: Item, start: number, range?: { start: number; end: number }) {
  const { words, ...rest } = item;
  const all = captionCardList(project, item).filter((c) => !range || (c.from < range.end && c.to > range.start));
  return {
    ...rest,
    start,
    words: words?.length ?? 0,
    cards: all.slice(0, MAX_CAPTION_CARDS),
    ...(all.length > MAX_CAPTION_CARDS ? { moreCards: `${all.length - MAX_CAPTION_CARDS} more cards: pass range to see them.` } : {}),
  };
}

const EDIT_CAPTIONS_KEYS = new Set(["op", "item", "words", "breaks", "mode", "lines", "hideFillers", "cover"]);

/**
 * timeline_edit's ops with each edit_captions (D82) turned into the update_item core
 * planCaptionEdit makes (corrections and card starts merged into the item's), planned against the
 * project as the ops before it leave it. Other ops pass through.
 */
export function expandCaptionEdits(project: Project, ops: ReadonlyArray<unknown>): { ops: Array<unknown> } | { problem: string } {
  if (!ops.some((op) => (op as { op?: unknown })?.op === "edit_captions")) return { ops: [...ops] };
  const out: Array<unknown> = [];
  const word = (value: unknown) =>
    Number.isInteger(value) && (value as number) >= 0
      ? (value as number)
      : typeof value === "string" && /^w?\d+$/.test(value)
        ? Number(value.replace(/^w/, ""))
        : undefined;
  for (const [i, raw] of ops.entries()) {
    const op = raw as Record<string, unknown>;
    if (op?.op !== "edit_captions") {
      out.push(raw);
      continue;
    }
    const where = `ops[${i}] (edit_captions)`;
    const extra = Object.keys(op).filter((k) => !EDIT_CAPTIONS_KEYS.has(k));
    if (extra.length) return { problem: `${where}: unknown field ${extra.join(", ")}.` };
    if (typeof op.item !== "string") return { problem: `${where}: item must be the captions item's id.` };
    const words: Array<{ index: number; text: string | null }> = [];
    if (op.words !== undefined) {
      if (!Array.isArray(op.words) || !op.words.length) return { problem: `${where}: words must be a list like [{"word":"w12","text":"Argent"}].` };
      for (const w of op.words as ReadonlyArray<{ word?: unknown; text?: unknown }>) {
        const index = word(w?.word);
        if (index === undefined || !(typeof w.text === "string" || w.text === null))
          return {
            problem: `${where}: each words entry needs word ("w12") and text (a string, "" to hide it, null for the transcript's); got ${JSON.stringify(w)}.`,
          };
        words.push({ index, text: w.text as string | null });
      }
    }
    const breaks: Array<{ index: number; on: boolean }> = [];
    if (op.breaks !== undefined) {
      if (!Array.isArray(op.breaks) || !op.breaks.length) return { problem: `${where}: breaks must be a list like [{"word":"w20"}].` };
      for (const b of op.breaks as ReadonlyArray<{ word?: unknown; on?: unknown }>) {
        const index = word(b?.word);
        if (index === undefined || (b.on !== undefined && typeof b.on !== "boolean"))
          return { problem: `${where}: each breaks entry needs word ("w20") and optionally on (true or false); got ${JSON.stringify(b)}.` };
        breaks.push({ index, on: b.on !== false });
      }
    }
    if (op.lines !== undefined && (typeof op.lines !== "object" || op.lines === null || Array.isArray(op.lines)))
      return { problem: `${where}: lines must be an object (maxChars, maxLines, maxSeconds, maxWords, pause).` };
    if (op.hideFillers !== undefined && typeof op.hideFillers !== "boolean") return { problem: `${where}: hideFillers must be true or false.` };
    let now: Project = project;
    try {
      if (out.length) now = applyEdit(createSession(project), { actor: "agent", ops: out as ReadonlyArray<Op> }).project;
    } catch {}
    const plan = planCaptionEdit(now, op.item, {
      ...(words.length ? { words } : {}),
      ...(breaks.length ? { breaks } : {}),
      ...(op.mode !== undefined ? { mode: op.mode as "line" } : {}),
      ...(op.lines !== undefined ? { lines: op.lines as Record<string, number> } : {}),
      ...(op.hideFillers !== undefined ? { hideFillers: op.hideFillers as boolean } : {}),
      ...(op.cover === true ? { cover: true } : {}),
    });
    if ("problem" in plan) return { problem: `${where}: ${plan.problem}` };
    out.push(...plan.ops);
  }
  return { ops: out };
}

/** The project as project_read's full detail shows it: a LUT's table is about 290 KB of base64 the agent can't use. */
export const withoutLutTables = (project: Project) =>
  project.luts ? { ...project, luts: project.luts.map(({ id, name, size }) => ({ id, name, size })) } : project;
