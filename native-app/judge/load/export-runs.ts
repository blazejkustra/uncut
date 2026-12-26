import { cpSync } from "node:fs";
import { basename, join } from "node:path";

import type { ExportRequest } from "./app.ts";
import type { ExportCase } from "./export-cases.ts";
import { runExport, type Client } from "./export-job.ts";

const codecOf = (entry: ExportCase) => entry.request.video?.codec ?? "h264";
export const isProRes = (entry: ExportCase) => codecOf(entry).startsWith("prores");
export const fileOf = (entry: ExportCase, folder: string) => join(folder, `${entry.name}.${isProRes(entry) ? "mov" : "mp4"}`);

/** The same pictures without what a delivery codec takes from them. */
export const masterOf = (entry: ExportCase): ExportCase => {
  const { shortSide, fps } = entry.request.video ?? {};
  const video = { codec: "prores422hq", ...(shortSide ? { shortSide } : {}), ...(fps ? { fps } : {}) };
  return { ...entry, name: `${entry.name}-master`, request: { ...entry.request, video } };
};

/** Exports a copy of the project, which goes to the folder too. Returns the warnings. */
export async function exportCase(client: Client, entry: ExportCase, folder: string) {
  const dir = join(folder, `${entry.name}-${basename(entry.project)}`);
  const isKept = (path: string) => !basename(path).startsWith("history.db");
  cpSync(entry.project, dir, { recursive: true, filter: isKept });
  await client.ok("project.open", { dir });
  const request: ExportRequest = { ...entry.request, output: fileOf(entry, folder), overwrite: true };
  const job = await runExport(client, request);
  await client.ok("project.close");
  return job.warnings ?? [];
}
