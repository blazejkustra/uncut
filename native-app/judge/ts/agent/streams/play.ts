import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { Reply, Server, StartServer } from "./clients.ts";
import { Plain } from "./plain.ts";
import { resultOf, revisionsOf } from "./results.ts";

const PATIENCE = 60_000;

/**
 * One entry for each turn: the steps that the fake Claude Code or Codex plays. `<scratch>` in it is
 * the folder that the conversation has for itself.
 */
export type Plan = ReadonlyArray<ReadonlyArray<Record<string, unknown>>>;

export interface Scenario {
  readonly name: string;
  readonly plan: Plan;
  /** `<scratch>` as in the plan. */
  readonly variables?: Record<string, string>;
  /** What the server finds when it starts. */
  readonly prepare?: (play: Play) => void;
  readonly run: (play: Play) => Promise<void>;
}

export interface Note {
  readonly what: string;
  readonly value: unknown;
}

const lines = (file: string): Array<any> =>
  existsSync(file)
    ? readFileSync(file, "utf8")
        .split("\n")
        .filter(Boolean)
        .map((line) => JSON.parse(line))
    : [];

/** One scenario on one server, and what came out of it. */
export class Play {
  readonly notes: Array<Note> = [];
  readonly folder: string;
  readonly home: string;
  /** The newest state of the agents. */
  state: any = null;
  private server!: Server;
  private readonly scratch: string;
  private readonly plain: Plain;
  private start: StartServer;
  private readonly scenario: Scenario;
  private readonly fakes: string;
  private statuses: Array<string> = [];
  private watched = new Watched();

  constructor(start: StartServer, scenario: Scenario, fakes: string) {
    this.start = start;
    this.scenario = scenario;
    this.fakes = fakes;
    this.scratch = realpathSync(mkdtempSync(join(tmpdir(), "judge-agent-")));
    this.home = join(this.scratch, "home");
    this.folder = join(this.scratch, "Film.uncut");
    this.plain = new Plain(this.scratch);
    mkdirSync(join(this.home, "tmp"), { recursive: true });
    writeFileSync(this.path("plan.json"), this.planned());
  }

  path(name: string) {
    return join(this.scratch, name);
  }

  /** What the graphics of the app that plays are written in. */
  get language() {
    return this.start.language;
  }

  /** `<name>` of a graphic that the plan writes stands for its file, in the language of this app. */
  private planned() {
    const { language } = this.start;
    const plan = this.scenario.plan.map((steps) =>
      steps.map((step) => {
        if (typeof step.graphic !== "string") return step;
        return { tool: "graphic_write", args: { name: `${step.graphic}.${language}`, [language === "js" ? "script" : "html"]: step[language] } };
      }),
    );
    const text = JSON.stringify(plan).replaceAll("<scratch>", this.scratch);
    return graphicsOf(this.scenario.plan).reduce((all, name) => all.replaceAll(`"<${name}>"`, `"graphics/${name}.${language}"`), text);
  }

  async begin() {
    this.scenario.prepare?.(this);
    this.server = await this.start({ dataFolder: this.path("data"), variables: this.variables() });
    this.server.follow("agent.subscribe", (state) => this.see(state));
    this.watched = new Watched();
    this.server.follow("agent.watch", (change) => this.watched.take(change));
  }

  private variables(): Record<string, string> {
    return {
      PATH: process.env.PATH ?? "",
      HOME: this.home,
      TMPDIR: join(this.home, "tmp"),
      LANG: "en_US.UTF-8",
      UNCUT_SHELL_ENV: "off",
      UNCUT_CLAUDE: join(this.fakes, "fake-claude.ts"),
      UNCUT_CODEX: join(this.fakes, "fake-codex.ts"),
      FAKE_PLAN: this.path("plan.json"),
      FAKE_PROMPT_LOG: this.path("prompts.jsonl"),
      FAKE_RESULT_LOG: this.path("results.jsonl"),
      ...this.scenarioVariables(),
    };
  }

  private scenarioVariables() {
    const given = Object.entries(this.scenario.variables ?? {});
    return Object.fromEntries(given.map(([name, value]) => [name, value.replaceAll("<scratch>", this.scratch)]));
  }

  private see(state: any) {
    this.state = state;
    const agents = (state?.agents ?? []).map((agent: any) => `${agent.name} ${agent.status}`).join(", ");
    if (this.statuses.at(-1) !== agents) this.statuses.push(agents);
  }

  /** Calls a method and keeps what it answered. */
  async call(method: string, payload: unknown = {}): Promise<any> {
    const reply = await this.server.call(method, payload);
    this.note(method, method.startsWith("project.") ? shortOf(reply) : replyOf(reply));
    return "ok" in reply ? reply.ok : undefined;
  }

  /** Without a note. Fails when it is refused. */
  async ok(method: string, payload: unknown = {}): Promise<any> {
    const reply = await this.server.call(method, payload);
    if ("error" in reply) throw new Error(`${method}: ${JSON.stringify(reply.error)}`);
    return reply.ok;
  }

  /** Settles once the feed tells a value that fits. */
  async told(method: string, fits: (value: any) => boolean) {
    await new Promise<void>((resolve) => this.server.follow(method, (value) => fits(value) && resolve()));
  }

  note(what: string, value: unknown) {
    this.notes.push({ what, value: this.plain.of(value) });
  }

  noteSystemPrompt() {
    this.note("system prompt", lines(this.path("prompts.jsonl"))[0].system);
  }

  /** The names of the files in a folder of the conversation. */
  noteFolder(name: string) {
    this.note(`files in ${name}`, readdirSync(this.path(name)).sort());
  }

  noteProject(what: string) {
    this.note(what, JSON.parse(readFileSync(join(this.folder, "project.json"), "utf8")));
  }

  noteHistory() {
    this.note("history.db", revisionsOf(join(this.folder, "history.db")));
  }

  noteState(what = "state") {
    this.note(what, this.state);
  }

  async film() {
    await this.ok("project.create", { parentDir: this.scratch, name: "Film" });
    await this.until("the agents of the film", (state) => state?.dir === this.folder);
  }

  async send(prompt: string, rest: Record<string, unknown> = {}) {
    const sent = await this.call("agent.send", { prompt, ...rest });
    if (sent?.turnId) await this.until("the turn", (state) => state.turns.some((turn: any) => turn.id === sent.turnId));
    return sent;
  }

  async until(what: string, isTrue: (state: any) => boolean): Promise<any> {
    const deadline = Date.now() + PATIENCE;
    while (!isTrue(this.state)) {
      if (Date.now() > deadline)
        throw new Error(`${this.scenario.name}: waited in vain for ${what}: ${JSON.stringify(this.state)?.slice(0, 3000)}\n${this.refusals()}`);
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    return this.state;
  }

  private refusals() {
    const refused = this.notes.filter(({ value }) => (value as any)?.error);
    const undone = this.state?.turns.map((turn: any) => `${turn.prompt.slice(0, 20)}: ${JSON.stringify([turn.status, turn.edits, turn.undo])}`) ?? [];
    return [...refused.map(({ what, value }) => `${what}: ${JSON.stringify(value)}`), ...undone].join("\n");
  }

  /** Waits until so many turns are over and no agent works. */
  async over(turns: number) {
    const isOver = (state: any) => state?.turns.length === turns && state.turns.every((turn: any) => turn.status !== "running");
    await this.until(`the end of turn ${turns}`, isOver);
  }

  /** Sends a message and waits for the end of its turn. */
  async turn(prompt: string, rest: Record<string, unknown> = {}) {
    const turns = this.state.turns.length;
    await this.send(prompt, rest);
    await this.over(turns + 1);
  }

  /** Answers the next card, or gives nothing once the turn is over without one. */
  async answerNext(reply: Record<string, unknown>): Promise<any> {
    const isNext = (state: any) => state?.agents.some((agent: any) => agent.approval) || state?.turns.every((turn: any) => turn.status !== "running");
    const { agents } = await this.until("a card or the end", isNext);
    const card = agents.find((agent: any) => agent.approval)?.approval;
    if (!card) return undefined;
    this.note("card", card);
    await this.call("agent.approve", { id: card.id, ...reply });
    await this.until("the card to go", (state) => !state.agents.some((agent: any) => agent.approval?.id === card.id));
    return card;
  }

  /** Lets a fake go on that waits for `<scratch>/<name>`. */
  goOn(name: string, steps: ReadonlyArray<Record<string, unknown>> = []) {
    writeFileSync(this.path("next.json"), JSON.stringify(steps));
    renameSync(this.path("next.json"), this.path(name));
  }

  /** Closes the server and opens the film again, with another server's program when one is given. */
  async restart(start = this.start) {
    await this.server.stop();
    this.start = start;
    this.state = null;
    await this.begin();
    await this.ok("project.open", { dir: this.folder });
    await this.until("the agents again", (state) => state?.dir === this.folder);
  }

  /** What a server saves of the agents, as the other server shows it after this one. */
  async compareSaved(other: StartServer): Promise<string | undefined> {
    const kept = () => JSON.stringify(savedOf(this.state));
    await this.restart();
    const before = kept();
    await this.restart(other);
    const after = kept();
    return before === after ? undefined : `${before}\nthe other server shows\n${after}`;
  }

  /** What the agent's program was given and what its tools answered, and the project's file. */
  async noteFiles() {
    await this.until("the same state from both feeds", (state) => isDeepStrictEqual(state, this.watched.state));
    this.note("statuses", this.statuses);
    this.noteState("last state");
    this.note("prompts", lines(this.path("prompts.jsonl")).map(promptOf));
    this.note("results", lines(this.path("results.jsonl")).map(resultOf));
    if (existsSync(join(this.folder, "project.json"))) this.noteProject("project.json");
  }

  async end() {
    await this.server?.stop();
    const kept = process.env.JUDGE_KEEP;
    if (kept) writeFileSync(this.path("state.json"), JSON.stringify(this.state));
    const files = ["plan.json", "results.jsonl", "prompts.jsonl", "state.json", "home/Desktop/Film.mp4"].filter((name) => kept && existsSync(this.path(name)));
    for (const name of files) copyFileSync(this.path(name), join(kept!, `${this.scenario.name} ${basename(this.scratch)} ${basename(name)}`));
    rmSync(this.scratch, { recursive: true, force: true });
  }
}

/** The graphics that a plan writes in the language of each app. */
const graphicsOf = (plan: Plan) =>
  plan
    .flat()
    .map((step) => step.graphic)
    .filter((name) => typeof name === "string");

const savedOf = ({ agents, turns, plan }: any) => ({
  agents: agents.map(({ id, name, focus, colour, threadStart }: any) => ({ id, name, focus, colour, threadStart })),
  turns: turns.map(sorted),
  plan: sorted(plan),
});

/** Without the undo: its words may differ. */
const sorted = (value: any) => ({ ...Object.fromEntries(Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1))), undo: value.undo?.state });

/** The state as `agent.watch` tells it: each change has only the turns that are new or different. */
class Watched {
  state: any = null;
  private turns = new Map<string, unknown>();

  take(change: any) {
    if (change?.dir !== this.state?.dir) this.turns = new Map();
    for (const turn of change?.turns ?? []) this.turns.set(turn.id, turn);
    const { turnIds = [], ...rest } = change ?? {};
    this.state = change && { ...rest, turns: turnIds.map((id: string) => this.turns.get(id)) };
  }
}

/** Project methods have recordings of their own: only what they did is kept. */
const shortOf = (reply: Reply) => ("ok" in reply ? { revision: reply.ok?.revision } : replyOf(reply));

/** The TypeScript app gives some errors no reason. */
function replyOf(reply: Reply): unknown {
  if ("ok" in reply) return { ok: reply.ok ?? null };
  const { _tag, reason, message } = reply.error;
  return { error: { _tag, message, ...(reason && reason !== _tag ? { reason } : {}) } };
}

const NOT_ALIKE = ["pid", "mcpPid", "mcpToken"];
const SYSTEM_PROMPT = "--append-system-prompt";

const BUILTIN_SKILLS = /Skills \(installed in Uncut;.*?\n(?=When the user asks)/s;

/**
 * The system prompt is long and the same in every message: the first conversation has its text. Its
 * list of Uncut's own skills is compared there only. The recorder's own settings are UNCUT_*.
 */
function promptOf(entry: Record<string, unknown>) {
  const kept = Object.fromEntries(Object.entries(entry).filter(([key]) => !NOT_ALIKE.includes(key)));
  const short = { ...kept };
  if (Array.isArray(entry.env)) short.env = entry.env.filter((name) => !name.startsWith("UNCUT_")).sort();
  if (typeof entry.system === "string") short.system = nameOfText(entry.system);
  if (entry.threadConfig) short.threadConfig = { ...entry.threadConfig, developerInstructions: nameOfText((entry.threadConfig as any).developerInstructions) };
  if (Array.isArray(entry.argv)) short.argv = entry.argv.map((word, at, all) => (all[at - 1] === SYSTEM_PROMPT ? nameOfText(word) : word));
  return short;
}

function nameOfText(text: string) {
  const compared = text.replace(BUILTIN_SKILLS, "");
  return `${compared.length} letters, ${createHash("sha256").update(compared).digest("hex").slice(0, 16)}`;
}
