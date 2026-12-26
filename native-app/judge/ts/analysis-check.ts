import { execFileSync } from "node:child_process";
import { hash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { downbeatsOf } from "../../../apps/server/src/agent/agentPlan.ts";
import { analyzeBeats } from "../../../apps/server/src/analysis/beats.ts";
import { analyzeLoudness } from "../../../apps/server/src/analysis/loudness/loudness.ts";
import { analyzeTranscript, transcribeDirect } from "../../../apps/server/src/analysis/transcription.ts";
import { analyzeVideo } from "../../../apps/server/src/analysis/videoAnalysis.ts";
import { SAY_TOKENS, whisperJson, type Token } from "../../../test/helpers/whisper-json.ts";

const USAGE = `node analysis-check.ts --analyse <analyse> [--only <analyzer>] [<file> ...]
Analyses generated media and the given files with the TypeScript analyzers and the Rust ones, and
compares every number of the results. The speech model is a program that gives recorded answers.
Build the Rust side with: cargo build --release -p uncut-analysis --example analyse`;

const { values, positionals } = parseArgs({
  options: { analyse: { type: "string" }, only: { type: "string" } },
  allowPositionals: true,
});
if (!values.analyse) {
  console.error(USAGE);
  process.exit(2);
}
const analyse = resolve(values.analyse);
const ffmpeg = execFileSync("sh", ["-c", "command -v ffmpeg"], { encoding: "utf8" }).trim();
const folder = mkdtempSync(join(tmpdir(), "uncut-analysis-check-"));
process.on("exit", () => rmSync(folder, { recursive: true, force: true }));

/** How far a number may be from the original: seconds for beats and phrases, else what floats lose. */
const TOLERANCE: Record<string, number> = { bpm: 0.05, beats: 0.03, onsets: 0.03, phrases: 0.06 };
const USUAL_TOLERANCE = 1e-6;

const SPEECHLIKE = "sin(2*PI*180*t)*0.3*(0.6+0.4*sin(2*PI*4*t))";
const lavfi = (...sources: Array<string>) => sources.flatMap((source) => ["-f", "lavfi", "-i", source]);
const picture = ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"];
const joined = (count: number) => `${Array.from({ length: count }, (_, i) => `[${i}:v]format=yuv420p,setsar=1[v${i}]`).join(";")};${Array.from({ length: count }, (_, i) => `[v${i}]`).join("")}concat=n=${count}[v]`;

const GENERATED: Record<string, Array<string>> = {
  "sentences.wav": [...lavfi(`aevalsrc=${SPEECHLIKE}*between(mod(t\\,7)\\,0.8\\,5.9):s=48000:d=41`)],
  "short.wav": [...lavfi(`aevalsrc=${SPEECHLIKE}*between(t\\,1\\,4):s=44100:d=6`)],
  "clicks-128.wav": [...lavfi("aevalsrc=sin(2*PI*90*t)*exp(-18*mod(t\\,60/128))*0.8:s=44100:d=30")],
  "slow-song.m4a": [...lavfi("aevalsrc=sin(2*PI*220*t)*exp(-6*mod(t\\,60/83))*0.5+sin(2*PI*110*t)*0.1:s=48000:d=40"), "-c:a", "aac"],
  "drop.wav": [...lavfi("aevalsrc=sin(2*PI*60*t)*exp(-9*mod(t\\,0.5))*(0.15+0.75*gte(t\\,14.5))+sin(2*PI*3000*t)*exp(-60*mod(t\\,0.5))*0.2:s=44100:d=32")],
  "second-of-four.wav": [...lavfi("aevalsrc=sin(2*PI*80*t)*exp(-14*mod(t\\,0.6))*(0.25+0.6*between(mod(t+0.6\\,2.4)\\,0\\,0.599)):s=44100:d=30")],
  "noise.mp3": [...lavfi("anoisesrc=d=12:c=pink:a=0.2:seed=4"), "-c:a", "libmp3lame"],
  "quiet.wav": [...lavfi("anullsrc=r=48000:cl=stereo:d=5")],
  "cuts.mp4": [
    ...lavfi("testsrc2=s=640x360:r=30:d=3", "mandelbrot=s=640x360:r=30:end_pts=90", "smptebars=s=640x360:r=30:d=2", "cellauto=s=640x360:r=30:rule=110"),
    ...["-filter_complex", joined(4), "-map", "[v]", "-t", "11", ...picture],
  ],
  "shaky.mp4": [
    ...lavfi("mandelbrot=s=1280x720:r=30"),
    ...["-vf", "crop=960:540:160+40*sin(t*17):90+30*cos(t*23),gblur=sigma=2:enable='between(t,3,5)'", "-t", "8", ...picture],
  ],
  "frozen-tall.mp4": [
    ...lavfi("testsrc2=s=540x960:r=25:d=2"),
    ...["-vf", "tpad=stop_mode=clone:stop_duration=4", ...picture],
  ],
  "sound-and-picture.mp4": [
    ...lavfi("testsrc2=s=640x360:r=30:d=20", `aevalsrc=${SPEECHLIKE}*between(mod(t\\,5)\\,0.5\\,4.2):s=48000:d=20`),
    ...["-shortest", ...picture, "-c:a", "aac"],
  ],
};

function generate() {
  return Object.entries(GENERATED).map(([name, how]) => {
    const file = join(folder, name);
    execFileSync(ffmpeg, ["-v", "error", "-y", "-threads", "2", ...how, file]);
    return file;
  });
}

/** Gives one recorded answer after another, and keeps what it was asked and what it heard. */
function speechProgram(name: string) {
  const home = join(folder, name);
  mkdirSync(home);
  const repeated: ReadonlyArray<ReadonlyArray<Token>> = [
    [[" So", 100, 300, 0.9], [" Argent", 300, 900, 0.5], [" runs", 900, 1300, 0.9], [" za", 1300, 1500, 0.7], [Buffer.from([0xc5]), 1500, 1600, 0.7], [Buffer.from([0xbc]), 1600, 1700, 0.7], [".", 2100, 2100, 0.6]],
    [[" [", 2200, 2300, 0.4], ["BLANK", 2300, 2400, 0.4], ["_AUDIO", 2400, 2500, 0.4], ["]", 2500, 2600, 0.4]],
    [[" Again", 2700, 3000, 0.8], [" and", 3000, 3200, 0.8], [" again", 3200, 9999, 0.8]],
  ];
  const loops = Array.from({ length: 6 }, (_, i): ReadonlyArray<Token> => [[" Thank", i * 400, i * 400 + 100, 0.6], [" you", i * 400 + 100, i * 400 + 300, 0.6], [".", i * 400 + 300, i * 400 + 300, 0.6]]);
  const answers: Array<[ReadonlyArray<ReadonlyArray<Token>>, string]> = [[SAY_TOKENS, "en"], [repeated, "en"], [loops, "pl"], [[], "en"]];
  for (const [index, [segments, language]] of answers.entries()) writeFileSync(join(home, `${index}.json`), whisperJson(segments, language));
  const program = join(home, "whisper-cli");
  const script = `#!/bin/sh
here='${home}'
number=0
while [ $# -gt 0 ]; do
  case "$1" in
    -f) cp "$2" "$here/$number.wav"; echo "read_audio_data: reading audio data from '$2' ..." >&2;;
    -of) cp "$here/$((number % ${answers.length})).json" "$2.json"; number=$((number + 1));;
    -l) echo "language $2" >> "$here/heard";;
  esac
  shift
done
`;
  writeFileSync(program, script);
  chmodSync(program, 0o755);
  const samples = (file: string) => {
    const bytes = readFileSync(join(home, file));
    return hash("sha256", bytes.subarray(bytes.indexOf("data") + 8));
  };
  const languages = () => (existsSync(join(home, "heard")) ? readFileSync(join(home, "heard"), "utf8") : "");
  return { program, heard: () => [languages(), ...readdirSync(home).filter((file) => file.endsWith(".wav")).sort().map(samples)].join(" ") };
}

const signal = new AbortController().signal;
const NAMES = ["Argent", "Uncut"];

async function original(analyzer: string, file: string, whisper?: string) {
  if (analyzer === "loudness") return analyzeLoudness(ffmpeg, file, { signal });
  if (analyzer === "video") return analyzeVideo(ffmpeg, file, { signal });
  if (analyzer === "beats") return analyzeBeats(ffmpeg, file, { signal });
  if (analyzer === "bars") return downbeatsOf(await analyzeBeats(ffmpeg, file, { signal }));
  const model = { bin: whisper!, model: whisper!, modelId: "tiny.en" };
  return analyzeTranscript(ffmpeg, model, file, { signal, transcribe: transcribeDirect, names: NAMES });
}

function inRust(analyzer: string, file: string, whisper?: string) {
  const speech = whisper ? [whisper, whisper, "auto", ...NAMES] : [];
  return JSON.parse(execFileSync(analyse, [analyzer, file, ...speech], { encoding: "utf8", maxBuffer: 1 << 28 }));
}

/** The first difference past the tolerance. `worst` keeps the largest that is within it, by field. */
function difference(expected: unknown, actual: unknown, path: ReadonlyArray<string>, worst: Map<string, number>): string | undefined {
  const at = path.join(".") || "the result";
  if (typeof expected === "number" && typeof actual === "number") {
    const field = path[0] ?? "";
    const distance = Math.abs(expected - actual);
    if (distance > (worst.get(field) ?? 0)) worst.set(field, distance);
    return distance <= (TOLERANCE[field] ?? USUAL_TOLERANCE) ? undefined : `${at}: ${expected} became ${actual}`;
  }
  if (typeof expected !== "object" || typeof actual !== "object" || !expected || !actual)
    return expected === actual ? undefined : `${at}: ${JSON.stringify(expected)} became ${JSON.stringify(actual)}`;
  const [before, after] = [Object.entries(expected), Object.keys(actual)];
  if (before.map(([key]) => key).join() !== after.join()) return `${at}: ${before.length} fields became ${after.length} (${after.slice(0, 12)})`;
  for (const [key, value] of before) {
    const found = difference(value, (actual as Record<string, unknown>)[key], [...path, key], worst);
    if (found) return found;
  }
  return undefined;
}

let compared = 0;
let differing = 0;
for (const file of [...generate(), ...positionals.map((path) => resolve(path))])
  for (const analyzer of ["loudness", "video", "beats", "bars", "transcript"]) {
    if (values.only && values.only !== analyzer) continue;
    const speech = analyzer === "transcript" ? [speechProgram(`ts-${compared}`), speechProgram(`rust-${compared}`)] : [];
    const expected: unknown = JSON.parse(JSON.stringify(await original(analyzer, file, speech[0]?.program)));
    const actual: unknown = inRust(analyzer, file, speech[1]?.program);
    const worst = new Map<string, number>();
    const found = difference(expected, actual, [], worst) ?? difference(speech[0]?.heard(), speech[1]?.heard(), ["heard"], worst);
    compared++;
    if (found) differing++;
    const distances = [...worst].map(([field, distance]) => `${field} ${distance.toExponential(1)}`).join(", ");
    const size = JSON.stringify(actual).length;
    console.log(`${found ? "DIFFERS" : "same   "} ${analyzer.padEnd(10)} ${basename(file)} ${found ?? `${size} characters ${distances}`}`);
  }
console.log(`${compared - differing} of ${compared} results agree`);
process.exitCode = differing ? 1 : 0;
