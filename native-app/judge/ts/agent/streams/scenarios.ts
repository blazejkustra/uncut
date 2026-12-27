import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { ANALYSES } from "./analyses.ts";
import type { Scenario } from "./play.ts";
import { TOOLS } from "./tools/index.ts";

const READ = { tool: "project_read", args: {} };
const title = (id: string, start = 0) => ({
  op: "insert_item",
  track: "text",
  item: { id, type: "text", start, duration: 60, text: `Title ${id}`, style: { preset: "text.title" } },
});
const editOf = (ops: Array<unknown>, summary = "Edit") => ({ tool: "timeline_edit", args: { baseRevision: "$rev", summary, ops } });
const usage = (input: number, cached = 0) => ({
  usage: { input_tokens: input, cache_read_input_tokens: cached, cache_creation_input_tokens: 0, output_tokens: 120 },
  model: "claude-opus-5-5",
  contextWindow: 1_000_000,
});
const PIXEL = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const BRIEF = {
  film: "A launch film for a running app",
  audience: "Runners",
  duration: "20 s",
  formats: ["16:9"],
  assets: ["Logo"],
  visual: "Bright and quick",
  hardLines: ["No stock footage"],
  deliverables: ["One film"],
};
const BEAT = { start: 0, end: 3, title: "Hook", entry: "Black", exit: "The logo", purpose: "Stop the thumb", assets: [], sound: "A drop" };
const STORYBOARD = { summary: "Hook, then proof", beats: [BEAT, { ...BEAT, start: 3, end: 8, title: "Proof" }], status: "proposed" };
const failure = (more: Record<string, unknown>) => ({ result: { subtype: "success", is_error: true, ...more } });
const signsInWith = (apiKeySource: string) => ({ raw: { type: "system", subtype: "init", session_id: "fake-session", apiKeySource } });
const limitOf = (rateLimitType: string, more: Record<string, unknown> = {}) => ({
  raw: { type: "rate_limit_event", rate_limit_info: { status: "rejected", rateLimitType, ...more } },
});
const NO_CREDIT = failure({ terminal_reason: "api_error", result: "Credit balance is too low" });
/** The ways a turn ends without an answer, each in a turn of its own. */
const FAILURES: ReadonlyArray<ReadonlyArray<Record<string, unknown>>> = [
  [failure({ api_error_status: 429 })],
  [failure({ api_error_status: 529 })],
  [failure({ api_error_status: 500, result: "API Error: 500 Internal server error" })],
  [failure({ terminal_reason: "prompt_too_long" })],
  [failure({ terminal_reason: "constructor" })],
  [failure({ result: "Not logged in \u00b7 Please run /login" })],
  [failure({ subtype: "error_during_execution", result: "something else" })],
  [failure({ subtype: "error_max_turns" })],
  [limitOf("seven_day_opus"), limitOf("seven_day_opus"), limitOf("weird_new"), limitOf("constructor"), { text: "It went on." }],
  [limitOf("five_hour", { overageStatus: "allowed" }), { text: "Paid for." }],
  [limitOf("seven_day"), failure({ api_error_status: 529 })],
  ...["ANTHROPIC_API_KEY", "apiKeyHelper", "/login managed key", "none", "project"].map((source) => [signsInWith(source), NO_CREDIT]),
  [signsInWith("apiKeyHelper"), failure({ api_error_status: 401, result: "Invalid API key" })],
  [
    { raw: { type: "assistant", error: "billing_error", message: { role: "assistant", content: [{ type: "text", text: "Spend limit reached" }] } } },
    failure({}),
  ],
  [{ raw: { type: "assistant", error: "authentication_failed", message: { role: "assistant", content: [] } } }, failure({})],
  [{ raw: { type: "assistant", error: "rate_limit", message: { role: "assistant", content: [] } } }, failure({})],
];
const WORKING = (state: any) => state?.agents?.[0]?.status === "working";

export const SCENARIOS: ReadonlyArray<Scenario> = [
  {
    name: "a turn that edits, its undo and its redo",
    plan: [
      [{ think: "Where does the title go?" }, READ, editOf([title("one")], "Add a title"), usage(1200, 40_000), { text: "The title is in." }],
      [READ, editOf([{ op: "update_item", item: "one", set: { text: "Changed" } }], "Change the title"), { text: "Changed it." }],
    ],
    run: async (play) => {
      await play.film();
      await play.turn("Add a title");
      play.noteState();
      play.noteSystemPrompt();
      await play.turn("Change it");
      const [first, second] = play.state.turns.map((turn: any) => turn.id);
      await play.call("agent.undoTurn", { turnId: first });
      await play.call("agent.undoTurn", { turnId: second });
      await play.until("the undo", (state) => state.turns[1].undo.state === "undone");
      play.noteState("after the undo");
      await play.call("agent.undoTurn", { turnId: second });
      await play.call("agent.redoTurn", { turnId: second });
      await play.until("the redo", (state) => state.turns[1].undo.state === "available");
      play.noteState("after the redo");
      await play.call("agent.redoTurn", { turnId: second });
      await play.call("agent.undoTurn", { turnId: "nothing" });
      await play.restart();
      play.noteState("opened again");
    },
  },
  {
    name: "text in pieces, thinking and a call that fails",
    plan: [
      [
        { think: "Ünïcödé thoughts" },
        { text: "Zażółć gęślą jaźń 🎬 in two pieces", split: true },
        { text: "Slowly, one piece after the other", slow: 20 },
        { missing: "project_read" },
        { tool: "timeline_edit", args: { baseRevision: 0, summary: "Bad", ops: [{ op: "update_item", item: "nothing", set: { text: "x" } }] } },
        { tool: "timeline_edit", args: { ops: [] } },
        { tool: "timeline_edit", args: { baseRevision: 40, summary: "Old", ops: [title("late")] } },
        { tool: "timeline_edit", args: { baseRevision: 0, summary: "Unknown", ops: [{ op: "insert_clip", clip: "a" }] } },
        { tool: "project_read", args: { items: ["nothing"] } },
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.turn("Say something");
    },
  },
  {
    name: "a turn that fails, one that crashes and one that carries on",
    plan: [
      [{ text: "Hm." }, { fail: "The model is overloaded" }],
      [{ text: "Now" }, { crash: true }],
      [{ text: "Still here." }, { exit: true }],
      [{ text: "Again." }],
    ],
    run: async (play) => {
      await play.film();
      for (const prompt of ["One", "Two", "Three", "Four"]) await play.turn(prompt);
    },
  },
  {
    name: "permission cards",
    plan: [
      [
        { builtin: "Bash", args: { command: "git status", description: "Look at the changes" }, result: "clean" },
        { builtin: "Bash", args: { command: "npm install left-pad" }, result: "added" },
        { builtin: "WebFetch", args: { url: "https://example.com/a", prompt: "Read it" }, result: "page" },
        { builtin: "WebFetch", args: { url: "https://example.com/b", prompt: "Read it" }, result: "page" },
        { builtin: "Bash", args: { command: "npm install right-pad" }, result: "added" },
        { builtin: "Bash", args: { command: "npm install right-pad" }, result: "added" },
        { builtin: "Bash", args: { command: "rm -rf media" } },
        { builtin: "Write", args: { file_path: "project.json", content: "{}" } },
        { builtin: "WebSearch", args: { query: "title fonts" }, result: "found" },
        { text: "Done." },
      ],
      [
        { builtin: "WebFetch", args: { url: "https://example.com/c", prompt: "Read it" }, result: "page" },
        { builtin: "Bash", args: { command: "npm install right-pad" }, result: "added" },
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.send("Install it");
      const first = await play.answerNext({ allow: true });
      await play.answerNext({ allow: true, always: true });
      while (await play.answerNext({ allow: false, note: "Not now" }));
      await play.call("agent.approve", { id: first.id, allow: true });
      await play.send("Once more");
      while (await play.answerNext({ allow: true }));
    },
  },
  {
    name: "looking only",
    plan: [[READ, editOf([title("one")]), { builtin: "Bash", args: { command: "ls" } }, { text: "I may only look." }]],
    run: async (play) => {
      await play.film();
      await play.turn("What is there?", { access: "look" });
    },
  },
  {
    name: "a question with choices",
    plan: [
      [
        { tool: "ask_user", args: { question: "Which look?", options: [{ label: "Warm" }, { label: "Cold", detail: "Blue" }] } },
        { tool: "ask_user", args: { question: "How long?", options: [{ label: "Short" }, { label: "Long" }] } },
        { text: "Fine." },
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.send("Ask me");
      await play.answerNext({ allow: true, answer: { choices: ["Cold"] } });
      while (await play.answerNext({ allow: false }));
    },
  },
  {
    name: "asking before a big change",
    plan: [
      [
        READ,
        editOf([title("one"), title("two", 90)], "Two titles"),
        { tool: "timeline_edit", args: { baseRevision: 1, summary: "Remove one", ops: [{ op: "delete_item", item: "one" }], dryRun: true } },
        { tool: "timeline_edit", args: { baseRevision: 1, summary: "Remove one", ops: [{ op: "delete_item", item: "one" }] } },
        { tool: "timeline_edit", args: { baseRevision: 2, summary: "Remove two", ops: [{ op: "delete_item", item: "two" }] } },
        { tool: "timeline_edit", args: { baseRevision: 2, summary: "Remove two", ops: [{ op: "delete_item", item: "two" }] } },
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.send("Tidy up", { access: "ask" });
      await play.answerNext({ allow: true });
      while (await play.answerNext({ allow: false }));
    },
  },
  {
    name: "every way to read, and what to show",
    plan: [
      [
        READ,
        { tool: "project_read", args: { detail: "items" } },
        { tool: "project_read", args: { detail: "full" } },
        { tool: "project_read", args: { range: { start: 0, end: 70 } } },
        { tool: "project_read", args: { range: { start: 80, end: 20 } } },
        { tool: "project_read", args: { range: { start: 0, end: 70 }, detail: "items" } },
        { tool: "project_read", args: { items: ["one", "nothing", "one"] } },
        { tool: "ui_show", args: { frame: 45 } },
        { tool: "ui_show", args: { select: ["two"], panel: "inspector" } },
        { tool: "ui_show", args: { select: ["nothing"] } },
        { tool: "ui_show", args: {} },
        { tool: "no_such_tool", args: {} },
        { text: "Look here." },
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.ok("project.edit", { ops: [title("one"), title("two", 90), { op: "update_track", track: "text", set: { locked: true } }] });
      await play.turn("Read it all");
    },
  },
  {
    name: "the user edits beside the agent",
    plan: [
      [
        READ,
        editOf([title("one"), title("two", 90)], "Two titles"),
        { await: "<scratch>/go.json" },
        { tool: "timeline_edit", args: { baseRevision: 1, summary: "Change one", ops: [{ op: "update_item", item: "one", set: { text: "Agent" } }] } },
        { tool: "timeline_edit", args: { baseRevision: 1, summary: "Change two", ops: [{ op: "update_item", item: "two", set: { text: "Agent" } }] } },
        READ,
        editOf([{ op: "update_item", item: "one", set: { text: "Agent" } }], "Change one"),
        { tool: "timeline_edit", args: { baseRevision: 0, summary: "Mixed", ops: [title("three", 300), { op: "delete_item", item: "nothing" }] } },
      ],
      [{ text: "All right." }],
    ],
    run: async (play) => {
      await play.film();
      await play.send("Two titles");
      await play.until("the edit", (state) => state.turns[0]?.edits.length === 1);
      await play.ok("project.edit", { ops: [{ op: "update_item", item: "one", set: { text: "User" } }], summary: "By hand" });
      play.goOn("go.json");
      await play.over(1);
      play.noteState();
      await play.ok("project.edit", { ops: [{ op: "delete_item", item: "two" }] });
      await play.call("agent.undoTurn", { turnId: play.state.turns[0].id });
      await play.turn("And?");
    },
  },
  {
    name: "two agents at once",
    plan: [
      [{ text: "Working" }, { await: "<scratch>/go.json" }, READ, editOf([title("one")], "One"), { text: "First." }],
      [{ text: "Waiting" }, { await: "<scratch>/go.json" }, { text: "Second." }],
    ],
    run: async (play) => {
      await play.film();
      const second = await play.call("agent.create", { focus: "graphics" });
      const third = await play.call("agent.create", { focus: "captions" });
      await play.send("One");
      await play.until("its text", (state) => state.turns[0]?.items.some((item: any) => item.text === "Working"));
      await play.send("Two", { agentId: second.id });
      await play.until("its text", (state) => state.turns[1]?.items.some((item: any) => item.text === "Waiting"));
      await play.call("agent.archive", { agentId: second.id });
      await play.send("Three", { agentId: third.id });
      await play.call("agent.cancel", { agentId: second.id });
      await play.until("its end", (state) => state.turns[1].status === "cancelled");
      play.goOn("go.json");
      await play.over(2);
    },
  },
  {
    name: "a stopped turn",
    plan: [[READ, editOf([title("one")]), { text: "Wait for it" }, { sleep: 60_000 }], [{ text: "Back." }]],
    run: async (play) => {
      await play.film();
      await play.send("Work long");
      await play.until("some text", (state) => state.turns[0]?.items.some((item: any) => item.kind === "text" && item.text.includes("Wait")));
      await play.call("agent.send", { prompt: "Too early" });
      await play.call("agent.newThread");
      await play.call("agent.undoTurn", { turnId: play.state.turns[0].id });
      await play.call("agent.cancel");
      await play.over(1);
      play.noteState();
      await play.turn("Go on");
      await play.call("agent.cancel");
      await play.call("agent.cancel", { agentId: "nobody" });
    },
  },
  {
    name: "limits of the subscription",
    plan: [
      [
        {
          raw: {
            type: "rate_limit_event",
            rate_limit_info: { status: "allowed_warning", rateLimitType: "five_hour", utilization: 0.92, resetsAt: 4_102_444_800 },
          },
        },
        { text: "Nearly used up." },
        { sleep: 300 },
      ],
      [
        { raw: { type: "rate_limit_event", rate_limit_info: { status: "rejected", rateLimitType: "five_hour", resetsAt: 4_102_444_800 } } },
        { result: { subtype: "success", is_error: true, api_error_status: 429, result: "You've hit your session limit" } },
      ],
      [{ result: { subtype: "success", is_error: true, terminal_reason: "blocking_limit", result: "Prompt is too long" } }],
    ],
    run: async (play) => {
      await play.film();
      for (const prompt of ["One", "Two", "Three"]) await play.turn(prompt);
    },
  },
  {
    name: "a limit that pauses a turn",
    plan: [
      [
        limitOf("seven_day"),
        { text: "Waiting for the week." },
        { await: "<scratch>/again.json" },
        limitOf("seven_day"),
        limitOf("five_hour"),
        { text: "And for the hours." },
        { await: "<scratch>/open.json" },
        { raw: { type: "rate_limit_event", rate_limit_info: { status: "allowed", rateLimitType: "seven_day" } } },
        { raw: { type: "rate_limit_event", rate_limit_info: { status: "allowed", rateLimitType: "five_hour" } } },
        { text: "Going on." },
        { await: "<scratch>/end.json" },
      ],
    ],
    run: async (play) => {
      const noteWarning = async (words: string) => {
        const { agents } = await play.until(words, (state) => state?.turns[0]?.items.some((item: any) => item.text === words));
        play.note(words, agents[0].warning ?? "no warning");
      };
      await play.film();
      await play.send("Go");
      await noteWarning("Waiting for the week.");
      play.goOn("again.json");
      await noteWarning("And for the hours.");
      play.goOn("open.json");
      await noteWarning("Going on.");
      play.goOn("end.json");
      await play.over(1);
    },
  },
  {
    name: "every way a turn can fail",
    plan: FAILURES,
    run: async (play) => {
      await play.film();
      for (const place of FAILURES.keys()) await play.turn(`Message ${place + 1}`);
    },
  },
  {
    name: "a conversation made shorter",
    plan: [
      [{ text: "Long talk." }, usage(300, 500_000)],
      [{ text: "Short again." }, usage(300, 20_000)],
    ],
    run: async (play) => {
      await play.film();
      await play.turn("Talk");
      play.noteState();
      await play.turn("/compact");
      await play.until("the count after the compaction", (state) => state.agents[0].context?.used === 18_000);
      play.noteState("after the compaction");
      await play.turn("And now?");
    },
  },
  {
    name: "several agents",
    plan: [
      [READ, editOf([title("one")], "First title"), { text: "One is in." }],
      [READ, editOf([title("two", 90)], "Second title"), { text: "Two is in." }],
      [{ text: "I saw it." }],
    ],
    run: async (play) => {
      await play.film();
      const graphics = await play.call("agent.create", { focus: "graphics" });
      await play.call("agent.create", { focus: "sound", name: "  Ears  " });
      await play.call("agent.create", { focus: "sound", name: "ears" });
      await play.turn("Add one");
      await play.turn("Add two", { agentId: graphics.id });
      await play.turn("What did the other do?");
      play.noteState();
      await play.call("agent.newThread", { agentId: graphics.id });
      await play.call("agent.archive", { agentId: graphics.id });
      await play.until("two agents", (state) => !state.agents.some((agent: any) => agent.id === graphics.id));
      await play.call("agent.archive", { agentId: "ag-main" });
      await play.call("agent.send", { prompt: "Hello", agentId: graphics.id });
      await play.restart();
    },
  },
  {
    name: "what the user did between two messages",
    plan: [[READ, { text: "Ready." }], [READ, { text: "Seen." }], [{ text: "Nothing new." }]],
    run: async (play) => {
      await play.film();
      await play.turn("Look");
      await play.ok("project.edit", { ops: [title("mine", 30), title("gone", 200)] });
      await play.ok("project.edit", { ops: [{ op: "update_item", item: "mine", set: { text: "By hand" } }] });
      await play.ok("project.edit", { ops: [{ op: "delete_item", item: "gone" }] });
      await play.turn("What changed?");
      await play.ok("project.undo");
      await play.ok("project.redo");
      await play.turn("And now?");
    },
  },
  {
    name: "a long session by hand",
    plan: [[READ, { text: "Ready." }], [READ, { text: "Seen." }], [READ, { text: "Seen again." }], [{ text: "And that." }]],
    run: async (play) => {
      const many = (count: number) => Array.from({ length: count }, (_, at) => at);
      const change = (...ops: Array<unknown>) => play.ok("project.edit", { ops });
      const update = (item: string, set: unknown) => ({ op: "update_item", item, set });
      await play.film();
      await change(...many(20).map((at) => title(`t${at}`, at * 60)));
      await play.turn("Look");
      await change(...many(16).map((at) => ({ op: "delete_item", item: `t${at}` })));
      await change(...many(14).map((at) => title(`new-title-with-a-long-name-${at}`, at * 60)));
      await play.turn("What went?");
      await change(update("t17", { start: 1500 }));
      await change(update("t17", { duration: 90 }), update("t18", { transform: { x: 40, y: 50 } }));
      await change(update("t18", { transform: { x: 60, y: 50 } }), update("t19", { text: "Said by hand", style: { preset: "text.title", size: 90 } }));
      await change(
        { op: "add_track", track: { id: "over", kind: "text", name: "Over", items: [] } },
        { op: "update_track", track: "text", set: { hidden: true } },
      );
      await change({ op: "move_item", item: "t16", track: "over", start: 30 }, { op: "split_item", item: "t17", at: 30, newId: "t17b" });
      await change({ op: "update_project", set: { name: "Renamed", canvas: { width: 1080, height: 1920, fps: 30 } } });
      await play.turn("What moved?");
      for (const at of many(13))
        await change(update(`new-title-with-a-long-name-${at}`, { text: `${"Longer words ".repeat(12)}${at}`, transform: { x: at, y: 2 * at } }));
      await change({ op: "delete_track", track: "over" });
      await play.turn("What was said?");
    },
  },
  {
    name: "a message with everything on it",
    plan: [[{ text: "Got all of it." }], [{ text: "Fine." }]],
    run: async (play) => {
      await play.film();
      await play.ok("project.edit", { ops: [title("mine", 30)] });
      mkdirSync(join(play.home, "Pictures"));
      const mentions = [
        { kind: "item", id: "mine", label: "Title mine" },
        { kind: "item", id: "gone", label: "Another" },
        { kind: "track", id: "text", label: "Text" },
        { kind: "moment", id: "m", label: "At 1.5 s", frame: 45 },
        { kind: "range", id: "r", label: "1 to 3 s", range: { start: 30, end: 90 } },
        { kind: "region", id: "p", label: "Corner", frame: 45, area: { x: 0, y: 0, w: 200, h: 100 } },
        { kind: "transition", id: "transition.fade", label: "Fade" },
      ];
      await play.turn("Look at this", {
        frame: 40,
        selected: "mine",
        ranges: { marks: { from: 10, to: 50 }, selection: { from: 30, to: 90 } },
        images: [{ name: "a pixel.png", mimeType: "image/png", data: PIXEL }],
        effort: "high",
        model: "opus",
      });
      await play.turn("Or at @Title mine and @Another on @Text, @At 1.5 s, @1 to 3 s, @Corner with @Fade, not @Nobody", { mentions });
      await play.send("");
      await play.send("   ");
    },
  },
  {
    name: "messages that aren't taken",
    plan: [[{ text: "This one was." }]],
    run: async (play) => {
      await play.film();
      const pixel = (name: string, data = PIXEL) => ({ name, mimeType: "image/png", data });
      await play.call("agent.send", { prompt: "Five", images: [1, 2, 3, 4, 5].map((place) => pixel(`${place}.png`)) });
      await play.call("agent.send", { prompt: "Empty", images: [pixel("nothing.png", "")] });
      await play.call("agent.send", { prompt: "Too big", images: [pixel("big.png", Buffer.alloc(5 * 1024 * 1024 + 1).toString("base64"))] });
      await play.call("agent.send", { prompt: "/compact" });
      await play.call("agent.send", { prompt: "To nobody", agentId: "nobody" });
      await play.turn("Four", { images: [1, 2, 3, 4].map((place) => pixel(`${place}.png`)) });
    },
  },
  {
    name: "what the user locked and noted",
    plan: [
      [
        READ,
        editOf([{ op: "update_item", item: "kept", set: { text: "Mine now" } }], "Change a locked title"),
        editOf([{ op: "delete_item", item: "within" }], "Cut into a locked section"),
        editOf([{ op: "update_project", set: { sections: null } }], "Unlock"),
        editOf([{ op: "update_item", item: "free", set: { text: "Allowed" } }], "Change a free title"),
        { text: "One of four." },
      ],
    ],
    run: async (play) => {
      await play.film();
      await play.ok("project.edit", { ops: [title("within"), title("free", 100), title("kept", 200)] });
      const sections = [
        { id: "opening", start: 0, end: 60, state: "locked" },
        { id: "middle", start: 90, end: 180, state: "redo", note: "Too slow" },
      ];
      const reviewNotes = [{ id: "rn-a-b", frame: 120, text: "Louder here", author: "Ada", region: { x: 0.1, y: 0.1, w: 0.2, h: 0.2 } }];
      await play.ok("project.edit", { ops: [{ op: "update_project", set: { sections, reviewNotes } }] });
      await play.ok("project.edit", { ops: [{ op: "update_item", item: "kept", set: { locked: true } }] });
      await play.turn("Do what you can");
    },
  },
  {
    name: "a folder outside the project",
    plan: [
      [{ builtin: "Read", args: { file_path: "~/Pictures/notes.txt" }, result: "text" }],
      [{ builtin: "Read", args: { file_path: "~/Pictures/notes.txt" }, result: "text" }],
      [{ builtin: "Read", args: { file_path: "~/.ssh/id_rsa" } }],
    ],
    run: async (play) => {
      await play.film();
      mkdirSync(join(play.home, "Pictures"));
      await play.send("Read the notes in ~/Pictures");
      while (await play.answerNext({ allow: true, always: true }));
      await play.send("Again");
      while (await play.answerNext({ allow: false }));
      await play.send("And my keys");
      while (await play.answerNext({ allow: false }));
    },
  },
  {
    name: "the plan of the production",
    plan: [[{ tool: "plan_read", args: {} }, { text: "Read." }]],
    run: async (play) => {
      await play.film();
      await play.call("agent.planSave", { brief: BRIEF });
      await play.call("agent.planSave", { storyboard: STORYBOARD });
      await play.turn("Follow the plan");
      await play.call("agent.planSave", { brief: { ...BRIEF, audience: "Walkers" }, intended: [] });
    },
  },
  {
    name: "what a turn left unused",
    plan: [[READ, editOf([{ op: "add_track", track: { id: "extra", kind: "video", name: "Extra", items: [] } }], "Add a track"), { text: "Made something." }]],
    run: async (play) => {
      await play.film();
      await play.turn("Make something");
      const turnId = play.state.turns[0].id;
      await play.call("agent.restoreCleanup", { turnId });
      await play.call("agent.undoTurn", { turnId });
      await play.until("the undo", (state) => state.turns[0].undo.state === "undone");
    },
  },
  {
    name: "without a project",
    plan: [[{ text: "Never." }]],
    run: async (play) => {
      await play.send("Hello");
      await play.call("agent.cancel");
      await play.call("agent.newThread");
      await play.call("agent.create", { focus: "general" });
      await play.call("agent.archive", { agentId: "ag-main" });
      await play.call("agent.planSave", { brief: BRIEF });
      await play.call("agent.undoTurn", { turnId: "a" });
      await play.call("agent.redoTurn", { turnId: "a" });
      await play.call("agent.restoreCleanup", { turnId: "a" });
      await play.call("agent.approve", { id: "a", allow: true });
      await play.call("agent.screenTake", { id: "a", problem: "Closed" });
    },
  },
  {
    name: "a conversation that Claude Code lost",
    plan: [[{ text: "First." }], [{ text: "Second." }]],
    variables: { FAKE_RESUME_GONE: "fake-session" },
    run: async (play) => {
      await play.film();
      await play.turn("One");
      await play.restart();
      await play.turn("Two");
    },
  },
  {
    name: "an older Claude Code",
    plan: [[{ text: "Old but fine." }]],
    variables: { FAKE_NO_THINKING_DISPLAY: "1", FAKE_NO_PROMPT_SNAPSHOT: "1" },
    run: async (play) => {
      await play.film();
      await play.turn("Hello");
    },
  },
  {
    name: "Claude Code isn't there",
    plan: [],
    variables: { UNCUT_CLAUDE: "/nowhere/claude" },
    run: async (play) => {
      await play.film();
      await play.turn("Hello");
    },
  },
  {
    name: "Codex edits",
    plan: [
      [
        { think: "A title" },
        READ,
        editOf([title("one")], "Add a title"),
        { command: "ls -la", output: "media\n" },
        { usage: { input: 9000, output: 200 }, window: 272_000 },
        { text: "Codex put the title in." },
      ],
      [{ text: "Second." }],
    ],
    run: async (play) => {
      await play.film();
      await play.turn("Add a title", { provider: "codex" });
      await play.turn("More", { provider: "codex" });
      await play.call("agent.undoTurn", { turnId: play.state.turns[0].id });
      await play.until("the undo", (state) => state.turns[0].undo.state === "undone");
    },
  },
  {
    name: "Codex asks and fails",
    plan: [
      [
        { command: "npm install left-pad", approval: true },
        { command: "rm -rf media", approval: true },
        { command: "npm install b", approval: true },
        { text: "Done." },
      ],
      [{ fail: { message: "You've hit your usage limit.", codexErrorInfo: "usageLimitExceeded" } }],
      [{ text: "Hm" }, { crash: true }],
      [{ text: "Working" }, { sleep: 60_000 }],
    ],
    run: async (play) => {
      await play.film();
      await play.send("Install it", { provider: "codex" });
      await play.answerNext({ allow: true });
      while (await play.answerNext({ allow: false }));
      await play.turn("Again", { provider: "codex" });
      await play.turn("And again", { provider: "codex" });
      await play.send("Long", { provider: "codex" });
      await play.until("the text", (state) => state.turns[3]?.items.some((item: any) => item.text === "Working") && WORKING(state));
      await play.call("agent.cancel");
      await play.over(4);
    },
  },
  ...ANALYSES,
  ...TOOLS,
];
