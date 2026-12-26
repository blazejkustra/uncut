import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const JUDGE = resolve(import.meta.dirname, "..");
const REGIONS = { width: 48, height: 27 };
const FFMPEG = ["-v", "error", "-nostdin", "-y", "-filter_threads", "2", "-filter_complex_threads", "2"];
const DECODE = ["-threads", "2"];
const MOST_OUTPUT = 2 ** 30;

export interface PictureLikeness {
  readonly frames: number;
  readonly leastSimilarity: number;
  readonly meanSimilarity: number;
  /** The most the mean colour of one of 48 by 27 regions differs, of 255. */
  readonly colour: number;
}

/** Both files frame by frame: the first of one with the first of the other, whatever their times. */
export function picturesOf(expected: string, own: string, folder: string): PictureLikeness {
  const similarities = similarityOfEach(expected, own, join(folder, "ssim.txt"));
  return {
    frames: similarities.length,
    leastSimilarity: Math.min(...similarities),
    meanSimilarity: similarities.reduce((sum, value) => sum + value, 0) / similarities.length,
    colour: largestDifference(regionsOf(expected), regionsOf(own)),
  };
}

function similarityOfEach(expected: string, own: string, report: string) {
  const byNumber = "settb=1/30,setpts=N,format=gray";
  const graph = `[0:v]${byNumber}[a];[1:v]${byNumber}[b];[a][b]ssim=stats_file=${report}`;
  execFileSync("ffmpeg", [...FFMPEG, ...DECODE, "-i", expected, ...DECODE, "-i", own, "-lavfi", graph, "-an", "-fps_mode", "passthrough", "-enc_time_base", "1/30", "-f", "null", "-"]);
  const lines = readFileSync(report, "utf8").trim().split("\n");
  return lines.map((line) => Number(/Y:([\d.]+)/.exec(line)?.[1]));
}

/** Of the picture as a screen shows it: colours beyond RGB are cut off before the mean is taken. */
function regionsOf(file: string) {
  const { width, height } = REGIONS;
  const shown = "scale=in_color_matrix=bt709:flags=accurate_rnd+full_chroma_int,format=rgb24";
  const graph = `${shown},scale=${width}:${height}:flags=area+accurate_rnd`;
  const args = [...FFMPEG, ...DECODE, "-i", file, "-vf", graph, "-fps_mode", "passthrough", "-f", "rawvideo", "-"];
  return execFileSync("ffmpeg", args, { maxBuffer: MOST_OUTPUT });
}

function largestDifference(expected: Buffer, own: Buffer) {
  let largest = expected.length === own.length ? 0 : 255;
  for (let at = 0; at < Math.min(expected.length, own.length); at++) {
    largest = Math.max(largest, Math.abs(expected[at]! - own[at]!));
  }
  return largest;
}

/** What judge-sounds says about the sound of the two, by the rule for mixes. */
export function soundsOf(expected: string, own: string, folder: string) {
  const [there, here] = [expected, own].map((file, index) => {
    const raw = join(folder, `sound-${index}.f32`);
    execFileSync("ffmpeg", [...FFMPEG, "-i", file, "-vn", "-ac", "2", "-ar", "48000", "-f", "f32le", raw]);
    return raw;
  });
  const said = execFileSync(judgeSounds(), ["--judge", JUDGE, "--pair", there!, here!], { encoding: "utf8" });
  return JSON.parse(said) as { levelDb: number; offset: number; longer: number; faults: ReadonlyArray<string> };
}

const judgeSounds = () => join(process.env.CARGO_TARGET_DIR ?? resolve(JUDGE, "../target"), "release/judge-sounds");
