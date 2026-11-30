// Issue #215: agent.watch sends only the turns that changed, and the window puts whole states back
// together from it, keeping the objects of the turns that didn't change (so their cards don't render
// again), falling back to agent.subscribe on a server without agent.watch. Unit tests of both ends, then the bundled server with the scripted claude: the states
// rebuilt from agent.watch are agent.subscribe's.
import { test, after } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { AgentState, AgentTurn } from "../../packages/contracts/src/index.ts";
import { stateChanges } from "../../apps/server/src/agent/stateChanges.ts";
import { agentStates, watchAgent } from "../../apps/web/src/state/agentStates.ts";
import { pickFields } from "../../apps/web/src/state/store/pick.ts";
import { BUNDLE, MEDIA, connect, killAll, startServer } from "../helpers/server.ts";

const turn = (id: string, text: string, status: AgentTurn["status"] = "done"): AgentTurn => ({
  id,
  prompt: `prompt ${id}`,
  startedAt: "2026-11-30T10:00:00.000Z",
  status,
  items: [{ kind: "text", text }],
  edits: [],
  undo: { state: "none" },
});
const stateOf = (turns: ReadonlyArray<AgentTurn>, dir = "/p"): AgentState => ({ dir, provider: "Claude Code", running: null, turns });
/** What the server would send: each state decoded from JSON, fresh objects every time. */
const wire = <T>(value: T): T => JSON.parse(JSON.stringify(value));

test("agent.watch: the first state carries every turn, later ones only the turns that changed", () => {
  const changes = stateChanges();
  const first = changes(stateOf([turn("a", "one"), turn("b", "two", "running")]))!;
  assert.deepEqual(
    first.turns.map((t) => t.id),
    ["a", "b"],
  );
  assert.deepEqual(first.turnIds, ["a", "b"]);
  const streamed = changes(stateOf([turn("a", "one"), turn("b", "two and three", "running")]))!;
  assert.deepEqual(
    streamed.turns.map((t) => t.id),
    ["b"],
    "the finished turn isn't sent again",
  );
  const undone = changes(stateOf([{ ...turn("a", "one"), undo: { state: "blocked", reason: "later edits" } }, turn("b", "two and three", "running")]))!;
  assert.deepEqual(
    undone.turns.map((t) => t.id),
    ["a"],
    "a turn whose undo state moved is sent",
  );
  const added = changes(stateOf([turn("b", "two and three"), turn("c", "four", "running")]))!;
  assert.deepEqual(
    added.turns.map((t) => t.id),
    ["b", "c"],
  );
  assert.deepEqual(added.turnIds, ["b", "c"], "a turn gone from the state is gone from the order");
  const idle = changes(stateOf([turn("b", "two and three"), turn("c", "four", "running")]))!;
  assert.deepEqual(idle.turns, []);
});

test("agent.watch: another project or no project starts over", () => {
  const changes = stateChanges();
  changes(stateOf([turn("a", "one")]));
  assert.equal(changes(stateOf([turn("a", "one")], "/other"))!.turns.length, 1, "a new project's state carries all its turns");
  assert.equal(changes(null), null);
  assert.equal(changes(stateOf([turn("a", "one")], "/other"))!.turns.length, 1, "after no project, everything again");
});

test("the window rebuilds whole states and keeps the objects of unchanged turns", () => {
  const changes = stateChanges();
  const states = agentStates();
  const steps = [
    stateOf([turn("a", "one"), turn("b", "two", "running")]),
    stateOf([turn("a", "one"), turn("b", "two and three", "running")]),
    stateOf([turn("a", "one"), turn("b", "two and three"), turn("c", "", "running")]),
    stateOf([turn("b", "two and three"), turn("c", "five", "running")]),
  ];
  const rebuilt = steps.map((s) => states(wire(changes(s))));
  rebuilt.forEach((s, i) => assert.deepEqual(s, steps[i], `step ${i} rebuilt`));
  assert.equal(rebuilt[1]!.turns[0], rebuilt[0]!.turns[0], "turn a is the same object");
  assert.notEqual(rebuilt[1]!.turns[1], rebuilt[0]!.turns[1], "turn b streamed: a new object");
  assert.equal(rebuilt[3]!.turns[0], rebuilt[2]!.turns[1], "turn b finished in step 2 and kept its object after");
  assert.equal(states(null), null);
});

/** A connection whose streams the test drives: each subscribe is recorded with the RPC it asked for. */
function fakeConnection() {
  const streams: Array<{ tag: string; onValue: (v: any) => void; onFail?: () => void; cancelled: boolean }> = [];
  const client = new Proxy({}, { get: (_, tag) => () => tag });
  const subscribe = (f: (c: any) => unknown, onValue: (v: any) => void, onFail?: () => void) => {
    const stream = { tag: f(client) as string, onValue, onFail, cancelled: false };
    streams.push(stream);
    return () => void (stream.cancelled = true);
  };
  return { streams, subscribe: subscribe as never };
}

test("the window falls back to agent.subscribe when agent.watch fails before its first value", () => {
  const conn = fakeConnection();
  const seen: Array<AgentState | null> = [];
  const stop = watchAgent(conn, (a) => seen.push(a));
  assert.deepEqual(
    conn.streams.map((s) => s.tag),
    ["agent.watch"],
  );
  conn.streams[0]!.onFail?.();
  assert.deepEqual(
    conn.streams.map((s) => s.tag),
    ["agent.watch", "agent.subscribe"],
    "an older server: whole states",
  );
  const whole = stateOf([turn("a", "one")]);
  conn.streams[1]!.onValue(whole);
  assert.equal(seen.at(-1), whole);
  stop();
  assert.equal(conn.streams[1]!.cancelled, true, "the cancel stops the stream in use");
});

test("a watch that failed after values (the socket dropped) doesn't fall back", () => {
  const conn = fakeConnection();
  const seen: Array<AgentState | null> = [];
  const stop = watchAgent(conn, (a) => seen.push(a));
  conn.streams[0]!.onValue(stateChanges()(stateOf([turn("a", "one")])));
  assert.deepEqual(seen.at(-1), stateOf([turn("a", "one")]));
  conn.streams[0]!.onFail?.();
  assert.equal(conn.streams.length, 1);
  stop();
  assert.equal(conn.streams[0]!.cancelled, true);
});

test("pickFields: the same object while the picked fields don't change", () => {
  const draft = { agent: null, agentDraft: "a", connection: "connected" };
  const picked = pickFields(draft, ["agent", "connection"], undefined);
  assert.deepEqual(picked, { agent: null, connection: "connected" });
  assert.equal(pickFields({ ...draft, agentDraft: "ab" }, ["agent", "connection"], picked), picked, "a key typed in the chat");
  const moved = pickFields({ ...draft, connection: "reconnecting" }, ["agent", "connection"], picked);
  assert.notEqual(moved, picked);
  assert.equal(moved.connection, "reconnecting");
});

const MCP = resolve("apps/server/dist/mcp.mjs");
const FAKE = resolve("test/helpers/fake-claude.ts");
const skip = existsSync(BUNDLE) && existsSync(MCP) && existsSync(MEDIA) ? false : "server bundle or media core not built (run pnpm build)";
let root = "";
after(() => {
  killAll();
  if (root) rmSync(root, { recursive: true, force: true });
});

test(
  "the bundled server: states rebuilt from agent.watch are agent.subscribe's, and a running turn doesn't resend the others",
  { skip, timeout: 60000 },
  async () => {
    root = realpathSync(mkdtempSync(join(tmpdir(), "uncut-agent-watch-")));
    mkdirSync(join(root, "projects"));
    const plan = join(root, "plan.json");
    const say = (text: string) => [{ tool: "project_read" }, { text }];
    writeFileSync(plan, JSON.stringify([say("First."), say("Second."), say("Third.")]));
    const server = await startServer({ env: { UNCUT_DATA_DIR: join(root, "data"), UNCUT_CLAUDE: FAKE, FAKE_PLAN: plan } });
    const client = await connect(server.ready.port, server.ready.token);
    try {
      const full = client.subscribe("agent.subscribe");
      const watch = client.subscribe("agent.watch");
      await client.ok("project.create", { parentDir: join(root, "projects"), name: "Watch" });
      for (const prompt of ["one", "two", "three"]) {
        const { turnId } = await client.ok("agent.send", { prompt });
        await full.until((a) => a?.turns.some((t: AgentTurn) => t.id === turnId && t.status !== "running"), 20000);
        await watch.until((a) => a?.turns.some((t: AgentTurn) => t.id === turnId && t.status !== "running"), 20000);
      }
      const states = agentStates();
      const rebuilt = watch.values.map((v) => states(v));
      assert.deepEqual(rebuilt.at(-1), full.values.at(-1), "the last states agree");
      const third = watch.values.filter((v) => v?.turnIds.length === 3);
      assert.ok(third.length > 1, "the third turn published more than once");
      assert.ok(
        third.slice(1).every((v) => v.turns.every((t: AgentTurn) => t.id === v.turnIds[2])),
        "while the third turn ran, only it was sent",
      );
    } finally {
      client.close();
      await server.stop();
    }
  },
);
