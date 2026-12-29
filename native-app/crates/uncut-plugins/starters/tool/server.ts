import { readFile } from "node:fs/promises";
import { join } from "node:path";

import { serve, text, ToolError, type Json, type ToolContext, type ToolResult } from "@uncut/plugin-sdk";

interface Item {
  readonly id: string;
  readonly text?: string;
}

const wordsOf = (line: string) => line.replace(/\[\[|\]\]|\*\*/g, " ").split(/\s+/).filter(Boolean).length;

// What a tool returns is for the agent. Throw a ToolError to answer with an error it can read.
async function wordCount(_args: Json, { projectDir }: ToolContext): Promise<ToolResult> {
  if (!projectDir) throw new ToolError("No project is open.");
  const project = JSON.parse(await readFile(join(projectDir, "project.json"), "utf8")) as {
    tracks?: Array<{ items?: Array<Item> }>;
  };
  const items = (project.tracks ?? []).flatMap((track) => track.items ?? []);
  const texts = items.flatMap(({ id, text }) => (text === undefined ? [] : [{ id, words: wordsOf(text) }]));
  const result = { words: texts.reduce((sum, it) => sum + it.words, 0), texts };
  return text(JSON.stringify(result), result);
}

// Every tool here is named in the manifest's agentTools. Print only to stderr: stdout is Uncut's.
serve({
  manifest: new URL("./uncut.module.json", import.meta.url),
  tools: { %tool%_word_count: wordCount },
});
