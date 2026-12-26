import { createReadStream, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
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

async function* linesOf(input: NodeJS.ReadableStream): AsyncGenerator<Line> {
  for await (const text of createInterface({ input, crlfDelay: Infinity })) if (text) yield JSON.parse(text) as Line;
}

export async function* readLines(paths: ReadonlyArray<string>): AsyncGenerator<Line> {
  if (!paths.length) yield* linesOf(process.stdin);
  for (const file of caseFiles(paths)) yield* linesOf(createReadStream(file, "utf8"));
}
