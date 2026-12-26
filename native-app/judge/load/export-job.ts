import type { ExportRequest } from "./app.ts";

type ServerHelper = typeof import("../../../test/helpers/server.ts");
export type Client = Awaited<ReturnType<ServerHelper["connect"]>>;

export interface ExportJob {
  readonly id: string;
  readonly phase: string;
  readonly error?: string;
  readonly encoder?: string;
  readonly codec?: string;
  readonly warnings?: ReadonlyArray<string>;
}

const TIMEOUT_MS = 20 * 60_000;
const ENDED = ["done", "failed", "cancelled"];

/** Exports the open project and waits for the file. */
export async function runExport(client: Client, request: ExportRequest): Promise<ExportJob> {
  const jobs = client.subscribe("export.jobs");
  const { jobId } = await client.ok("export.start", request);
  const ended = (list: ReadonlyArray<ExportJob>) => list.find((job) => job.id === jobId && ENDED.includes(job.phase));
  await jobs.until((list) => !!ended(list), TIMEOUT_MS);
  const job = jobs.values.map(ended).find(Boolean) as ExportJob;
  if (job.phase !== "done") throw new Error(`export ${job.phase}: ${job.error}`);
  return job;
}
