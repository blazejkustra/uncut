import type { ExportOutcome, ExportRequest } from "./app.ts";

type ServerHelper = typeof import("../../../test/helpers/server.ts");
export type Client = Awaited<ReturnType<ServerHelper["connect"]>>;

export interface ExportJob {
  readonly id: string;
  readonly phase: string;
  readonly progress?: number;
  readonly error?: string;
  readonly encoder?: string;
  readonly codec?: string;
  readonly warnings?: ReadonlyArray<string>;
}

const TIMEOUT_MS = 6 * 60_000;
const ENDED = ["done", "failed", "cancelled"];

/** Exports the open project and waits for the file. One that takes too long is cancelled. */
export async function runExport(client: Client, request: ExportRequest): Promise<ExportJob> {
  const jobs = client.subscribe("export.jobs");
  const { jobId } = await client.ok("export.start", request);
  const ended = (list: ReadonlyArray<ExportJob>) => list.find((job) => job.id === jobId && ENDED.includes(job.phase));
  await jobs.until((list) => !!ended(list), TIMEOUT_MS).catch(async (error: Error) => {
    await client.ok("export.cancel", { jobId });
    throw error;
  });
  const job = jobs.values.map(ended).find(Boolean) as ExportJob;
  if (job.phase !== "done") throw new Error(`export ${job.phase}: ${job.error}`);
  return job;
}

export async function timedExport(client: Client, request: ExportRequest): Promise<ExportOutcome> {
  const started = performance.now();
  const job = await runExport(client, request);
  return {
    wallSeconds: (performance.now() - started) / 1000,
    warnings: job.warnings ?? [],
    ...(job.encoder ? { encoder: job.encoder } : {}),
    ...(job.codec ? { codec: job.codec } : {}),
  };
}
