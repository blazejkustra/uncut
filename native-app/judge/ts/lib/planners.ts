import { existsSync } from "node:fs";
import { registerHooks } from "node:module";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const REPOSITORY = resolve(import.meta.dirname, "../../../..");
const ACTIONS = "/state/store/actions/timeline.ts";
const STORE = new URL("./planStore.ts", import.meta.url).href;
const REPLACED = new Set(["../core.ts", "../edits.ts", "../server.ts", "../agentUi.ts", "../../../timeline/graphicElements.ts", "../../../preview/components.ts"]);

/** The planners of the app: those of packages/core, the timeline's and the agent's. */
export interface Planners {
  readonly arrange: typeof import("../../../../packages/core/src/timeline/arrange.ts");
  readonly speed: typeof import("../../../../packages/core/src/timeline/speedRamp.ts");
  readonly media: typeof import("../../../../packages/core/src/timeline/mediaPlan.ts");
  readonly graphics: typeof import("../../../../packages/core/src/timeline/retimeGraphics.ts");
  readonly agentPlace: typeof import("../../../../packages/core/src/timeline/agentPlace.ts");
  readonly edit: typeof import("../../../../apps/web/src/timeline/edit.ts");
  readonly slipRoll: typeof import("../../../../apps/web/src/timeline/edit/slipRoll.ts");
  readonly clipboard: typeof import("../../../../apps/web/src/timeline/clipboard.ts");
  readonly multi: typeof import("../../../../apps/web/src/timeline/multi.ts");
  readonly replace: typeof import("../../../../apps/web/src/timeline/replace.ts");
  readonly clip: typeof import("../../../../apps/web/src/timeline/clip.ts");
  readonly filmstrip: typeof import("../../../../apps/web/src/timeline/filmstripTiles.ts");
  readonly slip: typeof import("../../../../apps/web/src/timeline/slip/slipView.ts");
  readonly spans: typeof import("../../../../apps/web/src/panels/exportSpans.ts");
  readonly project: typeof import("../../../../apps/web/src/state/project.ts");
  readonly sound: typeof import("../../../../apps/web/src/audio/sound.ts");
  readonly text: typeof import("../../../../apps/web/src/preview/text.ts");
  readonly components: typeof import("../../../../apps/web/src/preview/components.ts") & typeof import("../../../../packages/core/src/visual/components.ts");
  readonly stickers: typeof import("../../../../packages/core/src/visual/stickers.ts");
  readonly expand: typeof import("../../../../apps/server/src/agent/tools/expand.ts");
  readonly shapes: typeof import("../../../../apps/server/src/agent/tools/opShapes.ts");
  readonly store: typeof import("./planStore.ts");
  /** They answer with the plan they would send. */
  readonly actions: Readonly<Record<string, (...input: ReadonlyArray<any>) => any>>;
}

/** The window's actions plan in their bodies. With its store replaced they give the plan back. */
function replaceStore() {
  registerHooks({
    resolve(specifier, context, next) {
      const isAction = context.parentURL?.endsWith(ACTIONS) && REPLACED.has(specifier);
      return isAction ? { url: STORE, shortCircuit: true } : next(specifier, context);
    },
  });
}

/** A scratch copy of the core has no window: the planners then are the repository's own. */
export async function loadPlanners(root: string): Promise<Planners> {
  const from = existsSync(join(root, "apps/web/src/timeline")) ? root : REPOSITORY;
  const load = (path: string) => import(pathToFileURL(join(from, path)).href);
  const core = (path: string) => load(`packages/core/src/timeline/${path}`);
  const web = (path: string) => load(`apps/web/src/${path}`);
  const agent = (path: string) => load(`apps/server/src/agent/tools/${path}`);
  replaceStore();
  return {
    arrange: await core("arrange.ts"),
    speed: await core("speedRamp.ts"),
    media: await core("mediaPlan.ts"),
    graphics: await core("retimeGraphics.ts"),
    agentPlace: await core("agentPlace.ts"),
    edit: await web("timeline/edit.ts"),
    slipRoll: await web("timeline/edit/slipRoll.ts"),
    clipboard: await web("timeline/clipboard.ts"),
    multi: await web("timeline/multi.ts"),
    replace: await web("timeline/replace.ts"),
    clip: await web("timeline/clip.ts"),
    filmstrip: await web("timeline/filmstripTiles.ts"),
    slip: await web("timeline/slip/slipView.ts"),
    spans: await web("panels/exportSpans.ts"),
    project: await web("state/project.ts"),
    sound: await web("audio/sound.ts"),
    text: await web("preview/text.ts"),
    components: { ...(await load("packages/core/src/visual/components.ts")), ...(await web("preview/components.ts")) },
    stickers: await load("packages/core/src/visual/stickers.ts"),
    expand: await agent("expand.ts"),
    shapes: await agent("opShapes.ts"),
    store: await import("./planStore.ts"),
    actions: (await web("state/store/actions/timeline.ts")).timelineActions,
  };
}
