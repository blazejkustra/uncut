import { execFileSync } from "node:child_process";
import { existsSync, renameSync } from "node:fs";
import { join } from "node:path";

const BT709 = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];
const TO_BT709 = "scale=out_color_matrix=bt709:out_range=tv";

export const BACKGROUND_4K = { file: "footage-4k60.mp4", seconds: 24, fps: 60, width: 3840, height: 2160 };

export function ffmpeg(args: ReadonlyArray<string>) {
  execFileSync("ffmpeg", ["-v", "error", "-y", "-filter_threads", "2", ...args], { stdio: ["ignore", "inherit", "inherit"] });
}

export function makeOnce(path: string, make: (unfinished: string) => void) {
  if (existsSync(path)) return path;
  const unfinished = path.replace(/(\.\w+)$/, ".unfinished$1");
  make(unfinished);
  renameSync(unfinished, path);
  return path;
}

/** 4K60 10-bit HEVC with moving grain, so it costs about as much to decode as drone footage. */
export function makeFootage4k(folder: string) {
  const { file, seconds, fps, width, height } = BACKGROUND_4K;
  return makeOnce(join(folder, file), (out) =>
    ffmpeg([
      ...["-f", "lavfi", "-i", `testsrc2=size=${width / 2}x${height / 2}:rate=${fps}`],
      ...["-f", "lavfi", "-i", "sine=frequency=330:sample_rate=48000"],
      ...["-t", String(seconds), "-vf", `noise=alls=14:allf=t,scale=${width}:${height}:out_color_matrix=bt709:out_range=tv,format=p010le`, ...BT709],
      ...["-c:v", "hevc_videotoolbox", "-profile:v", "main10", "-b:v", "110M", "-g", "60", "-tag:v", "hvc1"],
      ...["-c:a", "aac", "-b:a", "128k", out],
    ]),
  );
}

export function makePlain720(folder: string, seconds: number) {
  return makeOnce(join(folder, "plain-720p30.mp4"), (out) =>
    ffmpeg([
      ...["-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"],
      ...["-t", String(seconds), "-vf", `${TO_BT709},format=yuv420p`, ...BT709],
      ...["-c:v", "libx264", "-preset", "veryfast", "-g", "60", "-threads", "2", "-c:a", "aac", "-b:a", "128k", out],
    ]),
  );
}
