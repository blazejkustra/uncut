import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

import { REFERENCE, TYPESCRIPT_APP } from "./paths.ts";

type ServerHelper = typeof import("../../../test/helpers/server.ts");

process.chdir(REFERENCE);
const helper = (await import(pathToFileURL(join(REFERENCE, "test/helpers/server.ts")).href)) as ServerHelper;
export const { connect, openSocket } = helper;

/** The TypeScript server on its own, drawing text and graphics with the packaged app. */
export function startReferenceServer(folder: string, name = "data", env: NodeJS.ProcessEnv = {}) {
  const dataDir = join(folder, name);
  mkdirSync(dataDir, { recursive: true });
  return helper.startServer({ env: { UNCUT_DATA_DIR: dataDir, UNCUT_RENDER_BIN: TYPESCRIPT_APP, UNCUT_RENDER_ENTRY: "", ...env } });
}
