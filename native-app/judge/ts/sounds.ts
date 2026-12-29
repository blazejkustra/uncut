import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";

import { analyzeLoudness } from "../../../apps/server/src/analysis/analysis.ts";
import { audioGraph, type AudioOptions } from "../../../apps/server/src/export/plan/audio.ts";
import { type loudnessCommand, planLoudness } from "../../../apps/server/src/export/plan/loudness.ts";
import { planExport } from "../../../apps/server/src/export/plan/planExport.ts";
import type { ExportPlan } from "../../../apps/server/src/export/plan/types.ts";
import { decodeEnvelope } from "../../../packages/core/src/text/transcript.ts";
import { duckMediaIds } from "../../../packages/core/src/audio/ducking.ts";
import { denoiseMediaIds } from "../../../packages/core/src/audio/effects.ts";
import { flattenSequences } from "../../../packages/core/src/timeline/nesting.ts";
import { runsOf } from "./lib/runs.ts";
import type { Media, Project, SpeechEnvelope } from "./lib/core.ts";
import { SOUND_CASES } from "./sound/cases.ts";
import type { SoundCase } from "./sound/parts.ts";
import { ffmpeg, makeBackwards, makeMedia, recipesAsJson } from "./sound/media.ts";

const USAGE = `node sounds.ts [--out <judge/sounds>] [--only <text>]
Mixes the cases of ts/sound/cases.ts with the filters the TypeScript app gives ffmpeg for an export.
Writes <out>/media.json, <out>/cases.jsonl and <out>/<case>.flac.
node sounds.ts --compare <native-reference/mixes>
Says how far these mixes are from the files the app itself exported.`;

const { values } = parseArgs({
  options: {
    out: { type: "string", default: resolve(import.meta.dirname, "../sounds") },
    only: { type: "string", default: "" },
    compare: { type: "string" },
    help: { type: "boolean", default: false },
  },
});
if (values.help) {
  console.log(USAGE);
  process.exit(0);
}

const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-sounds-")));
const media = join(folder, "media");
type Envelopes = ReadonlyMap<string, SpeechEnvelope | null>;

async function envelopesOf(project: Project): Promise<Envelopes> {
  const measured = new Map<string, SpeechEnvelope | null>();
  for (const id of new Set([...duckMediaIds(project), ...denoiseMediaIds(project)])) {
    const { path } = project.media.find((one) => one.id === id)!;
    const result = await analyzeLoudness("ffmpeg", join(media, path), { signal: AbortSignal.timeout(60_000) });
    measured.set(id, decodeEnvelope(result.envelope) ?? null);
  }
  return measured;
}

function planOf(project: Project, envelopes: Envelopes): ExportPlan {
  const reversedFile = (one: Media, range: { from: number; to: number }) => makeBackwards(join(media, one.path), range, project.canvas.fps);
  const plan = planExport(flattenSequences(project), { mediaPath: (one) => join(media, one.path), width: 1920, height: 1080, envelopes, reversedFile });
  if ("problem" in plan) throw new Error(plan.problem);
  return plan;
}

async function loudnessOf(plan: ExportPlan, { targetLufs }: SoundCase): Promise<AudioOptions> {
  if (targetLufs === undefined) return {};
  const measure = async (pass: ReturnType<typeof loudnessCommand>) => {
    const run = spawnSync("ffmpeg", ["-hide_banner", "-nostats", ...pass.inputs, "-filter_complex", pass.graph, ...pass.outputArgs], { encoding: "utf8" });
    if (run.status !== 0) throw new Error(run.stderr);
    return run.stderr;
  };
  const { loudness, loudnorm } = await planLoudness(plan, targetLufs, measure);
  return { gainDb: loudness?.gainDb, loudnorm };
}

function exportMix(plan: ExportPlan, options: AudioOptions, out: string) {
  const { inputs, filters } = audioGraph(plan, 0, options);
  ffmpeg([...inputs, "-filter_complex", filters.join(";\n"), "-map", "[aout]", "-c:a", "flac", "-sample_fmt", "s16", "-compression_level", "12", "-bitexact", out]);
}

function samplesOf(path: string): Int16Array {
  const bytes = execFileSync("ffmpeg", ["-v", "error", "-i", path, "-f", "s16le", "-c:a", "pcm_s16le", "pipe:1"], { maxBuffer: 1 << 28 });
  return new Int16Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 2);
}

function largestDifference(a: Int16Array, b: Int16Array): number {
  let largest = 0;
  for (let i = 0; i < Math.max(a.length, b.length); i++) largest = Math.max(largest, Math.abs((a[i] ?? 0) - (b[i] ?? 0)));
  return largest;
}

async function mixCase(entry: SoundCase, out: string) {
  const envelopes = await envelopesOf(entry.project);
  const plan = planOf(entry.project, envelopes);
  const loudness = await loudnessOf(plan, entry);
  exportMix(plan, loudness, out);
  return {
    name: entry.name,
    feature: entry.feature,
    project: entry.project,
    ...(entry.isStretched ? { isStretched: true } : {}),
    ...(envelopes.size ? { envelopes: Object.fromEntries([...envelopes].map(([id, one]) => [id, one && { rate: one.rate, runs: runsOf(Array.from(one.db)) }])) } : {}),
    ...(entry.targetLufs === undefined ? {} : { targetLufs: entry.targetLufs }),
    ...(loudness.gainDb === undefined ? {} : { loudnessGainDb: loudness.gainDb }),
  };
}

try {
  makeMedia(media);
  const chosen = SOUND_CASES.filter(({ name }) => name.includes(values.only));
  if (values.compare) {
    for (const name of readFileSync(join(values.compare, "index.json"), "utf8").matchAll(/"name": "([^"]+)"/g)) {
      const entry = chosen.find((one) => one.name === name[1]);
      if (!entry) continue;
      const mine = join(folder, `${entry.name}.flac`);
      await mixCase(entry, mine);
      console.log(entry.name, `largest difference ${largestDifference(samplesOf(mine), samplesOf(join(values.compare, `${entry.name}.wav`)))} of 32768`);
    }
  } else {
    mkdirSync(values.out, { recursive: true });
    const lines = [];
    for (const entry of chosen) {
      lines.push(JSON.stringify(await mixCase(entry, join(values.out, `${entry.name}.flac`))));
      console.log(entry.name);
    }
    writeFileSync(join(values.out, "media.json"), `${JSON.stringify(recipesAsJson(), null, 1)}\n`);
    writeFileSync(join(values.out, "cases.jsonl"), `${lines.join("\n")}\n`);
  }
} finally {
  rmSync(folder, { recursive: true, force: true });
}
