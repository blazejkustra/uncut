import type { AgentState, AgentStateChange, AgentTurn } from "@uncut/contracts";

/**
 * Issue #215: one agent.watch stream's values back into whole states. A turn the server didn't
 * resend keeps the object it had, so the cards of unchanged turns don't render again.
 */
export function agentStates() {
  let known = new Map<string, AgentTurn>();
  return (change: AgentStateChange | null): AgentState | null => {
    if (!change) {
      known = new Map();
      return null;
    }
    const { turnIds, turns: changed, ...rest } = change;
    for (const t of changed) known.set(t.id, t);
    const turns = turnIds.flatMap((id) => known.get(id) ?? []);
    known = new Map(turns.map((t) => [t.id, t]));
    return { ...rest, turns };
  };
}
