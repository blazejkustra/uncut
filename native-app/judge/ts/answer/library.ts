import type { Core, Project } from "../lib/core.ts";
import { wellFormed } from "./checks.ts";

type Json = Record<string, any>;
type Answerer = (core: Core, input: Json, project: Project) => unknown;

function search({ library }: Core, { queries, kind, sounds }: Json) {
  const numbered = sounds.map((sound: Json, at: number) => ({ ...sound, at }));
  return queries.map((query: string) => {
    const asked = library.expandQuery(query);
    return {
      online: asked.online,
      alias: asked.alias?.id ?? null,
      note: asked.note ?? null,
      order: library.rankSounds(numbered as Array<{ title: string; at: number }>, query, kind).map(({ at }) => at),
      scores: sounds.map((sound: any) => library.scoreSound(sound, asked, kind)),
    };
  });
}

function files({ library }: Core, { queries, files: listed }: Json) {
  const sounds = listed.map((file: Json, at: number) => ({ id: String(at), folder: "f", name: file.name, rel: file.path, ext: file.extension, bytes: 1 }));
  const folders = [{ id: "f", path: "/Sounds", name: "Sounds", sounds }];
  return queries.map((query: string) => library.filterFolderSounds(folders, query).map(({ id }) => Number(id)));
}

function credits({ library }: Core, project: Project) {
  const { attribution, publicDomain, openverse } = library.creditsOf(project);
  return { attribution, publicDomain, openverse, text: library.creditsText(project) };
}

function words({ library }: Core, { seconds, limits }: Json) {
  const now = Date.parse("2026-10-14T10:00:00Z");
  const sentence = ({ source, scope, left }: Json) => library.limitSentence(source, { scope, until: new Date(now + left).toISOString() }, now);
  return { lengths: seconds.map(library.lengthLabel), limits: limits.map(sentence) };
}

const ANSWERERS: Readonly<Record<string, Answerer>> = {
  "library.search": (core, input) => search(core, input),
  "library.bundled": (core, { queries, category }) =>
    queries.map((query: string) => core.library.filterSfx({ query, ...(category ? { category } : {}) }).map(({ id }) => id)),
  "library.files": (core, input) => files(core, input),
  "library.credits": (core, _input, project) => credits(core, project),
  "library.words": (core, input) => words(core, input),
};

export const LIBRARY_ANSWERERS = Object.fromEntries(
  Object.entries(ANSWERERS).map(([fn, answerer]): [string, Answerer] => [fn, (...asked) => wellFormed(answerer(...asked))]),
);
