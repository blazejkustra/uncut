import { cpSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { REPOSITORY } from "./lib/core.ts";
import { startServer } from "./lib/server.ts";
import { databaseContents, firstDifference, projectText } from "./store/folder.ts";

const USAGE = `node window-check.ts --server <repository with every package installed> --before <project> <project>
Takes what a window did to a project from its history.db, does the same in the TypeScript app to the
project as it was before, and compares project.json byte for byte and every table of history.db.
  --before <project>  a copy of the project from before the window opened it`;

interface Row {
  readonly revision: number;
  readonly kind: string;
  readonly parent: number | null;
  readonly summary: string | null;
  readonly ops: string | null;
}

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { server: { type: "string", default: REPOSITORY }, before: { type: "string" } },
});
const [edited] = positionals;
if (!values.before || !edited) {
  console.error(USAGE);
  process.exit(2);
}

const server = await startServer(values.server);
const { projects } = server;
const scratch = realpathSync(mkdtempSync(join(tmpdir(), "judge-window-")));

/** The contents of a copy, as reading history.db leaves files beside it. */
function contentsOf(folder: string, name: string) {
  const copy = join(scratch, name);
  cpSync(folder, copy, { recursive: true, filter: (path) => !/\/(\.cache|media|footage)$/.test(path) });
  return databaseContents(copy);
}

async function repeat(row: Row) {
  switch (row.kind) {
    case "edit":
      return server.run(projects.edit({ ops: JSON.parse(row.ops!), ...(row.summary ? { summary: row.summary } : {}) }));
    case "undo":
      return server.run(projects.undo);
    case "redo":
      return server.run(projects.redo);
    case "jump":
      return server.run(projects.historyJump(row.parent));
    default:
      throw new Error(`revision ${row.revision} is of the kind ${row.kind}, which no window makes`);
  }
}

const withoutTimes = (contents: unknown) => JSON.parse(JSON.stringify(contents).replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, ""));

const wanted = contentsOf(edited, "edited.uncut");
const folder = join(scratch, "repeated.uncut");
cpSync(values.before, folder, { recursive: true });
await server.run(projects.open(folder));
const { revision: first } = await server.run(projects.get);
const rows = (wanted.revisions as ReadonlyArray<Row>).filter((row) => row.revision > first);
for (const row of rows) await repeat(row);
await server.run(projects.close);

const found = [
  ["project.json", firstDifference(projectText(folder), projectText(edited))],
  ["history.db", firstDifference(withoutTimes(contentsOf(folder, "again.uncut")), withoutTimes(wanted))],
].filter(([, difference]) => difference);
for (const [name, difference] of found) console.log(`DIFFERS ${name} ${difference}`);
const kinds = Object.entries(Object.groupBy(rows, (row) => row.kind)).map(([kind, of]) => `${of!.length} ${kind}`);
console.log(`${rows.length} revisions (${kinds.join(", ")}): ${found.length ? "not the same" : "the same project.json and history.db"}`);
await server.stop();
rmSync(scratch, { recursive: true });
process.exitCode = found.length || !rows.length ? 1 : 0;
