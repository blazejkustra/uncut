import { chmodSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, truncateSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";

export interface Damage {
  readonly name: string;
  /** Harms the folder's history, and gives back how to end it, when it has to end. */
  readonly harm: (folder: string) => (() => void) | void;
}

const file = (folder: string) => join(folder, "history.db");

function change(folder: string, sql: string) {
  const db = new DatabaseSync(file(folder));
  db.exec(sql);
  db.close();
}

const sql = (name: string, text: string): Damage => ({ name, harm: (folder) => change(folder, text) });

function overwrite(folder: string, at: number, bytes: number) {
  const content = readFileSync(file(folder));
  content.fill(0xa5, at, at + bytes);
  writeFileSync(file(folder), content);
}

export function lock(folder: string) {
  const db = new DatabaseSync(file(folder));
  db.exec("PRAGMA journal_mode = WAL; BEGIN IMMEDIATE");
  return () => {
    db.exec("COMMIT");
    db.close();
  };
}

function protect(path: string, mode: number) {
  const before = statSync(path).mode;
  chmodSync(path, mode);
  return () => chmodSync(path, before);
}

const NOT_A_REVISION = 5_000_000;

/** What can happen to history.db while the project is closed. */
export const WHILE_CLOSED: ReadonlyArray<Damage> = [
  { name: "missing", harm: (folder) => rmSync(file(folder)) },
  { name: "empty", harm: (folder) => writeFileSync(file(folder), "") },
  { name: "garbage", harm: (folder) => writeFileSync(file(folder), "garbage ".repeat(1000)) },
  { name: "short garbage", harm: (folder) => writeFileSync(file(folder), "x") },
  { name: "cut in half", harm: (folder) => truncateSync(file(folder), Math.floor(statSync(file(folder)).size / 8192) * 4096) },
  { name: "cut to its header", harm: (folder) => truncateSync(file(folder), 100) },
  { name: "a broken header", harm: (folder) => overwrite(folder, 0, 16) },
  { name: "a broken schema page", harm: (folder) => overwrite(folder, 100, 200) },
  ...[1, 2, 3, 4, 5, 6].map((page) => ({ name: `page ${page + 1} broken`, harm: (folder: string) => overwrite(folder, page * 4096, 4096) })),
  {
    name: "a folder in its place",
    harm: (folder) => {
      rmSync(file(folder));
      mkdirSync(file(folder));
    },
  },
  { name: "read-only file", harm: (folder) => protect(file(folder), 0o444) },
  { name: "unreadable file", harm: (folder) => protect(file(folder), 0o000) },
  { name: "read-only folder", harm: (folder) => protect(folder, 0o555) },
  { name: "locked", harm: lock },
  sql("newer schema", "UPDATE schema_version SET version = 99"),
  sql("next schema", "UPDATE schema_version SET version = 2"),
  sql("older schema", "UPDATE schema_version SET version = 0"),
  sql("no schema version", "DELETE FROM schema_version"),
  sql("no revisions table", "DROP TABLE revisions"),
  sql("no meta table", "DROP TABLE meta"),
  sql("no revisions", "DELETE FROM revisions"),
  sql("no meta", "DELETE FROM meta"),
  sql("no head", "DELETE FROM meta WHERE key = 'head'"),
  sql("a head that isn't there", `UPDATE meta SET value = '${NOT_A_REVISION}' WHERE key = 'head'`),
  sql("a cursor of rubbish", "UPDATE meta SET value = '{no' WHERE key = 'past'"),
  sql("a cursor to nowhere", `UPDATE meta SET value = '[0, "1", ${NOT_A_REVISION}, 1.5, 1]' WHERE key = 'past'`),
  sql("lines of rubbish", "UPDATE revisions SET lines = 'x' WHERE revision = 1; UPDATE revisions SET lines = '[1, \"a\"]' WHERE revision = 2"),
  sql("no patches", "UPDATE revisions SET patch = NULL"),
  sql("no first state", "UPDATE revisions SET snapshot = NULL WHERE revision = 0"),
  sql("a missing row", "DELETE FROM revisions WHERE revision = 1"),
  sql("patches to nowhere", `UPDATE revisions SET patch = '[{"p":["tracks",99,"items"],"d":1}]' WHERE patch IS NOT NULL`),
  sql("patches that splice a text", `UPDATE revisions SET patch = '[{"p":["name"],"s":[0,0,[]]}]' WHERE patch IS NOT NULL`),
  sql("patches that delete all", `UPDATE revisions SET patch = '[{"p":[],"d":1}]' WHERE patch IS NOT NULL`),
  sql("a loop of parents", "UPDATE revisions SET parent = revision, snapshot = NULL, boundary = 0, patch = '[]'"),
  sql("a changed state", "UPDATE revisions SET snapshot = json_set(snapshot, '$.name', 'Changed') WHERE revision = 0"),
];

/** What can happen to history.db while both apps have a project open. */
export const WHILE_OPEN: ReadonlyArray<Damage> = [
  { name: "locked", harm: lock },
  sql("written by another copy", "UPDATE meta SET value = '999' WHERE key = 'head'; DELETE FROM revisions WHERE revision = 1"),
  sql("emptied by another copy", "DELETE FROM meta; DELETE FROM revisions"),
  sql("without its tables", "DROP TABLE revisions; DROP TABLE turns"),
  {
    name: "gone",
    harm: (folder) => {
      for (const name of readdirSync(folder)) if (name.startsWith("history.db")) rmSync(join(folder, name));
    },
  },
  { name: "moved away", harm: (folder) => renameSync(file(folder), join(folder, "moved.db")) },
  {
    name: "overwritten",
    harm: (folder) => {
      for (const name of readdirSync(folder)) if (name.startsWith("history.db")) writeFileSync(join(folder, name), "gone");
    },
  },
];

/** The history byte by byte, to see that a broken one is left alone. */
export function historyBytes(folder: string): string | undefined {
  try {
    return readFileSync(file(folder)).toString("latin1");
  } catch {
    return undefined;
  }
}
