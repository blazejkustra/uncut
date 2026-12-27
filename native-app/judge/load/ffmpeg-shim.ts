import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

import { startReferenceServer } from "./reference-server.ts";

/** An ffmpeg that edits the filter graph it is given with these sed commands, then runs the real one. */
const editingFfmpeg = (ffmpeg: string, edits: ReadonlyArray<string>, runner: string | undefined) => `#!/bin/sh
previous=
has_graph=
for argument; do
  if [ "$previous" = "-/filter_complex" ]; then
    sed -i '' ${edits.map((edit) => `-e '${edit}'`).join(" ")} "$argument"
    has_graph=1
  fi
  [ "$previous" = "-filter_complex" ] && has_graph=1
  previous=$argument
done
${runner ? `[ "$has_graph" ] && exec "${process.execPath}" "${runner}" "${ffmpeg}" "$@"` : ""}
exec "${ffmpeg}" "$@"
`;

/** Runs `start` with that ffmpeg first on the PATH, for a server that looks its tools up as it starts. A script may run it when it has a graph. */
export async function withEditingFfmpeg<T>(folder: string, edits: ReadonlyArray<string>, start: () => Promise<T>, runner?: string): Promise<T> {
  const ffmpeg = execFileSync("which", ["ffmpeg"], { encoding: "utf8" }).trim();
  const tools = join(folder, "tools");
  mkdirSync(tools);
  writeFileSync(join(tools, "ffmpeg"), editingFfmpeg(ffmpeg, edits, runner));
  chmodSync(join(tools, "ffmpeg"), 0o755);
  symlinkSync(join(dirname(ffmpeg), "ffprobe"), join(tools, "ffprobe"));
  const pathBefore = process.env.PATH;
  process.env.PATH = `${tools}:${pathBefore}`;
  try {
    return await start();
  } finally {
    process.env.PATH = pathBefore;
  }
}

/**
 * What names the place of the colour samples to ffmpeg in the TypeScript app's exports. The app's
 * scale filter reads every 4:2:0 picture as if they lay in the middle, also when the frames say
 * "left", as H.264 and HEVC do. Its tone mapping looks up no place at all, so the samples are spread
 * before it. The app stays as it is: it finds an ffmpeg that completes its graphs.
 */
const NAME_THE_PLACE = [
  "s/scale=/scale=in_chroma_loc=left:/g",
  "s/scale=[^,]*intent=perceptual/scale=in_chroma_loc=left,format=yuv444p10le,&/g",
];

/** The TypeScript server with that ffmpeg. */
export const startSitedServer = (folder: string) => withEditingFfmpeg(folder, NAME_THE_PLACE, () => startReferenceServer(folder));

/** The same with the short cuts of the export taken out, see `exact-ffmpeg.ts`. */
export const startExactServer = (folder: string) =>
  withEditingFfmpeg(folder, NAME_THE_PLACE, () => startReferenceServer(folder), join(import.meta.dirname, "exact-ffmpeg.ts"));
