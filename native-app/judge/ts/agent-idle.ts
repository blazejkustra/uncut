import { execFileSync } from "node:child_process";
import { resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { nativeServer, type Start } from "./agent/streams/clients.ts";
import { Play } from "./agent/streams/play.ts";

/**
 * node agent-idle.ts <uncut-server program> [seconds]
 * How much processor time the server takes while a session of the fake Claude Code is open and says
 * nothing: after a turn, in a turn that works in silence, and while a card waits. Take both locks.
 */
const [program, seconds = "30"] = process.argv.slice(2);
if (!program) throw new Error("Which uncut-server?");
const FAKES = resolve(import.meta.dirname, "../../../test/helpers");
const SETTLED_MS = 3000;

const asks = { subtype: "can_use_tool", tool_name: "Bash", input: { command: "npm install one" }, tool_use_id: "one" };
const plan = [
  [{ text: "Done." }],
  [{ text: "Working" }, { sleep: 3_600_000 }],
  [{ raw: { type: "control_request", request_id: "one", request: asks } }, { sleep: 3_600_000 }],
];

/** From "1:02.34", minutes and seconds. */
function processorMs(pid: number): number {
  const [minutes = "0", rest = "0"] = execFileSync("ps", ["-o", "time=", "-p", String(pid)], { encoding: "utf8" })
    .trim()
    .split(":");
  return Number(minutes) * 60_000 + Number(rest) * 1000;
}

async function measure(when: string) {
  await sleep(SETTLED_MS);
  const before = processorMs(pid);
  await sleep(Number(seconds) * 1000);
  const used = processorMs(pid) - before;
  console.log(`${when}\t${used.toFixed(0)} ms of processor time in ${seconds} s`);
  if (used > 0) process.exitCode = 1;
}

let pid = 0;
const native = nativeServer(resolve(program));
const startAndKnow = async (settings: Start) => {
  const server = await native(settings);
  pid = server.pid;
  return server;
};
const start = Object.assign(startAndKnow, { language: native.language });
const play = new Play(start, { name: "idle", plan, run: async () => {} }, FAKES);
try {
  await play.begin();
  await play.film();
  await play.turn("One");
  await measure("after a turn");
  await play.send("Two");
  await play.until("the second turn's words", (state) => state.turns[1]?.items.length > 0);
  await measure("in a silent turn");
  await play.call("agent.cancel");
  await play.until("the end of it", (state) => state.turns[1].status !== "running");
  await play.send("Three");
  await play.until("a card", (state) => state.agents[0].approval);
  await measure("while a card waits");
} finally {
  await play.end();
}
