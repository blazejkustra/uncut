import type { Project } from "../../../../packages/core/src/timeline/types.ts";

type Make = (project: Project) => unknown;

let open: Project | undefined;

/** Runs an action of the window on a project. It gives the plan that the window would send. */
export function planOf<T>(project: Project, act: () => T): T {
  open = project;
  try {
    return act();
  } finally {
    open = undefined;
  }
}

const planned = (make: Make) => make(open!);

export const itemEdit = planned;
export const addPlanned = planned;
export const timelineEdit = (plan: unknown) => plan;
export const state = {};
export const projectOf = () => open!;
export const online = () => true;
export const adding = false;
export const set = () => undefined;

const elsewhere = () => {
  throw new Error("The judge plans no such edit");
};
export const nextPanelSeq = elsewhere;
export const call = elsewhere;
export const plainError = elsewhere;
export const shaderDefOf = elsewhere;
export const speedPlan = elsewhere;
export const rampPlan = elsewhere;
export const reversePlan = elsewhere;
export const planDeleteElement = elsewhere;
export const draggedComponentProps = elsewhere;
export const planAddComponent = elsewhere;
export const planAddGraphic = elsewhere;
