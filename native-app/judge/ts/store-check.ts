import { spawn } from "node:child_process";
import { once } from "node:events";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { parseArgs } from "node:util";
import { type Case, isDefinition } from "./lib/cases.ts";
import { REPOSITORY } from "./lib/core.ts";
import { readLines } from "./lib/files.ts";
import { Random } from "./lib/random.ts";
import { startServer } from "./lib/server.ts";
import { type Damage, historyBytes, WHILE_CLOSED, WHILE_OPEN } from "./store/damage.ts";
import { databaseContents, firstDifference, openState, openSummary, projectText } from "./store/folder.ts";
import { Probe } from "./store/probe.ts";
import { type Recording, recordLongSession, recordSession } from "./store/sessions.ts";

const USAGE = `node store-check.ts --server <repository with every package installed> --probe <store_probe> [case files or folders] < cases.jsonl
Runs the edit sessions in the TypeScript app and repeats them in the Rust store, in two folders. Then
each app opens each folder. A third folder is edited by the Rust editing session. Also damaged, locked, read-only and newer histories, the project's lock,
and the files that running apps share.
  --edits <n>   edits of the long session, which has to drop its oldest revisions (default 1500)
  --seed <n>    where the disturbances between edits come from (default 1)
Build the probe with: cargo build --release -p uncut-store --example store_probe`;

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    server: { type: "string" },
    probe: { type: "string" },
    edits: { type: "string", default: "1500" },
    seed: { type: "string", default: "1" },
  },
});
if (!values.server || !values.probe) {
  console.error(USAGE);
  process.exit(2);
}

const server = await startServer(values.server);
const { projects } = server;
const scratch = realpathSync(mkdtempSync(join(tmpdir(), "judge-store-")));
const [typescript, rust, edited, copies, data] = ["typescript", "rust", "edited", "copies", "data"].map((name) => {
  const folder = join(scratch, name);
  mkdirSync(folder);
  return folder;
}) as [string, string, string, string, string];
const modules = join(REPOSITORY, "spec/modules/builtin");
const probe = new Probe(values.probe, modules, data);
const random = new Random(Number(values.seed));
let checks = 0;
let differences = 0;

function check(name: string, expected: unknown, actual: unknown) {
  checks++;
  const found = firstDifference(expected, actual);
  if (!found) return;
  differences++;
  console.log(`DIFFERS ${name} ${found}`);
}

/** Opening these makes an edit of its own in the TypeScript app, which the editing session does in Rust. */
let withOldLinks = 0;
let copied = 0;

function copyOf(folder: string): string {
  const copy = join(copies, `${++copied}.uncut`);
  cpSync(folder, copy, { recursive: true });
  return copy;
}

async function refusal(effect: unknown) {
  const { failure } = await server.attempt(effect);
  const { reason, message, details, holderPid } = failure;
  return { refused: { reason, message, details, holder: holderPid ?? null } };
}

async function summaryInTypeScript(folder: string) {
  const opened = await server.attempt(projects.open(folder));
  if (opened._tag === "Failure") return refusal(projects.open(folder));
  const summary = { ...(await openState(server)), ...(await openSummary(server)) };
  await server.run(projects.close);
  return summary;
}

async function summaryInRust(folder: string) {
  const opened = await probe.ask({ do: "open", folder });
  if (opened.refused) return opened;
  const summary = await probe.ask({ do: "summary" });
  await probe.ask({ do: "close" });
  return summary;
}

/** Undoes and redoes everything there is, and gives the projects on the way. */
async function walk(folder: string) {
  await server.run(projects.open(folder));
  const states: Array<string> = [];
  for (const direction of ["undo", "redo"] as const) {
    for (let snapshot = await server.run(projects.get); snapshot[direction === "undo" ? "canUndo" : "canRedo"];) {
      snapshot = await server.run(projects[direction]);
      states.push(JSON.stringify([snapshot.revision, snapshot.project, snapshot.historyProblem]));
    }
  }
  await server.run(projects.close);
  return states;
}

/** What a recording asks for, in another parent folder. */
function movedTo<T>(parent: string, recorded: T): T {
  const text = JSON.stringify(recorded);
  return JSON.parse(text.replaceAll(`${typescript}/`, `${parent}/`).replaceAll(`"parent":"${typescript}"`, `"parent":"${parent}"`));
}

async function repeatInRust(recording: Recording): Promise<string> {
  for (const request of movedTo(rust, recording.requests)) {
    const answer = await probe.ask(request);
    if (answer?.refused) throw new Error(`${request.do}: ${JSON.stringify(answer).slice(0, 400)}`);
  }
  return join(rust, basename(recording.folder));
}

const withoutTimes = (contents: unknown) => JSON.parse(JSON.stringify(contents).replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, ""));

/** The Rust editing session makes the edits itself, undo and redo after a restart included. */
async function compareEdited(name: string, recording: Recording) {
  for (const [index, { request, expect }] of movedTo(edited, recording.asked).entries()) {
    const answer = await probe.ask(request);
    if (expect) check(`${name} step ${index} ${JSON.stringify(request).slice(0, 200)}`, expect, answer);
  }
  const folder = join(edited, basename(recording.folder));
  check(`${name} edited files`, readdirSync(recording.folder).sort(), readdirSync(folder).sort());
  check(`${name} edited project.json`, projectText(recording.folder), projectText(folder));
  check(`${name} edited history.db`, withoutTimes(databaseContents(recording.folder)), withoutTimes(databaseContents(folder)));
}

async function compareFolders(name: string, recording: Recording) {
  const folder = await repeatInRust(recording);
  await compareEdited(name, recording);
  check(`${name} files`, readdirSync(recording.folder).sort(), readdirSync(folder).sort());
  check(`${name} project.json`, projectText(recording.folder), projectText(folder));
  check(`${name} history.db`, databaseContents(recording.folder), databaseContents(folder));
  if (projectText(folder).includes('"linkedTo"')) {
    withOldLinks++;
    return;
  }
  const own = await summaryInTypeScript(copyOf(recording.folder));
  check(`${name} by TypeScript, opened in Rust`, own, await summaryInRust(copyOf(recording.folder)));
  const other = await summaryInTypeScript(copyOf(folder));
  check(`${name} by Rust, opened in Rust`, other, await summaryInRust(copyOf(folder)));
  const withoutClock = (summary: any) => ({ ...summary, entries: summary.entries.map(({ at: _at, ...entry }: any) => entry) });
  check(`${name} by Rust, opened in TypeScript`, withoutClock(own), withoutClock(other));
  check(`${name} by Rust, undone in TypeScript`, await walk(copyOf(recording.folder)), await walk(copyOf(folder)));
  return own;
}

const rename = (name: string) => ({ ops: [{ op: "update_project", set: { name } }], summary: `Rename to ${name}` });

async function renameInRust(name: string, folder: string) {
  const { revision, past, project } = await probe.ask({ do: "current" });
  const row = { revision: revision + 1, kind: "edit", author: "user", label: name, lines: [], ops: rename(name).ops };
  await probe.ask({ do: "save", project: { ...JSON.parse(project), name }, row, cursor: { past: [...past, revision], future: [] } });
  return JSON.parse(projectText(folder)).name;
}

async function compareWhileClosed(base: string, { name, harm }: Damage) {
  const folders = [copyOf(base), copyOf(base)] as const;
  const endings = folders.map(harm);
  const harmed = folders.map(historyBytes);
  const expected = await summaryInTypeScript(folders[0]);
  const actual = await summaryInRust(folders[1]);
  const left = folders.map(historyBytes);
  for (const end of endings) end?.();
  const isNew = expected.loaded === "The project was opened";
  const comparable = (summary: any) => ({ ...summary, entries: isNew ? summary.entries.map(({ at: _at, ...entry }: any) => entry) : summary.entries.slice(1) });
  check(`history ${name}`, comparable(expected), comparable(actual));
  check(`history ${name}, left alone`, harmed[0] === left[0], harmed[1] === left[1]);
  console.log(`  ${name}: ${expected.problem ?? "saved"}${harmed[1] === left[1] ? "" : " (file changed)"}`);
}

async function compareWhileOpen(base: string, { name, harm }: Damage) {
  const folders = [copyOf(base), copyOf(base)] as const;
  await server.run(projects.open(folders[0]));
  await probe.ask({ do: "open", folder: folders[1] });
  await server.run(projects.edit(rename("Before")));
  await renameInRust("Before", folders[1]);
  const endings = folders.map(harm);
  await server.run(projects.edit(rename("After")));
  await renameInRust("After", folders[1]);
  const expected = { ...(await openState(server)), ...(await openSummary(server)) };
  const actual = await probe.ask({ do: "summary" });
  for (const end of endings) end?.();
  await server.run(projects.close);
  await probe.ask({ do: "close" });
  const comparable = ({ loaded: _loaded, log: _log, initial: _initial, entries, ...summary }: any) => ({
    ...summary,
    entries: entries.map(({ at: _at, label, lines: _lines, ...entry }: any) => ({ ...entry, label: label.replace("Rename to ", "") })),
  });
  check(`open history ${name}`, comparable(expected), comparable(actual));
  console.log(`  ${name}, while open: ${expected.problem ?? "saved"}, ${expected.past.length} steps to undo`);
}

async function compareLocks(base: string) {
  const folder = copyOf(base);
  const refused = (holder: number | undefined) => ({
    refused: { reason: "open-elsewhere", message: "This project is open in another Uncut window.", details: [], holder },
  });
  await server.run(projects.open(folder));
  check("lock of TypeScript", refused(process.pid), await probe.ask({ do: "open", folder }));
  await server.run(projects.close);
  await probe.ask({ do: "open", folder });
  check("lock of Rust", refused(probe.pid), await refusal(projects.open(folder)));
  const copy = copyOf(folder);
  check("lock that was copied along", "Success", (await server.attempt(projects.open(copy)))._tag);
  await server.run(projects.close);
  await probe.ask({ do: "close" });
  check("lock files left", [], readdirSync(join(folder, ".cache")));

  const other = new Probe(values.probe!, modules, data);
  await other.ask({ do: "open", folder });
  await other.kill();
  check("lock left by a killed process", true, existsSync(join(folder, ".cache", "open.lock")));
  check("lock of a killed Rust process", "Success", (await server.attempt(projects.open(folder)))._tag);
  await server.run(projects.close);
}

async function compareProjectFiles(base: string) {
  const texts = { "no format": '{"name": "x"}', "a newer format": projectText(base).replace("uncut/0", "uncut/1"), "a list": "[]", null: "null" };
  for (const [name, text] of Object.entries(texts)) {
    const folder = copyOf(base);
    await probe.ask({ do: "write", file: join(folder, "project.json"), text });
    check(`project.json with ${name}`, await refusal(projects.open(folder)), await probe.ask({ do: "open", folder }));
  }
  const relative = "somewhere/x.uncut";
  check("a relative path", await refusal(projects.open(relative)), await probe.ask({ do: "open", folder: relative }));
  const missing = join(copies, "missing.uncut");
  check("a missing folder", await refusal(projects.open(missing)), await probe.ask({ do: "open", folder: missing }));
}

async function compareSharedFiles() {
  const count = 50;
  const writer = spawn(process.execPath, [join(values.server!, "test/helpers/sharedDataWriter.ts"), data, "node", String(count)], { stdio: "inherit" });
  const [[code]] = await Promise.all([once(writer, "exit"), probe.ask({ do: "share", label: "rust", count })]);
  check("the TypeScript writer", 0, code);
  const settings = JSON.parse(readFileSync(join(data, "settings.json"), "utf8"));
  check("approvals of both", 2 * count, Object.keys(settings.pluginApprovals).length);
  const recents = JSON.parse(readFileSync(join(data, "recents.json"), "utf8"));
  check("recent projects of both", 20, recents.length);
  check(
    "the fields of recent projects",
    [],
    recents.filter((entry: any) => Object.keys(entry).join() !== "dir,name,openedAt"),
  );
  check("files left in the data folder", ["recents.json", "settings.json"], readdirSync(data).sort());
}

async function compareLoadTime(base: string) {
  const folder = copyOf(base);
  let timed;
  do {
    await walk(folder);
    timed = await probe.ask({ do: "time", folder, count: 20 });
  } while (timed.rows < 2000);
  console.log(`${timed.rows} revisions open in Rust in ${timed.median.toFixed(1)} ms, at worst ${timed.worst.toFixed(1)} ms`);
  check("2,000 revisions open in 100 ms", true, timed.median < 100);
}

let sessions = 0;
let requests = 0;

for await (const line of readLines(positionals)) {
  if (isDefinition(line) || line.fn !== "edit.session" || line.input.steps[0].do !== "convertLinks") continue;
  const task: Case = line;
  sessions++;
  const recording = await recordSession(server, join(typescript, `s${sessions}.uncut`), task.input, random);
  requests += recording.requests.length;
  await compareFolders(task.id, recording);
}

const long = await recordLongSession(server, typescript, "long", Number(values.edits), random);
const longSummary = await compareFolders("long session", long);
console.log(`${sessions} sessions and a long one, ${requests + long.requests.length} requests, ${longSummary?.total} revisions listed at the end`);
if (withOldLinks) console.log(`${withOldLinks} sessions end with an old link and were compared on disk only`);
const short = await recordLongSession(server, typescript, "short", 12, random);
await compareFolders("short session", short);
for (const damage of WHILE_CLOSED) await compareWhileClosed(short.folder, damage);
for (const damage of WHILE_OPEN) await compareWhileOpen(short.folder, damage);
await compareLocks(short.folder);
await compareProjectFiles(short.folder);
await compareSharedFiles();
await compareLoadTime(long.folder);

await probe.stop();
await server.stop();
rmSync(scratch, { recursive: true });
console.log(`${checks - differences} of ${checks} checks agree`);
process.exitCode = differences || !sessions ? 1 : 0;
