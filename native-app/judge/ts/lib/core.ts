import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import type { Modules } from "../../../../packages/core/src/timeline/types.ts";

export type * from "../../../../packages/core/src/timeline/types.ts";
export type { SpeechEnvelope } from "../../../../packages/core/src/text/transcript.ts";
export type { DuckCurve } from "../../../../packages/core/src/audio/ducking.ts";
export type { Visual } from "../../../../packages/core/src/timeline/timeline.ts";
export type { Patch } from "../../../../apps/server/src/project/jsonPatch.ts";

export const REPOSITORY = resolve(import.meta.dirname, "../../../..");

export interface Core {
  readonly root: string;
  readonly modules: Modules;
  readonly ops: typeof import("../../../../packages/core/src/timeline/apply-ops.ts");
  readonly validation: typeof import("../../../../packages/core/src/timeline/validate.ts");
  readonly rules: typeof import("../../../../packages/core/src/timeline/rules.ts");
  readonly links: typeof import("../../../../packages/core/src/timeline/arrange/links.ts");
  readonly follow: typeof import("../../../../packages/core/src/timeline/arrange/linkFollow.ts");
  readonly nesting: typeof import("../../../../packages/core/src/timeline/nesting.ts");
  readonly timeline: typeof import("../../../../packages/core/src/timeline/timeline.ts");
  readonly captions: typeof import("../../../../packages/core/src/text/captions/cards.ts");
  readonly audio: typeof import("../../../../packages/core/src/audio/audio.ts");
  readonly ducking: typeof import("../../../../packages/core/src/audio/ducking.ts");
  readonly patches: typeof import("../../../../apps/server/src/project/jsonPatch.ts");
}

export async function loadCore(root: string = REPOSITORY): Promise<Core> {
  const load = (path: string) => import(pathToFileURL(join(root, path)).href);
  const source = (path: string) => load(`packages/core/src/${path}`);
  const validation = await source("timeline/validate.ts");
  return {
    root,
    modules: await validation.loadModules(join(root, "spec/modules/builtin")),
    ops: await source("timeline/apply-ops.ts"),
    validation,
    rules: await source("timeline/rules.ts"),
    links: await source("timeline/arrange/links.ts"),
    follow: await source("timeline/arrange/linkFollow.ts"),
    nesting: await source("timeline/nesting.ts"),
    timeline: await source("timeline/timeline.ts"),
    captions: await source("text/captions/cards.ts"),
    audio: await source("audio/audio.ts"),
    ducking: await source("audio/ducking.ts"),
    patches: await load("apps/server/src/project/jsonPatch.ts"),
  };
}

export const asJson = <T>(value: T): T => (value === undefined ? value : (JSON.parse(JSON.stringify(value)) as T));
