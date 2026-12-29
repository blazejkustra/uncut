import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { nativeServer, referenceServer, type StartServer } from "./agent/streams/clients.ts";
import { type Note, Play, type Scenario } from "./agent/streams/play.ts";
import { SCENARIOS } from "./agent/streams/scenarios.ts";
import { TOOLS } from "./agent/streams/tools/index.ts";
import { differenceOf, readAccepted } from "./agent/streams/compare.ts";

const USAGE = `node agent-check.ts --native <uncut-server program> [--reference <checkout with a build>] [--only <part of a name>] [--part talk|tools]
Plays conversations with the fake Claude Code and Codex on the Rust server, and compares the chats,
the answers, what the agents were told and the saved project with the recording of the TypeScript
server. With --reference the recording is made again first. With both, each server also opens the
projects that the other one has saved. --part takes the conversations about Uncut's tools, or all
others.`;

const RECORDING = join(import.meta.dirname, "../agent/streams.jsonl");
const FAKES = resolve(import.meta.dirname, "../../../test/helpers");

const { values } = parseArgs({ options: { native: { type: "string" }, reference: { type: "string" }, only: { type: "string" }, part: { type: "string" } } });
if (!values.native && !values.reference) {
  console.error(USAGE);
  process.exit(2);
}

const NOT_SAVED = ["without a project"];

interface Recorded {
  readonly name: string;
  readonly notes: ReadonlyArray<Note>;
}

async function play(start: StartServer, scenario: Scenario): Promise<Recorded> {
  const play = new Play(start, scenario, FAKES);
  try {
    await play.begin();
    await scenario.run(play);
    await play.noteFiles();
    return { name: scenario.name, notes: play.notes };
  } finally {
    await play.end();
  }
}

async function open(saver: StartServer, reader: StartServer, scenario: Scenario) {
  const play = new Play(saver, scenario, FAKES);
  try {
    await play.begin();
    await scenario.run(play);
    return await play.compareSaved(reader);
  } finally {
    await play.end();
  }
}

const isOfPart = (scenario: Scenario) => !values.part || TOOLS.includes(scenario) === (values.part === "tools");
const isChosen = (scenario: Scenario) => scenario.name.includes(values.only ?? "") && isOfPart(scenario);

/** Graphics are scripts in the Rust app. */
const readRecording = (): Array<Recorded> =>
  readFileSync(RECORDING, "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line.replaceAll("graphics/*.html", "graphics/*.js").replaceAll("opener.html", "opener.js")));

/** In Auto the native app also hears of commands that name such files. */
const HIDDEN = ["*.git/*", "*.git *", "*.git", "*.codex*", "*.agents*", "*.mcp.json*", "*.envrc*", "*.vscode*", "*.idea*", "*.husky*", "*.gitattributes*"];
const LAST_ASK = String.raw`\"Bash(*agent/turns*)\"`;
const withHiddenAsks = (one: Recorded): Recorded =>
  JSON.parse(JSON.stringify(one).replaceAll(LAST_ASK, [LAST_ASK, ...HIDDEN.map((name) => String.raw`\"Bash(${name})\"`)].join(",")));

/** The own fonts of a new project ship with the native app, and a check names what stands in for a missing font. */
const withShippedFonts = (one: Recorded): Recorded =>
  JSON.parse(
    JSON.stringify(one)
      .replaceAll(/(?<=textLooks\\*":\s*)1/g, "2")
      .replaceAll("falls back to another font", "falls back to Inter"),
  );

/** Argent is a plugin to add in the native app, and no part of a new installation. */
const ARGENT_ROW = /,\{\\+"id\\+":\\+"argent\.capture\\+"[^{}]*\}/g;
const withoutArgent = (one: Recorded): Recorded =>
  JSON.parse(
    JSON.stringify(one)
      .replaceAll(ARGENT_ROW, "")
      .replaceAll("(argent_boot, argent_record, screen_record)", "(screen_record, or the argent tools if you have them)"),
  );

const OWN_VERSION = /^version = "(.+)"$/m.exec(readFileSync(join(import.meta.dirname, "../../Cargo.toml"), "utf8"))![1]!;
const withOwnVersion = (one: Recorded): Recorded => JSON.parse(JSON.stringify(one).replaceAll("uncut/0.0.1", `uncut/${OWN_VERSION}`));

/** Records the chosen conversations again and keeps the others. */
async function record(root: string) {
  const start = referenceServer(root);
  const old = readFileSync(RECORDING, "utf8").split("\n").filter(Boolean);
  const all = new Map(old.map((line) => [JSON.parse(line).name as string, line]));
  for (const scenario of SCENARIOS.filter(isChosen)) {
    all.set(scenario.name, JSON.stringify(await play(start, scenario)));
    writeFileSync(
      RECORDING,
      SCENARIOS.flatMap(({ name }) => all.get(name) ?? [])
        .map((line) => `${line}\n`)
        .join(""),
    );
  }
}

if (values.reference) await record(resolve(values.reference));
if (!values.native) process.exit(0);

const accepted = readAccepted(join(import.meta.dirname, "../agent/accepted.tsv"));
const start = nativeServer(resolve(values.native));
const chosen = SCENARIOS.filter(isChosen);
const recorded = new Map(readRecording().map((one) => [one.name, withOwnVersion(withoutArgent(withShippedFonts(withHiddenAsks(one))))]));
let differences = 0;
for (const scenario of chosen) {
  const expected = recorded.get(scenario.name);
  const actual = await play(start, scenario).catch((error: Error) => ({ name: scenario.name, notes: [{ what: "failed", value: error.message }] }));
  const found = expected ? differenceOf(scenario.name, expected.notes, actual.notes, accepted) : ["there is no recording of it"];
  if (!found.length) continue;
  differences += found.length;
  for (const difference of found) console.log(`DIFFERS ${scenario.name}: ${difference}`);
}
console.log(`${chosen.length} conversations, ${differences} differences`);
if (values.reference) {
  const reference = referenceServer(resolve(values.reference));
  for (const scenario of chosen.filter(({ name }) => !NOT_SAVED.includes(name))) {
    for (const [saver, reader, who] of [
      [start, reference, "saved by the Rust server"],
      [reference, start, "saved by the TypeScript server"],
    ] as const) {
      const difference = await open(saver, reader, scenario);
      if (!difference) continue;
      differences++;
      console.log(`DIFFERS ${scenario.name}, ${who}: ${difference}`);
    }
  }
}
const isWhole = !values.only && !values.part;
const isPlayed = (line: { scenario: string }) => isWhole || chosen.some(({ name }) => name === line.scenario);
const unused = values.only ? [] : accepted.filter((line) => !line.isUsed && isPlayed(line));
for (const { scenario, path } of unused) console.log(`NOT NEEDED ${scenario}: ${path}`);
process.exitCode = differences || unused.length || !chosen.length ? 1 : 0;
