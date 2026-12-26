import { createRequire } from "node:module";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import type { NamedAgent, SessionStep } from "../answer/session.ts";
import { type Core, loadCore } from "./core.ts";

export interface Server {
  readonly core: Core;
  readonly projects: any;
  readonly HistoryDb: any;
  readonly withHistory: (folder: string, use: (history: any) => unknown) => any;
  readonly run: (effect: any) => Promise<any>;
  /** The result as Effect keeps it: { _tag: "Success", success } or { _tag: "Failure", failure }. */
  readonly attempt: (effect: any) => Promise<any>;
  readonly stop: () => Promise<void>;
}

/** The TypeScript app's project service, from a checkout with every package installed. */
export async function startServer(root: string): Promise<Server> {
  const source = join(root, "apps/server/src");
  const installed = createRequire(join(source, "main.ts"));
  const load = (path: string): Promise<any> => import(pathToFileURL(path).href);
  const dependency = (name: string) => load(installed.resolve(name));
  const [Effect, Layer, ManagedRuntime, NodeFileSystem] = await Promise.all(
    ["effect/Effect", "effect/Layer", "effect/ManagedRuntime", "@effect/platform-node/NodeFileSystem"].map(dependency),
  );
  const { layer, Projects } = await load(join(source, "project/projects.ts"));
  const { ProjectFormat } = await load(join(source, "project/format.ts"));
  const { Recents } = await load(join(source, "project/recents.ts"));
  const { ServerConfig } = await load(join(source, "app/config.ts"));
  const { HistoryDb, withHistory } = await load(join(source, "project/history.ts"));

  const core = await loadCore(root);
  const { validateOps, validateProject } = core.validation;
  const format = { validate: (project: unknown) => validateProject(project, core.modules), validateOps, modules: core.modules };
  const services = Layer.mergeAll(
    Layer.succeed(ProjectFormat, format),
    Layer.succeed(Recents, { touch: () => Effect.void }),
    Layer.succeed(ServerConfig, {}),
    NodeFileSystem.layer,
  );
  const runtime = ManagedRuntime.make(Layer.provide(layer, services));
  return {
    core,
    projects: await runtime.runPromise(Effect.service(Projects)),
    HistoryDb,
    withHistory,
    run: (effect) => runtime.runPromise(effect),
    attempt: (effect) => runtime.runPromise(Effect.result(effect)),
    stop: () => runtime.dispose(),
  };
}

/** Saves the project's agents, and which turns are whose, before a session edits as them. */
export function giveTurnsToAgents(server: Server, folder: string, agents: ReadonlyArray<NamedAgent>, steps: ReadonlyArray<SessionStep>) {
  const turns = new Map<string, Array<string>>();
  for (const step of steps) {
    if (step.do !== "edit" || !step.agent?.agentId) continue;
    const { agentId, turnId } = step.agent;
    turns.set(agentId, [...new Set([...(turns.get(agentId) ?? []), turnId])]);
  }
  server.withHistory(folder, (history) => {
    history.saveAgentList(JSON.stringify(agents.map((agent) => ({ colour: "blue", createdAt: "2026-01-01T00:00:00.000Z", ...agent }))));
    for (const [agentId, turnIds] of turns) history.saveAgent({ agentId, turnIds, turns: [] });
  });
}

export function effectOf({ projects }: Server, step: SessionStep, openId: number) {
  switch (step.do) {
    case "edit": {
      const { do: _do, agent, dryRun, ...edit } = step;
      return agent ? projects.agentEdit(openId, { ...edit, turnId: agent.turnId, dryRun }) : projects.edit(edit);
    }
    case "undo":
      return projects.undo;
    case "redo":
      return projects.redo;
    case "undoTurn":
      return projects.undoTurn(openId, step.turnId, step.label);
    case "redoTurn":
      return projects.redoTurn(openId, step.turnId, step.label);
    case "convertLinks":
      return projects.get;
  }
}
