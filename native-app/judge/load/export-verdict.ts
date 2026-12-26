import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import type { ExportCase } from "./export-cases.ts";
import { differingFacts, factsOf } from "./export-facts.ts";
import { picturesOf, soundsOf, type PictureLikeness } from "./export-likeness.ts";
import { isProRes } from "./export-runs.ts";

const TOLERANCES = readFileSync(resolve(import.meta.dirname, "../tolerances.toml"), "utf8");
/** What the noise of two encoders may differ in SSIM, when both are held against the same pictures. */
const SAME_QUALITY = 0.005;

function toleranceOf(kind: string, setting: string) {
  const table = TOLERANCES.split(`[pictures.${kind}]`)[1]!.split("\n[")[0]!;
  return Number(new RegExp(`^${setting} = (.+)$`, "m").exec(table)![1]);
}

export function pictureFaults(kind: ExportCase["pictures"], pictures: PictureLikeness) {
  const [similarity, colour] = [toleranceOf(kind, "similarity"), toleranceOf(kind, "colour")];
  return [
    ...(pictures.leastSimilarity < similarity ? [`similarity below ${similarity}`] : []),
    ...(pictures.colour > colour ? [`a region is off by more than ${colour}`] : []),
  ];
}

/** The video of one app: what it delivers, and the same pictures as ProRes when that is lossy. */
export interface Made {
  readonly file: string;
  readonly master?: string;
}

/**
 * Two encoders lose different details, so lossy files are only alike as far as the codec allows. Then
 * the pictures of both apps have to agree before the codec, and the codec may take no more from the
 * native app's than from the TypeScript app's: SAME_QUALITY of SSIM, and the tolerance in colour.
 */
function lossyFaults(entry: ExportCase, masters: PictureLikeness, there: PictureLikeness, here: PictureLikeness) {
  const colour = there.colour + toleranceOf(entry.pictures, "colour");
  return [
    ...pictureFaults(entry.pictures, masters).map((fault) => `before the codec, ${fault}`),
    ...(here.leastSimilarity < there.leastSimilarity - SAME_QUALITY ? ["the worst picture loses more"] : []),
    ...(here.meanSimilarity < there.meanSimilarity - SAME_QUALITY ? ["the pictures lose more"] : []),
    ...(here.colour > colour ? [`a region loses more than ${colour}`] : []),
  ];
}

function comparePictures(entry: ExportCase, reference: Made, own: Made, scratch: string) {
  const direct = picturesOf(reference.file, own.file, scratch);
  if (!reference.master || !own.master) return { direct, faults: pictureFaults(entry.pictures, direct) };
  const masters = picturesOf(reference.master, own.master, scratch);
  const there = picturesOf(reference.master, reference.file, scratch);
  const here = picturesOf(own.master, own.file, scratch);
  return { direct, masters, there, here, faults: lossyFaults(entry, masters, there, here) };
}

/** AAC comes in packets of 1024 samples, so only ProRes files have to hold as many samples. */
function soundFaults(entry: ExportCase, sounds: ReturnType<typeof soundsOf>) {
  const early = entry.early ?? 0;
  const isKnown = (fault: string) => fault.endsWith("longer") ? !isProRes(entry) : early > 0 && fault === `${early} samples late`;
  const gone = early > 0 && sounds.offset !== early ? [`the sound was ${early} samples late and is ${sounds.offset}`] : [];
  return [...sounds.faults.filter((fault) => !isKnown(fault)), ...gone];
}

export function verdictOn(entry: ExportCase, reference: Made, own: Made, warnings: ReadonlyArray<string>, scratch: string) {
  const facts = differingFacts(factsOf(reference.file), factsOf(own.file));
  const { faults: seen, ...pictures } = comparePictures(entry, reference, own, scratch);
  const sounds = soundsOf(reference.file, own.file, scratch);
  const faults = [...facts, ...seen, ...soundFaults(entry, sounds)];
  return { name: entry.name, waits: entry.waits, pictures, sounds, warnings, faults };
}

export type Verdict = ReturnType<typeof verdictOn>;

/** A case that waits for a lane fails when it agrees, so that nobody forgets to say so. */
export const isRight = ({ waits, faults }: Verdict) => !waits === !faults.length;

const likeness = (name: string, { leastSimilarity, meanSimilarity, colour }: PictureLikeness) =>
  `${name}: SSIM ${leastSimilarity.toFixed(4)} least, ${meanSimilarity.toFixed(4)} mean, colour ${colour}`;

export function shown(verdict: Verdict) {
  const { name, pictures, sounds, faults, warnings, waits } = verdict;
  const { direct, masters, there, here } = pictures;
  const word = !isRight(verdict) ? "FAIL" : waits ? "wait" : "ok  ";
  const lines = [
    `${word} ${name}: ${direct.frames} frames${waits ? `, waits for ${waits}` : ""}`,
    likeness("file against file", direct),
    ...(masters ? [likeness("before the codec", masters)] : []),
    ...(there ? [likeness("lost by the TypeScript app", there)] : []),
    ...(here ? [likeness("lost by the native app", here)] : []),
    `sound: ${sounds.levelDb.toFixed(3)} dB, ${sounds.offset} samples late, ${sounds.longer} longer`,
    ...faults.map((fault) => `fault: ${fault}`),
    ...warnings.map((warning) => `warning: ${warning}`),
  ];
  return lines.join("\n       ");
}
