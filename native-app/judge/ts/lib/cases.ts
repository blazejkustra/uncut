import type { Core, Patch, Project } from "./core.ts";
import { asJson } from "./core.ts";

export const FAMILIES = ["edit", "apply", "validate", "timeline", "audio", "checks", "plan", "speed", "transcript", "captions", "library", "keymap", "interchange"] as const;
export type Family = (typeof FAMILIES)[number];

export type ProjectRef = string | { readonly base: string; readonly patch: Patch } | Project;

export interface Refusal {
  readonly kind: string;
  readonly message: string;
  readonly details: ReadonlyArray<unknown>;
}

export type Answer = { readonly ok: unknown } | { readonly refused: Refusal } | { readonly crash: string };

export interface Case {
  readonly id: string;
  readonly feature: string;
  readonly fn: string;
  readonly input: any;
  readonly expect?: Answer;
  readonly tolerance: string;
  readonly source: string;
  /** More rows of FEATURES.tsv the case touches, such as the ops a session applied. */
  readonly covers?: ReadonlyArray<string>;
}

export interface Definition {
  readonly define: string;
  readonly project: Project;
}

export type Line = Case | Definition;

/** A list of steps on one project, answered with a list of steps. */
export const isSession = ({ fn }: Pick<Case, "fn">) => fn.endsWith(".session");

export const isDefinition = (line: Line): line is Definition => "define" in line;

export class Projects {
  private readonly known = new Map<string, Project>();
  private readonly core: Core;

  constructor(core: Core) {
    this.core = core;
  }

  define({ define, project }: Definition) {
    this.known.set(define, project);
  }

  resolve(ref: ProjectRef): any {
    if (typeof ref === "string") return structuredClone(this.named(ref));
    if (ref && typeof ref === "object" && "base" in ref && "patch" in ref)
      return this.core.patches.applyPatch(structuredClone(this.named(ref.base)), asJson(ref.patch));
    return ref;
  }

  private named(name: string): Project {
    const project = this.known.get(name);
    if (!project) throw new Error(`Unknown project ${name}: its definition must come before the case`);
    return project;
  }
}
