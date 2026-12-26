import type { Core, Project, Track } from "../lib/core.ts";
import { decodeEnvelopes, type Envelopes } from "./frames.ts";

const RATE = 48_000;

export function stagesOf(core: Core, project: Project, envelopes?: Envelopes) {
  const flat = core.nesting.flattenSequences(project);
  const measured = envelopes && decodeEnvelopes(envelopes);
  return {
    media: core.effects.denoiseMediaIds(flat),
    ceilingDb: core.effects.masterLimiter(flat)?.ceilingDb ?? null,
    tracks: flat.tracks.map((track: Track) => ({ track: track.id, stages: core.effects.trackStages(track, flat, measured) })),
  };
}

/** What each track's filters do to tones, and each of its compressors to steady levels. */
export function responsesOf(core: Core, project: Project, hz: ReadonlyArray<number>, levels: ReadonlyArray<number>) {
  return core.nesting.flattenSequences(project).tracks.map((track: Track) => {
    const stages = core.effects.trackStages(track);
    return {
      track: track.id,
      filters: hz.map((one) => core.effects.stagesResponseDb(stages, RATE, one)),
      compressors: stages.flatMap((stage) => (stage.kind === "compressor" ? [levels.map((level) => core.effects.compressorCurveDb(stage, level))] : [])),
    };
  });
}
