import { dirname, join } from "node:path";

const TIME = /\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z/g;
/** The ids of cards and Codex, of turns and of agents. */
const ID = /[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}|\b(turn|ag|ui|q|card)-[0-9a-z]{6,}(-[0-9a-z]{4,})?/g;
const PROCESS = /\b(toolu|msg|perm)[_-]\d+[_-]/g;
/** The moment in the name of a file that a generator made. */
const STAMP = /\b\d{8}-\d{6}\b/g;
const POINTER = /@ 0x[0-9a-f]+/g;
const AGENT_FOLDER = /<scratch>\/home\/tmp\/[A-Za-z0-9._-]+/g;

/** Takes out what is another value every time: times, the day, ids, folders and process ids. */
export class Plain {
  private readonly scratch: string;
  /** What is left of it in the title of a turn, which is cut. */
  private readonly cutScratch: string;
  private readonly ids = new Map<string, string>();

  constructor(scratch: string) {
    this.scratch = scratch;
    this.cutScratch = `${join(dirname(scratch), "judge")}...`;
  }

  of(value: unknown): unknown {
    if (value === undefined) return null;
    const text = JSON.stringify(value, (key, inner) => (key === "seconds" && typeof inner === "number" ? 0 : inner))
      .replaceAll(this.scratch, "<scratch>")
      .replaceAll(this.cutScratch, "<scratch>...")
      .replace(AGENT_FOLDER, "<agent folder>")
      .replace(TIME, "<time>")
      .replace(STAMP, "<time>")
      .replace(POINTER, "@ <pointer>")
      .replaceAll(new Date().toISOString().slice(0, 10), "<today>")
      .replace(ID, (id) => this.nameOf(id))
      .replace(PROCESS, "$1_");
    return JSON.parse(text);
  }

  private nameOf(id: string) {
    const known = this.ids.get(id) ?? `<id ${this.ids.size + 1}>`;
    this.ids.set(id, known);
    return known;
  }
}
