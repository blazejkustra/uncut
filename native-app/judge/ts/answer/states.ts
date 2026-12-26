import type { Core, Project } from "../lib/core.ts";

const SNAPSHOT_EVERY = 50;
const RECENT = 8;

interface StoredState {
  readonly parent?: number;
  readonly depth: number;
  readonly patch?: string;
  readonly snapshot?: string;
}

/**
 * The states of apps/server/src/project/history.ts: patches, a snapshot now and then, and the last few
 * as they were. A state built from patches has its keys in the order the patches put them, which
 * decides whether a locked section counts as changed.
 */
export class StoredStates {
  private readonly patches: Core["patches"];
  private readonly rows = new Map<number, StoredState>();
  private readonly recent = new Map<number, Project>();

  constructor(patches: Core["patches"], first: Project) {
    this.patches = patches;
    this.rows.set(0, { depth: 0, snapshot: JSON.stringify(first) });
    this.remember(0, first);
  }

  add(revision: number, head: number, project: Project) {
    const depth = this.rows.get(head)!.depth + 1;
    if (depth >= SNAPSHOT_EVERY) this.rows.set(revision, { parent: head, depth: 0, snapshot: JSON.stringify(project) });
    else this.rows.set(revision, { parent: head, depth, patch: JSON.stringify(this.patches.diff(this.at(head), project)) });
    this.remember(revision, project);
  }

  /** An undo or a redo: `project` is the state of `target`. */
  addStep(revision: number, target: number, project: Project) {
    const parent = this.stored(target);
    this.rows.set(revision, { parent, depth: this.rows.get(parent)!.depth });
    this.remember(revision, project);
  }

  at(revision: number): Project {
    const known = this.recent.get(revision);
    if (known) return known;
    const patches: Array<string> = [];
    let place = this.stored(revision);
    while (!this.recent.has(place) && this.rows.get(place)!.snapshot === undefined) {
      const { patch, parent } = this.rows.get(place)!;
      patches.push(patch!);
      place = this.stored(parent!);
    }
    const start = this.recent.has(place) ? structuredClone(this.recent.get(place)) : JSON.parse(this.rows.get(place)!.snapshot!);
    const project = patches.reduceRight((state, patch) => this.patches.applyPatch(state, JSON.parse(patch)), start) as Project;
    this.remember(revision, project);
    return project;
  }

  /** The row that holds the state of a revision: an undo or a redo holds none. */
  private stored(revision: number): number {
    const { patch, snapshot, parent } = this.rows.get(revision)!;
    return patch === undefined && snapshot === undefined ? this.stored(parent!) : revision;
  }

  private remember(revision: number, project: Project) {
    this.recent.delete(revision);
    this.recent.set(revision, project);
    while (this.recent.size > RECENT) this.recent.delete(this.recent.keys().next().value!);
  }
}
