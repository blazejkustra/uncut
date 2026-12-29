import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const REPOSITORY = resolve(import.meta.dirname, "../../../..");
const PANEL = "apps/web/src/panels/transcript.ts";

/** What the app does with words: transcripts, captions and subtitle files. */
export interface Spoken {
  readonly transcript: typeof import("../../../../packages/core/src/text/transcript.ts");
  readonly captions: typeof import("../../../../packages/core/src/text/captions.ts");
  readonly subtitles: typeof import("../../../../packages/core/src/text/subtitles.ts");
  readonly panel: typeof import("../../../../apps/web/src/panels/transcript.ts");
  readonly summary: typeof import("../../../../apps/server/src/agent/tools/summary.ts");
}

/** A scratch copy of the core has no window: the panel then is the repository's own. */
export async function loadSpoken(root: string): Promise<Spoken> {
  const from = existsSync(join(root, PANEL)) ? root : REPOSITORY;
  const load = (path: string) => import(pathToFileURL(join(from, path)).href);
  return {
    transcript: await load("packages/core/src/text/transcript.ts"),
    captions: await load("packages/core/src/text/captions.ts"),
    subtitles: await load("packages/core/src/text/subtitles.ts"),
    panel: await load(PANEL),
    summary: await load("apps/server/src/agent/tools/summary.ts"),
  };
}
