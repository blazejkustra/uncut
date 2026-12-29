import type { Core, Media, Project } from "../lib/core.ts";
import { wellFormed } from "./checks.ts";

type Json = Record<string, any>;
type Answerer = (core: Core, input: Json, project: Project) => unknown;

function write({ interchange, nesting }: Core, { format }: Json, project: Project) {
  const writer = format === "edl" ? interchange.writeEdl : interchange.writeFcpxml;
  return writer(nesting.flattenSequences(project), (media: Media) => media.path);
}

/** The ops as one text, because the file of a project keeps the order of their fields. */
function plan({ interchange }: Core, { text, media }: Json, project: Project) {
  const file = interchange.readFcpxml(text);
  if ("problem" in file) return file;
  const found = new Map((media as ReadonlyArray<Json>).map(({ path, id, kind }) => [path, { id, kind }]));
  const taken = new Set([...project.media, ...project.tracks].map(({ id }) => id));
  const planned = interchange.planImportTimeline(project, file, (path) => found.get(path) as never, taken);
  return "problem" in planned ? planned : { ...planned, ops: JSON.stringify(planned.ops) };
}

const ANSWERERS: Readonly<Record<string, Answerer>> = {
  "interchange.write": write,
  "interchange.read": ({ interchange }, { text }) => interchange.readFcpxml(text),
  "interchange.plan": plan,
};

export const INTERCHANGE_ANSWERERS = Object.fromEntries(
  Object.entries(ANSWERERS).map(([fn, answerer]): [string, Answerer] => [fn, (...asked) => wellFormed(answerer(...asked))]),
);
