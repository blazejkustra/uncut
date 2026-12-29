import type { Core, Item, Project } from "../lib/core.ts";
import { wellFormed } from "./checks.ts";
import { decodeEnvelopes } from "./frames.ts";
import { planned } from "./plans.ts";

type Json = Record<string, any>;
type Answerer = (core: Core, input: Json, project: Project) => unknown;

/** What is known of a media's speech, as the window and the agent hold it. */
function speechOf({ envelope, ...speech }: Json): any {
  const decoded = envelope && decodeEnvelopes({ media: envelope }).get("media");
  return { ...speech, ...(decoded ? { envelope: decoded } : {}) };
}

const speechByMedia = ({ transcribed }: Json) => new Map<string, any>(Object.entries<Json>(transcribed).map(([id, speech]) => [id, speechOf(speech)]));

const itemOf = (project: Project, id: string) => project.tracks.flatMap((t) => t.items).find((i) => i.id === id);

function cutText(core: Core, project: Project, input: Json) {
  const { silences, envelope, ...transcript } = speechOf(input.speech);
  const plan = core.spoken.transcript.planTextCut(project, input.media, transcript, { ...input.request, silences, envelope });
  if ("problem" in plan) return plan;
  const { project: after, ...rest } = plan;
  return { ...(planned(core, project, rest) as Json), project: core.patches.diff(project, after) };
}

function wordsOnTimeline(core: Core, project: Project, input: Json) {
  const { panel, transcript } = core.spoken;
  const scope = panel.scopeOf(project, input.source);
  const items = project.tracks.flatMap((t) => t.items);
  return {
    words: panel.wordsOfEdit(project, speechByMedia(input), scope),
    scope: scope ?? null,
    media: panel.mediaOnMain(project),
    sources: panel.sourceChoices(project),
    speakers: items.map((item) => transcript.speechItem(project, item)?.id ?? null),
  };
}

function cutWords(core: Core, project: Project, input: Json) {
  const { panel } = core.spoken;
  const speech = speechByMedia(input);
  const scope = panel.scopeOf(project, input.source);
  const picked = panel.wordsOfEdit(project, speech, scope).slice(input.from, input.to);
  return planned(core, project, panel.planCutWords(project, speech, picked, scope));
}

const removed =
  (plan: "planRemovePauses" | "planRemoveFillers"): Answerer =>
  (core, input, project) => {
    const { panel } = core.spoken;
    const scope = panel.scopeOf(project, input.source);
    const speech = speechByMedia(input);
    const made = plan === "planRemovePauses" ? panel.planRemovePauses(project, speech, input.min, scope) : panel.planRemoveFillers(project, speech, scope);
    return planned(core, project, made);
  };

function makeAll(core: Core, project: Project, input: Json) {
  const { panel } = core.spoken;
  const options = { mode: input.mode, look: input.look, captionStyle: input.captionStyle };
  return planned(core, project, panel.planCaptions(project, speechByMedia(input), options, panel.scopeOf(project, input.source)));
}

function cardsOf(core: Core, project: Project, { item: id }: Json) {
  const { captions } = core.spoken;
  const item = itemOf(project, id) as Item | undefined;
  if (!item) return null;
  return {
    list: captions.captionCardList(project, item),
    extent: captions.captionExtent(project, item) ?? null,
    coversMain: captions.captionsCoverMain(project, item),
  };
}

function makeCaptions(core: Core, project: Project, { speech, ...request }: Json) {
  const { silences, envelope, ...transcript } = speechOf(speech);
  return planned(core, project, core.spoken.captions.planMakeCaptions(project, { ...request, transcript, silences, envelope } as never));
}

function cuesOf(core: Core, project: Project) {
  const { subtitles } = core.spoken;
  const cues = subtitles.subtitleCues(project);
  const { fps } = project.canvas;
  return {
    cues,
    track: subtitles.flattenCues(cues),
    srt: subtitles.writeSrt(cues, fps),
    vtt: subtitles.writeVtt(cues, fps),
    subtitleTracks: project.tracks.map((track) => subtitles.isSubtitleTrack(track)),
  };
}

function readFile(core: Core, { bytes, name }: Json) {
  const { subtitles } = core.spoken;
  return subtitles.parseSubtitles(subtitles.decodeSubtitleBytes(Buffer.from(bytes, "base64")), name);
}

function importFiles(core: Core, project: Project, { files }: Json) {
  const taken = new Set<string>();
  return files.map(({ cues, name }: Json) => planned(core, project, core.spoken.subtitles.planImportSubtitles(project, cues, name, taken)));
}

const ANSWERERS: Readonly<Record<string, Answerer>> = {
  "transcript.heard": (core, { speech }) => core.spoken.transcript.speechEdges(speech.words, speechOf(speech)),
  "transcript.fillers": (core, { speech }) => core.spoken.transcript.fillersOf(speech.words, speech.language),
  "transcript.pauses": (core, { speech, min }) => {
    const { words, seconds, silences, segments, envelope } = speechOf(speech);
    return core.spoken.transcript.pausesOf(words, seconds, silences, min, segments, envelope);
  },
  "transcript.margins": (core, { fps }) => fps.map((f: number) => [core.spoken.transcript.handleFrames(f), core.spoken.transcript.tailFrames(f)]),
  "transcript.envelope": (core, { stored }) => {
    const envelope = core.spoken.transcript.decodeEnvelope(stored);
    return envelope ? { rate: envelope.rate, db: Array.from(envelope.db), stored: core.spoken.transcript.encodeEnvelope(envelope.db, envelope.rate) } : null;
  },
  "transcript.cut": (core, input, project) => cutText(core, project, input),
  "transcript.words": (core, input, project) => wordsOnTimeline(core, project, input),
  "transcript.cutWords": (core, input, project) => cutWords(core, project, input),
  "transcript.removePauses": removed("planRemovePauses"),
  "transcript.removeFillers": removed("planRemoveFillers"),
  "transcript.makeCaptions": (core, input, project) => makeAll(core, project, input),
  "captions.cards": (core, input, project) => cardsOf(core, project, input),
  "captions.make": (core, input, project) => makeCaptions(core, project, input),
  "captions.edit": (core, { item, edit }, project) => planned(core, project, core.spoken.captions.planCaptionEdit(project, item, edit)),
  "captions.style": (core, { item, style }, project) => planned(core, project, core.spoken.captions.planCaptionStyle(project, item, style)),
  "captions.highlight": (core, { item, patch }, project) => planned(core, project, core.spoken.captions.planCaptionHighlight(project, item, patch)),
  "captions.agent": (core, { ops }, project) => core.spoken.summary.expandCaptionEdits(project, ops),
  "captions.styles": (core, { canvas }) => {
    const { CAPTION_STYLES, captionStyleFields, captionStyleSample } = core.spoken.captions;
    return CAPTION_STYLES.map(({ id, name, mode }) => ({ id, name, mode, fields: captionStyleFields(id, canvas), sample: captionStyleSample(id, canvas) }));
  },
  "captions.cues": (core, _input, project) => cuesOf(core, project),
  "captions.readFile": (core, input) => readFile(core, input),
  "captions.importFiles": (core, input, project) => importFiles(core, project, input),
  "captions.fileNames": (core, { codes, names }) => ({
    tags: codes.map((code: string) => core.spoken.subtitles.subtitleLanguageTag(code)),
    formats: names.map((name: string) => core.spoken.subtitles.subtitleFormatOf(name) ?? null),
    offered: core.spoken.subtitles.SUBTITLE_LANGUAGES,
  }),
};

const inWholeCharacters =
  (answerer: Answerer): Answerer =>
  (...asked) =>
    wellFormed(answerer(...asked) ?? null);

export const SPOKEN_ANSWERERS = Object.fromEntries(Object.entries(ANSWERERS).map(([fn, answerer]) => [fn, inWholeCharacters(answerer)]));
