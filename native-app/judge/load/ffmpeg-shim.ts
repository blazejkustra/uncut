import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

/** An ffmpeg that edits the filter graph it is given with these sed commands, then runs the real one. */
const editingFfmpeg = (ffmpeg: string, edits: ReadonlyArray<string>) => `#!/bin/sh
previous=
for argument; do
  if [ "$previous" = "-/filter_complex" ]; then
    sed -i '' ${edits.map((edit) => `-e '${edit}'`).join(" ")} "$argument"
  fi
  previous=$argument
done
exec "${ffmpeg}" "$@"
`;

/** Runs `start` with that ffmpeg first on the PATH, for a server that looks its tools up as it starts. */
export async function withEditingFfmpeg<T>(folder: string, edits: ReadonlyArray<string>, start: () => Promise<T>): Promise<T> {
  const ffmpeg = execFileSync("which", ["ffmpeg"], { encoding: "utf8" }).trim();
  const tools = join(folder, "tools");
  mkdirSync(tools);
  writeFileSync(join(tools, "ffmpeg"), editingFfmpeg(ffmpeg, edits));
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
