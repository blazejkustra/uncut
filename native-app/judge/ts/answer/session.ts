import type { Core, LogEntry, Op, Problem, Project, Session } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import type { Refusal } from "../lib/cases.ts";
import { StoredStates } from "./states.ts";

const DEFAULT_AGENT = "ag-main";
const MAX_NAME_LENGTH = 100;
const CLOCK = "2026-01-01T00:00:00.000Z";

export interface AgentTurn {
  readonly turnId: string;
  readonly agentId?: string;
}

export type SessionStep =
  | {
      readonly do: "edit";
      readonly ops: ReadonlyArray<unknown>;
      readonly baseRevision?: number;
      readonly summary?: string;
      readonly agent?: AgentTurn;
      readonly dryRun?: boolean;
    }
  | { readonly do: "convertLinks" }
  | { readonly do: "undo" }
  | { readonly do: "redo" }
  | { readonly do: "undoTurn"; readonly turnId: string; readonly label: string }
  | { readonly do: "redoTurn"; readonly turnId: string; readonly label: string };

export interface NamedAgent {
  readonly id: string;
  readonly name: string;
}

export interface Snapshot {
  readonly project: Project;
  readonly revision: number;
  readonly canUndo: boolean;
  readonly canRedo: boolean;
}

interface StoredRow {
  readonly kind: "initial" | "edit" | "undo-turn" | "undo" | "redo";
  readonly parent?: number;
  readonly entry?: LogEntry;
  readonly undoneTurn?: string;
}

interface UnloggedChange {
  readonly revision: number;
  readonly what: string;
  readonly step?: { readonly did: string; readonly verb: string; readonly edits: ReadonlyArray<{ readonly agentId: string; readonly label: string }> };
}

export class Refused extends Error {
  readonly refusal: Refusal;
  constructor(kind: string, message: string, details: ReadonlyArray<unknown> = []) {
    super(message);
    this.refusal = asJson({ kind, message, details });
  }
}

/** The open project as apps/server/src/project/projects.ts keeps it, without disk, locks or clock. */
export class EditingSession {
  private readonly core: Core;
  private readonly agents: ReadonlyArray<NamedAgent>;
  private readonly initial: Project;
  private readonly linksFollow: boolean;
  private readonly rows = new Map<number, StoredRow>();
  private readonly states: StoredStates;
  private readonly unlogged: Array<UnloggedChange> = [{ revision: 0, what: "The project was opened" }];
  private readonly undone = new Map<string, { entries: ReadonlyArray<LogEntry>; revision: number }>();
  private readonly turnOwners = new Map<string, string>();
  private session: Session;
  private past: Array<number> = [];
  private future: Array<number> = [];
  private pushedForTurn: string | undefined;

  /** With `linksFollow` off, ops apply exactly as written: nothing linked moves along. */
  constructor(core: Core, project: Project, agents: ReadonlyArray<NamedAgent> = [], { linksFollow = true } = {}) {
    this.core = core;
    this.linksFollow = linksFollow;
    this.initial = project;
    this.session = { project, revision: 0, log: [] };
    this.rows.set(0, { kind: "initial" });
    this.states = new StoredStates(core.patches, project);
    this.agents = agents.some((a) => a.id === DEFAULT_AGENT) ? agents : [{ id: DEFAULT_AGENT, name: "Editor" }, ...agents];
  }

  get log(): ReadonlyArray<LogEntry> {
    return this.session.log;
  }

  get snapshot(): Snapshot {
    return {
      project: this.session.project,
      revision: this.session.revision,
      canUndo: this.past.length > 0,
      canRedo: this.future.length > 0,
    };
  }

  run(step: SessionStep): Snapshot {
    switch (step.do) {
      case "edit":
        return this.edit(step);
      case "convertLinks":
        return this.convertLinks();
      case "undo":
        return this.stepThroughHistory("past");
      case "redo":
        return this.stepThroughHistory("future");
      case "undoTurn":
        return this.undoTurn(step.turnId, step.label);
      case "redoTurn":
        return this.redoTurn(step.turnId, step.label);
    }
  }

  private readonly validate = (project: unknown): Array<Problem> => this.core.validation.validateProject(project, this.core.modules);

  private convertLinks(): Snapshot {
    const ops = this.core.links.legacyLinkOps(this.session.project);
    return ops.length ? this.edit({ do: "edit", ops, summary: "Linked clips and sounds now edit together" }) : this.snapshot;
  }

  private edit(step: Extract<SessionStep, { do: "edit" }>): Snapshot {
    const { ops, baseRevision, summary, agent } = step;
    const opProblems = this.core.validation.validateOps(ops);
    if (opProblems.length) throw new Refused("malformed", "The edit is malformed", opProblems);
    this.refuseFutureBase(baseRevision);
    const agentId = agent ? this.ownerOf(agent) : undefined;
    if (agentId) this.refuseUnseenChanges(baseRevision, agentId);

    const typed = ops as ReadonlyArray<Op>;
    const before = this.session.project;
    const inert = agent ? this.core.rules.inertFieldProblem(before, typed) : undefined;
    if (inert) throw new Refused("inert", inert.message, [inert]);
    const linked = this.linksFollow ? this.core.follow.withLinks(before, typed) : { ops: typed };
    if ("problem" in linked) throw new Refused("linked", linked.problem, [{ code: "linked", path: "/ops", message: linked.problem }]);

    const applied = this.apply(linked.ops, { baseRevision, summary, agent, agentId });
    const written = asJson(applied.project);
    this.refuseBadName(written.name);
    const problems = this.validate(written);
    if (problems.length) throw new Refused("invalid", "The edit would make the project invalid", problems);
    if (agent && step.dryRun) return { ...this.snapshot, project: written };

    const previous = this.session.revision;
    this.commit({ ...applied, project: written }, { kind: "edit", entry: this.storedEntry(applied, typed, agent?.turnId, summary) });
    if (!agent || this.pushedForTurn !== agent.turnId) this.past.push(previous);
    this.pushedForTurn = agent?.turnId;
    this.future = [];
    return this.snapshot;
  }

  private apply(
    ops: ReadonlyArray<Op>,
    edit: { baseRevision?: number | undefined; summary?: string | undefined; agent?: AgentTurn | undefined; agentId?: string | undefined },
  ): Session {
    const { EditConflict, EditError, applyEdit } = this.core.ops;
    const { baseRevision, summary, agent, agentId } = edit;
    try {
      return applyEdit(
        this.session,
        {
          actor: agent ? "agent" : "user",
          ops,
          at: CLOCK,
          ...(baseRevision !== undefined ? { baseRevision } : {}),
          ...(summary !== undefined ? { summary } : {}),
          ...(agent ? { turnId: agent.turnId } : {}),
          ...(agentId ? { agentId } : {}),
        },
        this.validate,
      );
    } catch (error) {
      if (error instanceof EditConflict && agent) throw this.conflictRefusal(error.by);
      if (error instanceof EditConflict)
        throw new Refused(
          "conflict",
          error.message,
          (error.details as Array<string>).map((id) => ({ code: "conflict", path: id, message: `"${id}" was changed by a newer edit` })),
        );
      if (error instanceof EditError) {
        const details = (error.details as Array<Problem | string>).map((d) => (typeof d === "string" ? { code: "edit", path: "/", message: d } : d));
        throw new Refused("edit", error.message, details);
      }
      throw new Refused("malformed-op", "The edit is malformed", [{ code: "malformed-op", path: "/", message: String((error as Error).message) }]);
    }
  }

  private undoTurn(turnId: string, label: string): Snapshot {
    const { EditError, TurnDependency, undoTurn } = this.core.ops;
    let next: Session;
    try {
      next = undoTurn(this.initial, this.session, turnId, this.validate);
    } catch (error) {
      if (!(error instanceof EditError)) throw new Refused("malformed-op", "The turn can't be undone");
      const code = error instanceof TurnDependency ? "depends" : "edit";
      throw new Refused(code, error.message, [{ code, path: "/", message: error.message }]);
    }
    const written = asJson(next.project);
    const problems = this.validate(written);
    if (problems.length) throw new Refused("invalid", "Undoing the turn would make the project invalid", problems);
    const previous = this.session;
    this.commit({ ...next, project: written }, { kind: "undo-turn", undoneTurn: turnId });
    this.commitWholeTurn(previous.revision, label);
    this.undone.set(turnId, { entries: previous.log.filter((e) => e.turnId === turnId), revision: next.revision });
    return this.snapshot;
  }

  private redoTurn(turnId: string, label: string): Snapshot {
    const undone = this.undone.get(turnId);
    if (!undone)
      throw new Refused("edit", "The turn can't be redone: it wasn't undone since the project was opened", [
        { code: "edit", path: "/", message: "nothing to redo" },
      ]);
    const { EditConflict, EditError, redoTurn } = this.core.ops;
    let next: Session;
    try {
      next = redoTurn(this.session, undone.entries, undone.revision, this.validate);
    } catch (error) {
      if (error instanceof EditConflict)
        throw new Refused("conflict", `A later edit changed what the turn changed (${error.details.join(", ")}): undo that first`, [
          { code: "conflict", path: "/", message: error.message },
        ]);
      if (error instanceof EditError) throw new Refused("edit", error.message, [{ code: "edit", path: "/", message: error.message }]);
      throw new Refused("malformed-op", "The turn can't be redone");
    }
    const written = asJson(next.project);
    const problems = this.validate(written);
    if (problems.length) throw new Refused("invalid", "Redoing the turn would make the project invalid", problems);
    const previous = this.session.revision;
    const entry = next.log.at(-1)!;
    this.commit({ ...next, project: written }, { kind: "edit", entry });
    this.commitWholeTurn(previous, label);
    this.undone.delete(turnId);
    return this.snapshot;
  }

  private stepThroughHistory(from: "past" | "future"): Snapshot {
    const target = this[from].at(-1);
    if (target === undefined) return this.snapshot;
    const undo = from === "past";
    const previous = this.session;
    const log = this.logAt(target);
    const project = this.states.at(target);
    this.states.at(0);
    this.commit({ project, revision: previous.revision + 1, log }, { ...this.rows.get(target)!, kind: undo ? "undo" : "redo", parent: target });
    this[from].pop();
    this[undo ? "future" : "past"].push(previous.revision);
    this.pushedForTurn = undefined;
    this.unlogged.push(this.stepNote(undo, undo ? previous.log : log, undo ? log : previous.log));
    return this.snapshot;
  }

  private commit(next: Session, row: StoredRow) {
    const head = this.session.revision;
    if (row.kind === "undo" || row.kind === "redo") this.states.addStep(next.revision, row.parent!, next.project);
    else this.states.add(next.revision, head, next.project);
    this.rows.set(next.revision, { parent: head, ...row });
    this.session = next;
  }

  private commitWholeTurn(previousRevision: number, label: string) {
    this.past.push(previousRevision);
    this.future = [];
    this.pushedForTurn = undefined;
    this.unlogged.push({ revision: this.session.revision, what: label });
  }

  /** history.db keeps the ops as sent, without the ones withLinks added, and a restored log replays those. */
  private storedEntry(applied: Session, ops: ReadonlyArray<Op>, turnId: string | undefined, summary: string | undefined): LogEntry {
    const { revision, at, actor, agentId } = applied.log.at(-1)!;
    return { revision, at, actor, ops, ...(agentId ? { agentId } : {}), ...(turnId ? { turnId } : {}), ...(summary ? { summary } : {}) };
  }

  private logAt(revision: number): Array<LogEntry> {
    const removed = new Set<string>();
    const picked: Array<LogEntry> = [];
    let row = this.rows.get(revision)!;
    while (row.parent !== undefined) {
      if (row.undoneTurn && row.kind === "undo-turn") removed.add(row.undoneTurn);
      if (row.kind === "edit" && !(row.entry!.turnId && removed.has(row.entry!.turnId))) picked.push(asJson(row.entry!));
      row = this.rows.get(row.parent)!;
    }
    return picked.reverse();
  }

  private stepNote(undo: boolean, longer: ReadonlyArray<LogEntry>, shorter: ReadonlyArray<LogEntry>): UnloggedChange {
    const { revision } = this.session;
    const kept = new Set(shorter.map((e) => e.revision));
    const byAgents = longer.filter((e) => e.actor === "agent" && !kept.has(e.revision));
    const did = undo ? "Used undo (⌘Z)" : "Used redo (⇧⌘Z)";
    if (!byAgents.length) return { revision, what: did };
    const verb = undo ? "took back" : "brought back";
    const edits = byAgents.map((e) => ({ agentId: e.agentId ?? DEFAULT_AGENT, label: e.summary ? `"${e.summary}"` : `revision ${e.revision}` }));
    return { revision, what: `${did}, which ${verb} your ${editsWords(edits.map((e) => e.label))}`, step: { did, verb, edits } };
  }

  private ownerOf({ turnId, agentId }: AgentTurn): string {
    const owner = this.turnOwners.get(turnId) ?? agentId ?? DEFAULT_AGENT;
    this.turnOwners.set(turnId, owner);
    return owner;
  }

  private refuseFutureBase(baseRevision: number | undefined) {
    const { revision } = this.session;
    if (baseRevision === undefined || baseRevision <= revision) return;
    throw new Refused("base-revision", `baseRevision ${baseRevision} is newer than the project (revision ${revision})`, [
      { code: "base-revision", path: "/baseRevision", message: "a revision from the future" },
    ]);
  }

  private refuseUnseenChanges(baseRevision: number | undefined, agentId: string) {
    if (baseRevision === undefined) return;
    const unseen = this.unlogged.filter((u) => u.revision > baseRevision);
    if (!unseen.length) return;
    const what = unseen.map((u) => this.unloggedWords(u, agentId)).join("; ");
    throw new Refused("unseen", `The project changed after revision ${baseRevision} (${what}). Read it again before editing.`, [
      { code: "conflict", path: "/", message: what },
    ]);
  }

  private refuseBadName(name: unknown) {
    if (typeof name !== "string") return;
    const blank = name.trim() === "";
    if (!blank && name.length <= MAX_NAME_LENGTH) return;
    const message = blank ? "A project needs a name." : `A project name can be at most ${MAX_NAME_LENGTH} characters.`;
    throw new Refused("name", message, [{ code: "name", path: "/name", message }]);
  }

  private unloggedWords({ step, what }: UnloggedChange, reader: string): string {
    if (!step) return what;
    const byAgent = new Map<string, Array<string>>();
    for (const e of step.edits) byAgent.set(e.agentId, [...(byAgent.get(e.agentId) ?? []), e.label]);
    const mine = byAgent.get(reader);
    const others = [...byAgent].filter(([id]) => id !== reader).map(([id, labels]) => `${possessive(this.authorWords(id))} ${editsWords(labels)}`);
    return `${step.did}, which ${step.verb} ${[...(mine ? [`your ${editsWords(mine)}`] : []), ...others].join(" and ")}`;
  }

  private conflictRefusal(by: ReadonlyMap<string, string>): Refused {
    const byAuthor = new Map<string, Array<string>>();
    for (const [id, author] of by) byAuthor.set(author, [...(byAuthor.get(author) ?? []), id]);
    const said = [...byAuthor].map(([author, ids]) => `${ids.join(", ")} (changed by ${this.authorWords(author)})`);
    const details = [...by].map(([id, author]) => ({
      code: "conflict",
      path: id,
      message: `"${id}" was changed by ${this.authorWords(author)} after your baseRevision`,
    }));
    return new Refused("conflict", `Conflicts with newer edits to: ${said.join("; ")}. Read the project again and keep their changes.`, details);
  }

  private authorWords(author: string): string {
    if (author === "user") return "the user";
    if (author === "agent") return "the agent";
    return this.agents.find((a) => a.id === author)?.name ?? author;
  }
}

const possessive = (name: string) => (name.endsWith("s") ? `${name}'` : `${name}'s`);
const editsWords = (labels: ReadonlyArray<string>) => `edit${labels.length === 1 ? "" : "s"} ${labels.join(", ")}`;
