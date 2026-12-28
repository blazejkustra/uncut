import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import type { Modules } from "../../../../packages/core/src/timeline/types.ts";
import { loadPlanners, type Planners } from "./planners.ts";
import { loadSpoken, type Spoken } from "./spoken.ts";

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
  readonly captionRules: typeof import("../../../../packages/core/src/text/captions/settings.ts");
  readonly audio: typeof import("../../../../packages/core/src/audio/audio.ts");
  readonly ducking: typeof import("../../../../packages/core/src/audio/ducking.ts");
  readonly effects: typeof import("../../../../packages/core/src/audio/effects.ts");
  readonly checks: typeof import("../../../../packages/core/src/checks/checks.ts");
  readonly soundRoles: typeof import("../../../../packages/core/src/checks/soundRoles.ts");
  readonly layoutChecks: typeof import("../../../../packages/core/src/checks/layout.ts");
  readonly looks: typeof import("../../../../packages/core/src/text/looks.ts");
  readonly fonts: typeof import("../../../../packages/core/src/visual/fonts.ts");
  readonly contributions: typeof import("../../../../packages/core/src/plugins/contributions.ts");
  readonly library: typeof import("../../../../packages/core/src/audio/library.ts");
  readonly keymap: typeof import("../../../../apps/web/src/editor/keymap.ts");
  readonly interchange: Interchange;
  readonly pluginAnswers: Pick<typeof import("../../../../apps/server/src/plugins/contributions.ts"), "parseFindings">;
  readonly patches: typeof import("../../../../apps/server/src/project/jsonPatch.ts");
  readonly planners: Planners;
  readonly spoken: Spoken;
}

type Interchange = typeof import("../../../../packages/core/src/timeline/interchange/edl.ts") &
  typeof import("../../../../packages/core/src/timeline/interchange/fcpxml.ts") &
  typeof import("../../../../packages/core/src/timeline/interchange/readFcpxml.ts");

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
    captionRules: await source("text/captions/settings.ts"),
    audio: await source("audio/audio.ts"),
    ducking: await source("audio/ducking.ts"),
    effects: await source("audio/effects.ts"),
    checks: await source("checks/checks.ts"),
    soundRoles: await source("checks/soundRoles.ts"),
    layoutChecks: await source("checks/layout.ts"),
    looks: await source("text/looks.ts"),
    fonts: await source("visual/fonts.ts"),
    contributions: await source("plugins/contributions.ts"),
    library: await source("audio/library.ts"),
    keymap: await load("apps/web/src/editor/keymap.ts"),
    interchange: {
      ...(await source("timeline/interchange/edl.ts")),
      ...(await source("timeline/interchange/fcpxml.ts")),
      ...(await source("timeline/interchange/readFcpxml.ts")),
    },
    pluginAnswers: await load("apps/server/src/plugins/contributions.ts"),
    patches: await load("apps/server/src/project/jsonPatch.ts"),
    planners: await loadPlanners(root),
    spoken: await loadSpoken(root),
  };
}

export const asJson = <T>(value: T): T => (value === undefined ? value : (JSON.parse(JSON.stringify(value)) as T));
