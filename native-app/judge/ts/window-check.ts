import { cpSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { type Reply, referenceServer } from "./agent/streams/clients.ts";
import { databaseContents, firstDifference, projectText } from "./store/folder.ts";

const USAGE = `node window-check.ts --server <checkout with a build> --before <project> <project>
Takes what a window did to a project in one opening from its history.db, does the same on the
TypeScript app's server, with its agents loaded, to the project as it was before, and compares
project.json byte for byte and every table of history.db.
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
  options: { server: { type: "string" }, before: { type: "string" } },
});
const [edited] = positionals;
if (!values.server || !values.before || !edited) {
  console.error(USAGE);
  process.exit(2);
}

const scratch = realpathSync(mkdtempSync(join(tmpdir(), "judge-window-")));
const server = await referenceServer(resolve(values.server))({
  variables: { HOME: scratch, PATH: process.env.PATH ?? "" },
  dataFolder: join(scratch, "data"),
});

async function call(method: string, payload: unknown = {}) {
  const reply: Reply = await server.call(method, payload);
  if ("error" in reply) throw new Error(`${method}: ${JSON.stringify(reply.error)}`);
  return reply.ok;
}

/** As the window does, which shows the agents of the project. */
const agentsLoaded = () =>
  new Promise<void>((loaded) => {
    server.follow("agent.watch", (value) => value && loaded());
  });

/** The contents of a copy, as reading history.db leaves files beside it. Its own place is left out: the two can't share one. */
function contentsOf(folder: string, name: string) {
  const copy = join(scratch, name);
  cpSync(folder, copy, { recursive: true, filter: (path) => !/\/(\.cache|media|footage)$/.test(path) });
  const contents = JSON.stringify(databaseContents(copy));
  return JSON.parse(contents.replaceAll(JSON.stringify(realpathSync(folder)), JSON.stringify("the project")));
}

async function repeat(row: Row) {
  switch (row.kind) {
    case "edit":
      return call("project.edit", { ops: JSON.parse(row.ops!), ...(row.summary ? { summary: row.summary } : {}) });
    case "undo":
      return call("project.undo");
    case "redo":
      return call("project.redo");
    case "jump":
      return call("history.jump", { revision: row.parent });
    default:
      throw new Error(`revision ${row.revision} is of the kind ${row.kind}, which no window makes`);
  }
}

const withoutTimes = (contents: unknown) => JSON.parse(JSON.stringify(contents).replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, ""));

const wanted = contentsOf(edited, "edited.uncut");
const folder = join(scratch, "repeated.uncut");
cpSync(values.before, folder, { recursive: true });
const { revision: first } = await call("project.open", { dir: folder });
await agentsLoaded();
const rows = (wanted.revisions as ReadonlyArray<Row>).filter((row) => row.revision > first);
for (const row of rows) await repeat(row);
await call("project.close");
await server.stop();

const found = [
  ["project.json", firstDifference(projectText(folder), projectText(edited))],
  ["history.db", firstDifference(withoutTimes(contentsOf(folder, "again.uncut")), withoutTimes(wanted))],
].filter(([, difference]) => difference);
for (const [name, difference] of found) console.log(`DIFFERS ${name} ${difference}`);
const kinds = Object.entries(Object.groupBy(rows, (row) => row.kind)).map(([kind, of]) => `${of!.length} ${kind}`);
console.log(`${rows.length} revisions (${kinds.join(", ")}): ${found.length ? "not the same" : "the same project.json and history.db"}`);
rmSync(scratch, { recursive: true });
process.exitCode = found.length || !rows.length ? 1 : 0;
