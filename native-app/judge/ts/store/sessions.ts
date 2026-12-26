import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { SessionStep } from "../answer/session.ts";
import type { Random } from "../lib/random.ts";
import { effectOf, giveTurnsToAgents, type Server } from "../lib/server.ts";
import { projectText } from "./folder.ts";
import type { Request } from "./probe.ts";

const LOADS: ReadonlyArray<string> = ["initial", "external"];

/** Something to ask of an editing session, and what the TypeScript app answered. */
export interface Asked {
  readonly request: Request;
  readonly expect?: unknown;
}

/** Does things in the TypeScript app, and writes down what the Rust app has to do to end up the same. */
export class Recording {
  readonly folder: string;
  /** For the store: the revisions, made already. */
  readonly requests: Array<Request> = [];
  /** For an editing session, which makes them itself. */
  readonly asked: Array<Asked> = [];
  private readonly server: Server;
  private readonly random: Random;

  constructor(server: Server, folder: string, random: Random) {
    this.server = server;
    this.folder = folder;
    this.random = random;
  }

  private note(request: Request) {
    this.requests.push(request);
    this.asked.push({ request });
  }

  private async ask(step: SessionStep | { do: "jump"; revision: number } | { do: "reload" }, effect: any) {
    const done = await this.server.attempt(effect);
    const expect = done._tag === "Success" ? await this.snapshot() : { message: done.failure.message };
    this.asked.push({ request: { do: "step", step }, expect });
    return done;
  }

  private async snapshot() {
    const { revision, canUndo, canRedo, undoStop, historyProblem } = await this.server.run(this.server.projects.get);
    return { revision, canUndo, canRedo, undoStop: undoStop ?? null, problem: historyProblem ?? null };
  }

  async start(project: unknown) {
    mkdirSync(this.folder);
    this.write(JSON.stringify(project));
    await this.open();
  }

  async create(parent: string, name: string) {
    const canvas = { width: 1080, height: 1920, fps: 59.94, background: "#101010" };
    this.note({ do: "create", parent, name, canvas });
    this.asked.push({ request: { do: "edit" } });
    await this.server.run(this.server.projects.create({ parentDir: parent, name, canvas }));
  }

  async open() {
    this.note({ do: "open", folder: this.folder });
    this.asked.push({ request: { do: "edit" } });
    await this.server.run(this.server.projects.open(this.folder));
  }

  async close() {
    this.note({ do: "close" });
    await this.server.run(this.server.projects.close);
  }

  async step(step: SessionStep) {
    const { openId } = await this.server.run(this.server.projects.current);
    return this.ask(step, effectOf(this.server, step, openId));
  }

  /** Closes, opens, changes the file from outside or goes back in the history. */
  async disturb() {
    const kind = this.random.pick(["reopen", "outside", "reload", "jump", "jump"]);
    if (kind === "reopen" || kind === "outside") {
      await this.close();
      if (kind === "outside") this.changeFromOutside();
      await this.open();
    } else if (kind === "reload") {
      this.changeFromOutside();
      this.requests.push({ do: "reload" });
      await this.ask({ do: "reload" }, this.server.projects.reload);
    } else await this.jump();
  }

  private async jump() {
    const { dir, session } = await this.server.run(this.server.projects.view);
    const { rows } = this.server.withHistory(dir, (history) => history.listed(Infinity));
    const { revision } = this.random.pick<any>(rows);
    if (revision !== session.revision) await this.ask({ do: "jump", revision }, this.server.projects.historyJump(revision));
  }

  private changeFromOutside() {
    const project = JSON.parse(projectText(this.folder));
    const change = this.random.pick(["name", "marker", "layout", "order"]);
    if (change === "name") project.name = `Outside ${this.random.int(1, 1000)}`;
    if (change === "marker") project.markers = [{ frame: 0, label: `By hand ${this.random.int(1, 1000)}` }];
    const { format, ...rest } = project;
    const text = change === "order" ? JSON.stringify({ ...rest, format }) : JSON.stringify(project, null, change === "layout" ? 4 : 2);
    this.write(text);
  }

  private write(text: string) {
    const file = join(this.folder, "project.json");
    this.note({ do: "write", file, text });
    writeFileSync(file, text);
  }

  /** Notes every write to history.db that isn't part of opening the project. */
  async listen(work: () => Promise<void>) {
    const methods = this.server.HistoryDb.prototype;
    const { record, saveAgent, saveAgentList } = methods;
    const { requests } = this;
    const note = (request: Request) => this.note(request);
    methods.record = function (row: any, cursor: unknown) {
      if (!LOADS.includes(row.kind)) {
        const { project = this.stateAt(this.resolve(row.target)), ...rest } = row;
        requests.push({ do: "save", project: structuredClone(project), row: structuredClone(rest), cursor: structuredClone(cursor) });
      }
      return record.call(this, row, cursor);
    };
    methods.saveAgent = function (change: any) {
      note({ do: "agent", change: { sessionId: null, pendingNote: null, agentId: "ag-main", ...change } });
      return saveAgent.call(this, change);
    };
    methods.saveAgentList = function (list: string) {
      note({ do: "agents", list });
      return saveAgentList.call(this, list);
    };
    try {
      await work();
    } finally {
      Object.assign(methods, { record, saveAgent, saveAgentList });
    }
  }
}

/** A session of the judge, with disturbances between its edits. */
export async function recordSession(server: Server, folder: string, input: any, random: Random): Promise<Recording> {
  const recording = new Recording(server, folder, random);
  const { project, agents = [], steps } = input;
  await recording.listen(async () => {
    await recording.start(project);
    giveTurnsToAgents(server, folder, agents, steps);
    for (const step of steps) {
      if (step.do !== "look") await recording.step(step);
      if (random.chance(0.08)) await recording.disturb();
    }
    await recording.close();
  });
  return recording;
}

const title = (id: string, start: number) => ({ id, type: "text", start, duration: 20, text: id });

/** Enough edits for the history to drop its oldest ones, with turns, undone turns and long walks back. */
export async function recordLongSession(server: Server, parent: string, name: string, edits: number, random: Random): Promise<Recording> {
  const recording = new Recording(server, join(parent, `${name}.uncut`), random);
  let turn = 0;
  const editText = async (index: number) => {
    const { session } = await server.run(server.projects.view);
    const items: ReadonlyArray<any> = session.project.tracks[0].items;
    const end = items.reduce((last, item) => Math.max(last, item.start + item.duration), 0);
    const item = items.length ? random.pick(items).id : undefined;
    const add = { op: "insert_item", track: "text", item: title(`t${index}`, end) };
    const change = { op: "update_item", item, set: { text: `Edited ${index} ${"é".repeat(random.int(0, 20))}` } };
    const op = !item || random.chance(0.3) ? add : random.chance(0.4) ? { op: "delete_item", item } : change;
    const agent = random.chance(0.4) ? { turnId: `turn-${turn}` } : undefined;
    return recording.step({ do: "edit", ops: [op], summary: `Step ${index}`, baseRevision: session.revision, ...(agent ? { agent } : {}) });
  };
  await recording.listen(async () => {
    await recording.create(parent, name);
    for (let index = 0; index < edits; index++) {
      await editText(index);
      if (random.chance(0.05)) turn++;
      if (random.chance(0.03)) await recording.step({ do: "undoTurn", turnId: `turn-${random.int(Math.max(0, turn - 3), turn)}`, label: "Undid a turn" });
      if (random.chance(0.02)) for (let step = random.int(1, 12); step > 0; step--) await recording.step({ do: random.chance(0.7) ? "undo" : "redo" });
    }
    await recording.close();
  });
  return recording;
}
