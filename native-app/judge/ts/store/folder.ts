import { readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Server } from "../lib/server.ts";

const orNull = (value: unknown) => value ?? null;

/** What the TypeScript app says about the project it has open, in the words of the Rust probe. */
export async function openState(server: Server): Promise<any> {
  const snapshot = await server.run(server.projects.get);
  const { unlogged } = await server.run(server.projects.view);
  return {
    revision: snapshot.revision,
    canUndo: snapshot.canUndo,
    canRedo: snapshot.canRedo,
    undoStop: orNull(snapshot.undoStop),
    problem: orNull(snapshot.historyProblem),
    loaded: unlogged.at(-1).what,
  };
}

export async function openSummary(server: Server): Promise<any> {
  const { dir, session, initial } = await server.run(server.projects.view);
  return server.withHistory(dir, (history) => {
    const { past, future } = history.cursor;
    const { rows, total } = history.listed(Infinity);
    const lineage = history.lineage(session.revision);
    const revisions = new Set<number>([...rows.map((row: any) => row.revision), ...past, ...future, session.revision]);
    return {
      past,
      future,
      total,
      states: Object.fromEntries([...revisions].map((revision) => [revision, stateAt(history, revision)])),
      project: JSON.stringify(session.project),
      initial: JSON.stringify(initial),
      entries: rows.slice(0, 200).map((row: any) => ({
        revision: row.revision,
        at: row.at,
        kind: row.kind,
        author: row.author,
        turnId: orNull(row.turnId),
        label: row.label,
        lines: row.lines,
        current: lineage.has(row.revision),
      })),
      log: session.log.map((entry: any) => ({
        revision: entry.revision,
        at: entry.at,
        agentId: orNull(entry.agentId),
        ops: entry.ops,
        turnId: orNull(entry.turnId),
        summary: orNull(entry.summary),
      })),
    };
  });
}

function stateAt(history: any, revision: number): string {
  try {
    return JSON.stringify(history.stateAt(revision));
  } catch (error) {
    return (error as Error).message;
  }
}

/** Everything history.db holds. The clock's own times are left out: only an edit's is given. */
export function databaseContents(folder: string): any {
  const file = join(folder, "history.db");
  const db = new DatabaseSync(file, { readOnly: true });
  const all = (sql: string) =>
    db
      .prepare(sql)
      .all()
      .map((row) => ({ ...row }));
  try {
    return {
      schema: all("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY name"),
      version: all("SELECT * FROM schema_version"),
      vacuum: all("PRAGMA auto_vacuum"),
      journal: all("PRAGMA journal_mode"),
      meta: all("SELECT * FROM meta ORDER BY key"),
      turns: all("SELECT * FROM turns ORDER BY id"),
      revisions: all("SELECT * FROM revisions ORDER BY revision").map((row) => (row.kind === "edit" ? row : { ...row, at: "" })),
    };
  } finally {
    db.close();
    // A reader can't remove what it made to read the file.
    for (const suffix of ["-wal", "-shm"]) rmSync(`${file}${suffix}`, { force: true });
  }
}

export const projectText = (folder: string) => readFileSync(join(folder, "project.json"), "utf8");

/** The path and the two values of the first difference, or undefined. */
export function firstDifference(expected: any, actual: any, path = ""): string | undefined {
  if (Object.is(expected, actual)) return undefined;
  const areObjects = [expected, actual].every((value) => value !== null && typeof value === "object");
  if (!areObjects || Array.isArray(expected) !== Array.isArray(actual)) {
    return `${path || "/"}: ${JSON.stringify(expected)?.slice(0, 600)} became ${JSON.stringify(actual)?.slice(0, 600)}`;
  }
  for (const key of new Set([...Object.keys(expected), ...Object.keys(actual)])) {
    const found = firstDifference(expected[key], actual[key], `${path}/${key}`);
    if (found) return found;
  }
  return undefined;
}
