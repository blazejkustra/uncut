import type { Client } from "./export-job.ts";
import { startNativeServer, TOKEN } from "./native-server.ts";
import { connect, startReferenceServer } from "./reference-server.ts";

export type Json = Record<string, any>;

/** A server with a project of its own, whose copies are looked at. */
export interface Side {
  readonly client: Client;
  readonly pid: number;
  readonly port: number;
  readonly token: string;
  readonly folder: string;
  readonly stop: () => Promise<void>;
}

export const PATIENCE_MS = 10 * 60_000;

export async function startTypeScript(folder: string, copies = ""): Promise<Side> {
  const { proc, ready, stop } = await startReferenceServer(folder, "data", { UNCUT_PROXIES: copies });
  return { client: await connect(ready.port, ready.token), pid: proc.pid!, port: ready.port, token: ready.token, folder, stop };
}

export async function startNative(folder: string, copies = ""): Promise<Side> {
  process.env.UNCUT_PROXIES = copies;
  const { client, pid, port, stop } = await startNativeServer(folder);
  return { client, pid, port, token: TOKEN, folder, stop };
}

export const createProject = async ({ client, folder }: Side): Promise<string> => {
  const canvas = { width: 1280, height: 720, fps: 30 };
  const { dir } = await client.ok("project.create", { parentDir: folder, name: "Copies", canvas });
  return dir;
};

export async function importAll({ client }: Side, files: ReadonlyArray<string>) {
  const jobs = client.subscribe("media.jobs");
  const { jobId } = await client.ok("media.import", { paths: files });
  await jobs.until((list) => list.some((job: Json) => job.id === jobId && job.phase === "done"), PATIENCE_MS);
  const { project } = await client.ok("project.get");
  return project as Json;
}

export interface Backwards {
  readonly media: string;
  readonly in: number;
  readonly duration: number;
  readonly speed?: number;
}

/** The ops that put clips played backwards one after another. */
export function clipsBackwards(project: Json, clips: ReadonlyArray<Backwards>) {
  const track = project.tracks.find((each: Json) => each.role === "main").id;
  return clips.map(({ media, ...clip }, index) => {
    const { id } = project.media.find((entry: Json) => entry.path.includes(`/${media}.`));
    const item = { id: `backwards-${index}`, type: "clip", media: id, reverse: true, ...clip };
    return { op: "insert_item", track, item };
  });
}
