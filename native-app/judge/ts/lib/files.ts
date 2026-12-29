import { createReadStream, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import type { Line } from "./cases.ts";

export function caseFiles(paths: ReadonlyArray<string>): Array<string> {
  return paths.flatMap((path) =>
    statSync(path).isDirectory()
      ? caseFiles(
          readdirSync(path)
            .filter((name) => !name.startsWith("."))
            .sort()
            .map((name) => join(path, name)),
        )
      : path.endsWith(".jsonl")
        ? [path]
        : [],
  );
}

/** node:readline would also end a line at U+2028, which JSON writes as it is. */
async function* linesOf(input: NodeJS.ReadableStream): AsyncGenerator<Line> {
  input.setEncoding("utf8");
  let rest = "";
  for await (const chunk of input) {
    const lines = (rest + chunk).split("\n");
    rest = lines.pop()!;
    for (const line of lines) if (line) yield JSON.parse(line) as Line;
  }
  if (rest) yield JSON.parse(rest) as Line;
}

export async function* readLines(paths: ReadonlyArray<string>): AsyncGenerator<Line> {
  if (!paths.length) yield* linesOf(process.stdin);
  for (const file of caseFiles(paths)) yield* linesOf(createReadStream(file, "utf8"));
}
